use crate::backend::{Artifact, Request};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

pub const MAX_SCENES: usize = 40;
const MAX_DRAFT: u64 = 2 * 1024 * 1024;
const MAX_IMAGE: u64 = 32 * 1024 * 1024;
const FPS: u32 = 25;
const SAMPLE_RATE: u32 = 24_000;
const SAMPLES_PER_FRAME: u32 = SAMPLE_RATE / FPS;
const MAX_FRAMES: u32 = FPS * 600;
const LOCAL: &[&str] = &["-protocol_whitelist", "file,pipe"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub title: String,
    pub narration: String,
    pub image: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub scenes: Vec<Scene>,
    pub portrait: bool,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            scenes: vec![Scene::default()],
            portrait: false,
        }
    }
}

impl Project {
    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=MAX_SCENES).contains(&self.scenes.len()),
            "Compose needs 1–{MAX_SCENES} scenes."
        );
        for (i, scene) in self.scenes.iter().enumerate() {
            ensure!(
                scene.title.chars().count() <= 80
                    && !scene.title.contains('\0')
                    && scene.narration.chars().count() <= 3_000,
                "Scene {} exceeds the title or narration limit.",
                i + 1
            );
        }
        Ok(())
    }

    pub fn narrated(&self) -> bool {
        self.scenes.iter().any(|s| !s.narration.trim().is_empty())
    }
}

pub fn draft_path(root: &Path) -> PathBuf {
    root.join("compose-draft.json")
}

pub fn read_draft(root: &Path) -> Result<Project> {
    let mut bytes = Vec::new();
    File::open(draft_path(root))?
        .take(MAX_DRAFT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_DRAFT,
        "Compose draft exceeds 2 MiB."
    );
    let project: Project = serde_json::from_slice(&bytes)?;
    project.validate()?;
    Ok(project)
}

pub fn save_draft(root: &Path, project: &Project) -> Result<()> {
    project.validate()?;
    let bytes = serde_json::to_vec_pretty(project)?;
    ensure!(
        bytes.len() as u64 <= MAX_DRAFT,
        "Compose draft exceeds 2 MiB."
    );
    crate::lecture::write_atomic(&draft_path(root), &bytes)
}

#[derive(Default)]
pub struct Progress {
    pub cancelled: AtomicBool,
    pub complete: AtomicUsize,
}

impl Progress {
    pub(super) fn check(&self) -> Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Relaxed),
            "Video export cancelled."
        );
        Ok(())
    }
}

pub fn image_kind(path: &Path) -> Result<&'static str> {
    ensure!(
        path.is_absolute() && path.metadata()?.is_file(),
        "Choose a regular local image file."
    );
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => Ok("jpeg_pipe"),
        "png" => Ok("png_pipe"),
        "webp" => Ok("webp_pipe"),
        _ => bail!("Choose a JPG, PNG, or WebP image."),
    }
}

fn stage_image(image: &Path, staged: &Path) -> Result<&'static str> {
    let kind = image_kind(image)?;
    let bytes = io::copy(
        &mut File::open(image)?.take(MAX_IMAGE + 1),
        &mut File::create(staged)?,
    )?;
    ensure!(
        (1..=MAX_IMAGE).contains(&bytes),
        "Scene images must be between 1 byte and 32 MiB."
    );
    Ok(kind)
}

pub(super) fn ffmpeg(dir: &Path, args: &[&str], progress: &Progress) -> Result<()> {
    progress.check()?;
    let log = tempfile::tempfile_in(dir)?;
    let mut child = Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log.try_clone()?))
        .spawn()
        .context("Could not start FFmpeg. Install it and make it available on PATH.")?;
    let start = Instant::now();
    let status = loop {
        if let Err(error) = progress.check().and_then(|()| {
            ensure!(
                start.elapsed() < Duration::from_secs(600),
                "FFmpeg timed out."
            );
            Ok(())
        }) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(60)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("Waiting for FFmpeg");
            }
        }
    };
    if !status.success() {
        let mut log = log;
        log.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::new();
        log.take(2_048).read_to_end(&mut bytes)?;
        bail!(
            "FFmpeg failed ({status}): {}",
            String::from_utf8_lossy(&bytes).trim()
        );
    }
    Ok(())
}

