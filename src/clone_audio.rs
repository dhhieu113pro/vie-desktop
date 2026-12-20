use super::*;
use anyhow::{Context as _, ensure};
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use rodio::cpal::{
    self,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    sync::{Mutex, atomic::Ordering},
    time::{Duration, Instant},
};
pub(super) struct Editor {
    pub text: Entity<TextareaState>,
    pub range: Entity<SliderState>,
    pub speed: Entity<SliderState>,
    pub mic: bool,
    pub recording: Option<(Arc<AtomicBool>, Instant)>,
    pub clip: Option<Clip>,
    pub preview_id: Option<String>,
}
impl Drop for Editor {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Editor {
    pub fn new(window: &mut Window, english: bool, cx: &mut Context<Studio>) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx).rows(6));
        text.update(cx, |t, cx| {
            t.set_value(
                if english {
                    "Hello! This is a preview of my new AI voice."
                } else {
                    "Xin chào các bạn! Đây là giọng đọc nhân bản bằng trí tuệ nhân tạo."
                },
                window,
                cx,
            )
        });
        let range = cx.new(|_| SliderState::new().max(8.).step(0.1).default_value((0., 8.)));
        let speed = cx.new(|_| {
            SliderState::new()
                .min(75.)
                .max(150.)
                .step(5.)
                .default_value(100.)
        });
        cx.subscribe(&speed, |_, _, _: &SliderEvent, cx| cx.notify())
            .detach();
        cx.subscribe(&text, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        Self {
            text,
            range,
            speed,
            mic: true,
            recording: None,
            clip: None,
            preview_id: None,
        }
    }
    pub fn stop(&self) {
        if let Some((token, _)) = &self.recording {
            token.store(true, Ordering::Release);
        }
    }
    pub fn rate(&self, cx: &App) -> f32 {
        match self.speed.read(cx).value() {
            SliderValue::Single(v) => v / 100.,
            _ => 1.,
        }
    }
    pub fn bounds(&self, cx: &App) -> (f32, f32) {
        match self.range.read(cx).value() {
            SliderValue::Range(a, b) => (a, b),
            _ => (0., 0.),
        }
    }
    pub fn wav(&self, cx: &App) -> Result<Vec<u8>> {
        let clip = self.clip.as_ref().context("Choose a recording")?;
        let (a, b) = self.bounds(cx);
        clip.segment(a, b)
    }
}
pub(super) struct Clip {
    pub label: String,
    pub samples: Vec<f32>,
    pub rate: u32,
    pub peaks: Arc<[f32]>,
    pub temp: tempfile::TempDir,
}
impl Clip {
    pub fn duration(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }
    pub fn segment(&self, a: f32, b: f32) -> Result<Vec<u8>> {
        let start = (a * self.rate as f32).round() as usize;
        let end = ((b * self.rate as f32).round() as usize).min(self.samples.len());
        let audio = self.samples.get(start..end).context("Invalid range")?;
        ensure!(
            (self.rate as usize..=self.rate as usize * 8).contains(&audio.len()),
            "Choose 1–8 seconds of speech."
        );
        Ok(backend::encode_wav(audio, self.rate)?.wav)
    }
    fn new(label: String, samples: Vec<f32>, rate: u32) -> Result<Self> {
        ensure!(
            samples.len() >= rate as usize,
            "Record at least one second of speech."
        );
        let peaks = samples
            .chunks(samples.len().div_ceil(1024))
            .map(|chunk| chunk.iter().fold(0f32, |p, x| p.max(x.abs())).sqrt())
            .collect();
        Ok(Self {
            label,
            samples,
            rate,
            peaks,
            temp: tempfile::tempdir()?,
        })
    }
    pub fn import(path: PathBuf) -> Result<Self> {
        let label = path
            .file_name()
            .context("Choose an audio file")?
            .to_string_lossy()
            .into_owned();
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        ensure!(
            matches!(ext.as_str(), "wav" | "mp3" | "m4a" | "flac" | "ogg" | "aac"),
            "Choose WAV, MP3, M4A, FLAC, OGG or AAC."
        );
        let dir = tempfile::tempdir()?;
        let mut source = path;
        if ext != "wav" {
            let out = dir.path().join("source.wav");
            media::ffmpeg(
                dir.path(),
                ["-protocol_whitelist", "file", "-i"]
                    .map(std::ffi::OsStr::new)
                    .into_iter()
                    .chain([source.as_os_str()])
                    .chain(
                        [
                            "-vn",
                            "-t",
                            "600",
                            "-ar",
                            "24000",
                            "-ac",
                            "1",
                            "-c:a",
                            "pcm_s16le",
                        ]
                        .map(std::ffi::OsStr::new),
                    )
                    .chain([out.as_os_str()]),
                &AtomicBool::new(false),
            )?;
            source = out;
        }
        let (samples, rate) = custom_voices::read_clip(&source)?;
        Self::new(label, samples, rate)
    }
}
pub(super) fn tempo(bytes: Vec<u8>, speed: f32) -> Result<Vec<u8>> {
    if (speed - 1.).abs() < 0.001 {
        return Ok(bytes);
    }
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("in.wav");
    let out = dir.path().join("out.wav");
    std::fs::write(&src, bytes)?;
    let filter = format!("atempo={speed:.2}");
    media::ffmpeg(
        dir.path(),
        [
            std::ffi::OsStr::new("-i"),
            src.as_os_str(),
            "-af".as_ref(),
            filter.as_ref(),
            out.as_os_str(),
        ],
        &AtomicBool::new(false),
    )?;
    Ok(std::fs::read(out)?)
}
pub(super) fn record(stop: Arc<AtomicBool>) -> Result<Clip> {
    let device = cpal::default_host()
        .default_input_device()
        .context("No microphone available")?;
    let config = device.default_input_config()?;
    let rate = config.sample_rate().0;
    let limit = rate as usize * 8;
    let samples = Arc::new(Mutex::new(Vec::with_capacity(limit)));
    let failed = Arc::new(AtomicBool::new(false));
    fn stream<T: cpal::SizedSample + Copy>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        data: Arc<Mutex<Vec<f32>>>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream>
    where
        f32: cpal::FromSample<T>,
    {
        let channels = config.channels as usize;
        let limit = config.sample_rate.0 as usize * 8;
        Ok(device.build_input_stream(
            config,
            move |buf: &[T], _| {
                if let Ok(mut samples) = data.lock() {
                    for frame in buf.chunks_exact(channels) {
                        if samples.len() >= limit {
                            break;
                        }
                        samples.push(
                            frame
                                .iter()
                                .map(|x| <f32 as cpal::Sample>::from_sample(*x))
                                .sum::<f32>()
                                / channels as f32,
                        );
                    }
                }
            },
            move |_| failed.store(true, Ordering::Release),
            None,
        )?)
    }
    let cfg = config.config();
    let input = match config.sample_format() {
        cpal::SampleFormat::F32 => stream::<f32>(&device, &cfg, samples.clone(), failed.clone())?,
        cpal::SampleFormat::I16 => stream::<i16>(&device, &cfg, samples.clone(), failed.clone())?,
        cpal::SampleFormat::U16 => stream::<u16>(&device, &cfg, samples.clone(), failed.clone())?,
        cpal::SampleFormat::I32 => stream::<i32>(&device, &cfg, samples.clone(), failed.clone())?,
        _ => anyhow::bail!("Unsupported microphone format"),
    };
    if stop.load(Ordering::Acquire) {
        anyhow::bail!("Recording cancelled")
    }
    input.play()?;
    let start = Instant::now();
    while !stop.load(Ordering::Acquire)
        && start.elapsed() < Duration::from_secs(9)
        && samples.lock().unwrap().len() < limit
    {
        ensure!(!failed.load(Ordering::Acquire), "Microphone disconnected");
        std::thread::sleep(Duration::from_millis(25));
    }
    drop(input);
    let audio = std::mem::take(&mut *samples.lock().unwrap());
    Clip::new("Micro".into(), audio, rate)
}
#[cfg(test)]
mod tests {
    #[::core::prelude::v1::test]
    fn selected_segment_is_the_only_reference_written() {
        let mut samples = vec![0.; 24000 * 12];
        samples[24000 * 9..].fill(0.5);
        let clip = super::Clip::new("test".into(), samples, 24000).unwrap();
        assert!(clip.segment(0., 9.).is_err());
        let bytes = clip.segment(9., 12.).unwrap();
        let mut wav = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(wav.duration(), 72000);
        assert!(wav.samples::<i16>().all(|v| v.unwrap() > 16000));
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
#[ignore = "Requires local Turbo models, FFmpeg and an empty isolated data directory"]
fn synthetic_clone_roundtrip() -> Result<()> {
    let root = PathBuf::from(
        std::env::var_os("VIE_DESKTOP_DATA_DIR").context("Isolated directory required")?,
    );
    ensure!(
        std::fs::read_dir(&root)?.next().is_none(),
        "Use an empty test directory"
    );
    let mut engine = backend::Backend::from_env()?;
    let mut req = Engine::Turbo.smoke_request();
    req.text =
        "Xin chào tất cả các bạn. Đây là một đoạn thu âm để thử tính năng tạo giọng nói.".into();
    let reference = engine.synthesize(req.clone())?;
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("test.wav");
    std::fs::write(&file, reference.wav)?;
    let mp3 = temp.path().join("test.mp3");
    media::ffmpeg(
        temp.path(),
        [
            std::ffi::OsStr::new("-i"),
            file.as_os_str(),
            mp3.as_os_str(),
        ],
        &AtomicBool::new(false),
    )?;
    let clip = Clip::import(mp3)?;
    let chosen = clip.temp.path().join("chosen.wav");
    std::fs::write(&chosen, clip.segment(0., clip.duration().min(8.))?)?;
    let voice = engine.enroll_turbo(&chosen, "Synthetic QA", true, &Default::default())?;
    req.voice = voice.id;
    req.text = "Chào bạn. [nghỉ 1s] Hôm nay bạn thế nào?".into();
    let audio = engine.synthesize(req)?;
    let fast = tempo(audio.wav, 1.25)?;
    let reader = hound::WavReader::new(Cursor::new(fast))?;
    let duration = reader.duration() as f64 / reader.spec().sample_rate as f64;
    println!(
        "Reference {:.2}s, preview {:.2}s, 1.25x {:.2}s",
        clip.duration(),
        audio.duration_seconds,
        duration
    );
    assert!(duration > 0. && duration < audio.duration_seconds);
    Ok(())
}