fn append_voice(
    audio: &mut hound::WavWriter<std::io::BufWriter<File>>,
    artifact: Option<Artifact>,
    frames_left: u32,
) -> Result<u32> {
    let mut written = 0;
    if let Some(artifact) = artifact {
        let mut wav = hound::WavReader::new(Cursor::new(artifact.wav))?;
        ensure!(
            wav.spec().channels == 1 && wav.spec().sample_rate > 0,
            "Expected mono synthesis audio."
        );
        let rate = wav.spec().sample_rate;
        let target = (u64::from(wav.duration()) * u64::from(SAMPLE_RATE)).div_ceil(u64::from(rate));
        ensure!(
            target <= u64::from(frames_left) * u64::from(SAMPLES_PER_FRAME),
            "Compose videos are limited to ten minutes."
        );
        let data = wav
            .samples::<i16>()
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // Narration engines can differ in sample rate. Linear interpolation is sufficient for
        // the voice band at 24 kHz and keeps all scene starts aligned with video frames.
        for out in 0..target {
            let phase = out * u64::from(rate);
            let index = (phase / u64::from(SAMPLE_RATE)) as usize;
            let frac = (phase % u64::from(SAMPLE_RATE)) as i32;
            let a = i32::from(data[index]);
            let b = i32::from(*data.get(index + 1).unwrap_or(&data[index]));
            audio.write_sample((a + (b - a) * frac / SAMPLE_RATE as i32) as i16)?;
        }
        written = target as u32;
    }
    let frames = (written + SAMPLE_RATE / 4)
        .div_ceil(SAMPLES_PER_FRAME)
        .max(2 * FPS);
    ensure!(
        frames <= frames_left,
        "Compose videos are limited to ten minutes."
    );
    for _ in written..frames * SAMPLES_PER_FRAME {
        audio.write_sample(0i16)?;
    }
    Ok(frames)
}

fn title_lines(title: &str, width: usize) -> String {
    let mut result = String::new();
    let mut col = 0;
    for word in title.split_whitespace() {
        let length = word.chars().count();
        if col > 0 {
            if col + length + 1 > width {
                result.push('\n');
                col = 0;
            } else {
                result.push(' ');
                col += 1;
            }
        }
        for ch in word.chars() {
            if col == width {
                result.push('\n');
                col = 0;
            }
            result.push(ch);
            col += 1;
        }
    }
    result
}

pub fn render(
    project: Project,
    voice: &Request,
    output: &Path,
    progress: &Progress,
    mut say: impl FnMut(Request) -> Result<Artifact>,
) -> Result<()> {
    project.validate()?;
    ensure!(
        output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "Choose an .mp4 output file."
    );
    ensure!(
        project.scenes.iter().any(|s| s.image.is_some()
            || !s.title.trim().is_empty()
            || !s.narration.trim().is_empty()),
        "Add a title, image, or narration before exporting."
    );
    let scratch = tempfile::tempdir()?;
    let dir = scratch.path();
    ffmpeg(dir, &["-version"], progress)?;
    let (w, h) = if project.portrait {
        (720, 1280)
    } else {
        (1280, 720)
    };
    let mut manifest = String::from("ffconcat version 1.0\n");
    let mut soundtrack = hound::WavWriter::create(
        dir.join("voice.wav"),
        hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    let mut frames_left = MAX_FRAMES;
    for (i, scene) in project.scenes.into_iter().enumerate() {
        let result = (|| -> Result<()> {
            progress.check()?;
            let mut input = Vec::new();
            let canvas = format!("color=c=0x161616:s={w}x{h}:r={FPS}");
            if let Some(path) = &scene.image {
                let kind = stage_image(path, &dir.join("image.still"))?;
                input.extend_from_slice(LOCAL);
                input.extend([
                    "-f",
                    kind,
                    "-framerate",
                    "25",
                    "-max_pixels",
                    "36000000",
                    "-i",
                    "image.still",
                ]);
            } else {
                input.extend(["-f", "lavfi", "-i", &canvas]);
            }
            let artifact = if scene.narration.trim().is_empty() {
                None
            } else {
                Some(say(Request {
                    text: scene.narration,
                    ..voice.clone()
                })?)
            };
            progress.check()?;
            let frames = append_voice(&mut soundtrack, artifact, frames_left)?;
            frames_left -= frames;
            let mut filters = format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,setsar=1,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=0x161616"
            );
            if scene.image.is_some() {
                filters.push_str(",loop=loop=-1:size=1:start=0");
            }
            let title = title_lines(&scene.title, if project.portrait { 23 } else { 36 });
            if !title.is_empty() {
                fs::write(dir.join("title.txt"), title)?;
                let y = if scene.image.is_some() {
                    "h-th-60"
                } else {
                    "(h-th)/2"
                };
                write!(
                    filters,
                    ",drawtext=textfile=title.txt:expansion=none:fontsize=30:fontcolor=white:x=(w-tw)/2:y={y}:box=1:boxcolor=black@0.7:boxborderw=18:line_spacing=10"
                )?;
            }
            let clip = format!("scene-{i:03}.mp4");
            let frame_count = frames.to_string();
            input.extend([
                "-filter_threads",
                "2",
                "-vf",
                &filters,
                "-frames:v",
                &frame_count,
                "-an",
                "-map_metadata",
                "-1",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-pix_fmt",
                "yuv420p",
                "-preset",
                "veryfast",
                "-tune",
                "stillimage",
                "-f",
                "mp4",
                &clip,
            ]);
            ffmpeg(dir, &input, progress)?;
            writeln!(manifest, "file {clip}")?;
            progress.complete.store(i + 1, Ordering::Relaxed);
            Ok(())
        })();
        result.with_context(|| format!("Compose scene {}", i + 1))?;
    }
    soundtrack.finalize()?;
    fs::write(dir.join("scenes.ffconcat"), manifest)?;
    let mut args = LOCAL.to_vec();
    args.extend(["-f", "concat", "-safe", "1", "-i", "scenes.ffconcat"]);
    args.extend_from_slice(LOCAL);
    args.extend([
        "-f",
        "wav",
        "-i",
        "voice.wav",
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-c:v",
        "copy",
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-movflags",
        "+faststart",
        "finished.mp4",
    ]);
    ffmpeg(dir, &args, progress)?;
    publish_file(&dir.join("finished.mp4"), output, progress)
}

pub(super) fn publish_file(source: &Path, destination: &Path, progress: &Progress) -> Result<()> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let mut source = File::open(source)?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        use std::io::Write;
        progress.check()?;
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        staged.write_all(&buffer[..n])?;
    }
    progress.check()?;
    staged.persist(destination)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_scene_schema_and_bounded_titles_are_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::default();
        project.scenes[0].title = "Xin chào".into();
        project.portrait = true;
        save_draft(dir.path(), &project).unwrap();
        assert_eq!(read_draft(dir.path()).unwrap(), project);
        project.scenes[0].title = "x".repeat(81);
        assert!(save_draft(dir.path(), &project).is_err());
        assert!(
            serde_json::from_str::<Project>(r#"{"scenes":[],"portrait":false,"voice":{}}"#)
                .is_err()
        );
    }

    #[test]
    fn scene_narration_is_resampled_and_padded_at_exact_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let mut bytes = Cursor::new(Vec::new());
        {
            let mut input = hound::WavWriter::new(
                &mut bytes,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 16_000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for _ in 0..32_000 {
                input.write_sample(500i16).unwrap();
            }
            input.finalize().unwrap();
        }
        let bytes = bytes.into_inner();
        let mut w = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        assert_eq!(
            append_voice(
                &mut w,
                Some(Artifact {
                    wav: bytes,
                    sample_rate: 16_000,
                    duration_seconds: 2.0
                }),
                MAX_FRAMES
            )
            .unwrap(),
            57
        );
        w.finalize().unwrap();
        let mut r = hound::WavReader::open(path).unwrap();
        assert_eq!(r.duration(), 57 * SAMPLES_PER_FRAME);
        let pcm = r.samples::<i16>().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(pcm[47_999], 500);
        assert_eq!(pcm[48_000], 0);
        assert_eq!(title_lines("xin chào các bạn", 8), "xin chào\ncác bạn");
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264, fontconfig/drawtext, AAC, plus ffprobe"]
    fn makes_two_ordered_scenes_and_an_audio_stream() {
        use crate::backend::{Backend, Engine};

        let dir = tempfile::tempdir().unwrap();
        let still = dir.path().join("a title [with 'specials'].png");
        let progress = Progress::default();
        ffmpeg(
            dir.path(),
            &[
                "-f",
                "lavfi",
                "-i",
                "color=white:s=200x100",
                "-frames:v",
                "1",
                "-threads",
                "1",
                "-update",
                "1",
                still.file_name().unwrap().to_str().unwrap(),
            ],
            &progress,
        )
        .unwrap();
        let output = dir.path().join("test compose.mp4");
        let project = Project {
            scenes: vec![
                Scene {
                    title: "First 100% %{literal}".into(),
                    ..Scene::default()
                },
                Scene {
                    title: "Second scene".into(),
                    narration: "This is the second scene.".into(),
                    image: Some(still),
                },
            ],
            portrait: true,
        };
        let request = Request {
            engine: Engine::Kokoro,
            voice: "af_heart".into(),
            language: Some("en-us".into()),
            speed: 1.0,
            text: String::new(),
        };
        let mut backend =
            std::env::var_os("VIE_COMPOSE_TEST_REAL_VOICE").map(|_| Backend::from_env().unwrap());
        let mut calls = 0;
        render(project, &request, &output, &progress, |req| {
            calls += 1;
            assert_eq!(req.text, "This is the second scene.");
            if let Some(backend) = &mut backend {
                return backend.synthesize(req);
            }
            let mut buf = Cursor::new(Vec::new());
            let mut wav = hound::WavWriter::new(
                &mut buf,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: SAMPLE_RATE,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )?;
            for i in 0..24_000 {
                wav.write_sample(((i % 120) as i16 - 60) * 180)?;
            }
            wav.finalize()?;
            Ok(Artifact {
                wav: buf.into_inner(),
                sample_rate: SAMPLE_RATE,
                duration_seconds: 1.0,
            })
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(progress.complete.load(Ordering::Relaxed), 2);
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_streams",
                "-show_format",
                "-of",
                "json",
            ])
            .arg(&output)
            .output()
            .unwrap();
        assert!(probe.status.success());
        let info: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
        assert_eq!(info["streams"][0]["codec_name"], "h264");
        assert_eq!(info["streams"][0]["width"], 720);
        assert_eq!(info["streams"][0]["height"], 1280);
        assert_eq!(info["streams"][1]["codec_name"], "aac");
        let duration = info["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((4.0..8.0).contains(&duration), "{info}");
        let center = |at: &str| {
            let pixels = Command::new("ffmpeg")
                .args(["-v", "error", "-ss", at, "-i"])
                .arg(&output)
                .args([
                    "-vf",
                    "crop=2:2:360:700,format=gray",
                    "-frames:v",
                    "1",
                    "-f",
                    "rawvideo",
                    "-",
                ])
                .output()
                .unwrap();
            assert!(pixels.status.success() && pixels.stdout.len() == 4);
            pixels.stdout[0]
        };
        assert!(center("1.0") < 80, "The first title scene must be dark");
        assert!(
            center("2.6") > 200,
            "The second scene must contain the supplied still"
        );
        let audio = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&output)
            .args([
                "-map", "0:a:0", "-ac", "1", "-ar", "24000", "-f", "s16le", "-",
            ])
            .output()
            .unwrap();
        assert!(audio.status.success());
        let levels: Vec<_> = audio
            .stdout
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .collect();
        assert!(levels[0..45600].iter().all(|&level| level < 10));
        assert!(levels[48000..].iter().any(|&level| level > 500));
    }

    #[test]
    fn cancelled_publish_leaves_existing_destination_intact() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("source.mp4");
        let b = dir.path().join("existing.mp4");
        fs::write(&a, "new").unwrap();
        fs::write(&b, "existing").unwrap();
        let progress = Progress::default();
        progress.cancelled.store(true, Ordering::Relaxed);
        assert!(publish_file(&a, &b, &progress).is_err());
        assert_eq!(fs::read_to_string(b).unwrap(), "existing");
    }
}
