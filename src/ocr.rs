//! PP-OCRv4 mobile detector and recognizer. The pinned wheel is only a zip
//! container for two ONNX graphs. No Python runtime or package code is used.
use crate::{
    backend, dubbing, media,
    speech::{self, Progress},
    subtitles::{self, Cue},
};
use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use ort::{
    session::{Session, builder::SessionBuilder},
    value::Tensor,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

const URL: &str = "https://files.pythonhosted.org/packages/ba/12/1e5497183bdbe782dbb91bad1d0d2297dba4d2831b2652657f7517bfc6df/rapidocr_onnxruntime-1.4.4-py3-none-any.whl";
const HASH: &str = "971d7d5f223a7a808662229df1ef69893809d8457d834e6373d3854bc1782cbf";
const SIZE: u64 = 14915192;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Whisper,
    Ocr,
    #[default]
    Combined,
    Vision,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Line {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub subtitle: bool,
    pub confidence: u8,
}

fn models(root: &Path, p: &Progress) -> Result<Vec<u8>> {
    let dir = root.join("Models/ocr");
    let file = dir.join("ppocr-v4.zip");
    if let Ok(data) = fs::read(&file)
        && format!("{:x}", Sha256::digest(&data)) == HASH
    {
        return Ok(data);
    }
    fs::create_dir_all(&dir)?;
    p.received.store(0, Ordering::Relaxed);
    p.total.store(SIZE, Ordering::Relaxed);
    p.phase.store(speech::TRANSFERRING, Ordering::Relaxed);
    let response = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build()?
        .get(URL)
        .send()?
        .error_for_status()?;
    let mut out = tempfile::NamedTempFile::new_in(dir)?;
    speech::stream_model(response, &mut out, SIZE, HASH, p)?;
    out.persist(&file)?;
    Ok(fs::read(file)?)
}

struct Reader {
    det: Session,
    rec: Session,
    alphabet: Vec<String>,
}

fn pixels(img: &RgbImage, det: bool) -> Result<Tensor<f32>> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut input = vec![0.; 3 * w * h];
    for (i, pix) in img.pixels().enumerate() {
        for c in 0..3 {
            let x = pix[2 - c] as f32 / 255.;
            input[c * w * h + i] = if det {
                (x - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c]
            } else {
                2. * x - 1.
            };
        }
    }
    Ok(Tensor::from_array(([1, 3, h, w], input))?)
}

// Horizontal text regions from the detector probability map. Expand each
// connected component to recover the character edges removed by DB shrink.
fn regions(scores: &[f32], w: usize, h: usize) -> Vec<(u32, u32, u32, u32)> {
    let mut mask: Vec<_> = scores.iter().map(|&x| x > 0.3).collect();
    let mut boxes = Vec::new();
    for seed in 0..mask.len() {
        if !mask[seed] {
            continue;
        }
        mask[seed] = false;
        let mut stack = vec![seed];
        let (mut l, mut r, mut t, mut b) = (w, 0, h, 0);
        let mut sum = 0.;
        let mut count = 0;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            l = l.min(x);
            r = r.max(x);
            t = t.min(y);
            b = b.max(y);
            count += 1;
            sum += scores[i];
            for row in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = row * w + col;
                    if mask[j] {
                        mask[j] = false;
                        stack.push(j)
                    }
                }
            }
        }
        let height = b - t + 1;
        if height < 4 || r - l < height || count < 40 || sum / (count as f32) < 0.55 {
            continue;
        }
        let pad = (height * 3 / 5).max(3);
        let x = l.saturating_sub(pad);
        let y = t.saturating_sub(pad);
        boxes.push((
            x as u32,
            y as u32,
            ((r + pad + 1).min(w) - x) as u32,
            ((b + pad + 1).min(h) - y) as u32,
        ));
    }
    boxes.sort_by_key(|v| std::cmp::Reverse(v.1));
    boxes.truncate(10);
    boxes
}

impl Reader {
    fn new(data: &[u8], gpu: bool) -> Result<Self> {
        let rt = backend::local_runtime()?;
        let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
        let mut load = |name: &str| -> Result<Session> {
            let mut buf = Vec::new();
            archive
                .by_name(&format!(
                    "rapidocr_onnxruntime/models/ch_PP-OCRv4_{name}_infer.onnx"
                ))?
                .read_to_end(&mut buf)?;
            let mut builder = SessionBuilder::new(rt.environment())?
                .with_intra_threads(3)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            if gpu {
                builder = builder
                    .with_execution_providers([ort::ep::CUDA::default().build().error_on_failure()])
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            Ok(builder.commit_from_memory(&buf)?)
        };
        let det = load("det")?;
        let rec = load("rec")?;
        let mut alphabet = vec![String::new()];
        alphabet.extend(
            rec.metadata()?
                .custom("character")
                .context("Missing OCR alphabet")?
                .lines()
                .map(str::to_owned),
        );
        alphabet.push(" ".into());
        Ok(Self { det, rec, alphabet })
    }
    fn read(&mut self, img: &RgbImage, ms: u64, end: u64) -> Result<Vec<Line>> {
        let w = img.width();
        let h = img.height();
        let out = self.det.run(ort::inputs![pixels(img, true)?])?;
        let (_, scores) = out[0].try_extract_tensor::<f32>()?;
        ensure!(
            scores.len() == (w * h) as usize,
            "Invalid OCR probability map"
        );
        let mut lines = vec![];
        for (x, y, bw, bh) in regions(scores, w as usize, h as usize) {
            // Ignore corner logos. Keep signs, phone screens and names as context only.
            if y + bh < h / 6 && (x + bw < w / 3 || x > 2 * w / 3) {
                continue;
            }
            let subtitle =
                (y + bh / 2) * 100 >= h * 72 && (x + bw / 2).abs_diff(w / 2) * 100 <= w * 7;
            let crop = imageops::crop_imm(img, x, y, bw, bh).to_image();
            let width = (bw * 48 / bh).clamp(32, 1024);
            let resized = imageops::resize(&crop, width, 48, imageops::FilterType::Triangle);
            let mut padded = RgbImage::from_pixel(
                width.max(320).next_multiple_of(32),
                48,
                image::Rgb([128; 3]),
            );
            imageops::replace(&mut padded, &resized, 0, 0);
            let output = self.rec.run(ort::inputs![pixels(&padded, false)?])?;
            let (shape, values) = output[0].try_extract_tensor::<f32>()?;
            ensure!(
                shape.last().copied() == Some(self.alphabet.len() as i64),
                "Unexpected OCR alphabet size"
            );
            let mut text = String::new();
            let (mut prev, mut total, mut n) = (0, 0., 0);
            for row in values.chunks_exact(self.alphabet.len()) {
                let (id, score) = row
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .unwrap();
                if id != 0 && id != prev {
                    text.push_str(&self.alphabet[id]);
                    total += score;
                    n += 1;
                }
                prev = id;
            }
            let text = text.trim();
            if n >= 2 && total / n as f32 >= 0.72 && text.chars().any(char::is_alphanumeric) {
                lines.push(Line {
                    start_ms: ms,
                    end_ms: end,
                    text: text.to_owned(),
                    subtitle,
                    confidence: (total * 100. / n as f32).round() as u8,
                });
            }
        }
        Ok(lines)
    }
}

fn merge(lines: &mut Vec<Line>, line: Line) {
    if let Some(old) =
        lines.iter_mut().rev().take(24).find(|v| {
            v.end_ms == line.start_ms && v.subtitle == line.subtitle && v.text == line.text
        })
    {
        old.end_ms = line.end_ms;
        old.confidence = old.confidence.max(line.confidence);
    } else {
        lines.push(line)
    }
}

fn scan(video: &Path, duration: u64, model: &[u8], gpu: bool, p: &Progress) -> Result<Vec<Line>> {
    p.phase.store(speech::OCR, Ordering::Relaxed);
    p.percent.store(0, Ordering::Relaxed);
    let mut reader = Reader::new(model, gpu)?;
    let mut lines = vec![];
    for start in (0..duration).step_by(30000) {
        let dir = tempfile::tempdir()?;
        let mut cmd = media::command("ffmpeg");
        cmd.args(["-nostdin", "-v", "error"])
            .args(media::LOCAL)
            .args(dubbing::VIDEO)
            .args(["-ss", &format!("{}", start / 1000), "-i"])
            .arg(video)
            .args([
                "-t",
                "30",
                "-map",
                "0:V:0",
                "-vf",
                "fps=2,scale=768:768:force_original_aspect_ratio=decrease:force_divisible_by=32",
                "-q:v",
                "2",
                "-threads",
                "2",
                "-frames:v",
                "60",
                "%03d.jpg",
            ]);
        media::run(
            cmd,
            "FFmpeg OCR",
            dir.path(),
            std::process::Stdio::null(),
            &p.cancelled,
            Duration::from_secs(120),
        )?;
        for i in 0..60 {
            p.check()?;
            let path = dir.path().join(format!("{:03}.jpg", i + 1));
            let ms = start + i * 500;
            if !path.exists() || ms >= duration {
                break;
            }
            let img = image::open(path)?.into_rgb8();
            for line in reader.read(&img, ms, (ms + 500).min(duration))? {
                merge(&mut lines, line)
            }
            p.percent
                .store((ms * 100 / duration) as u8, Ordering::Relaxed);
        }
    }
    Ok(lines)
}

fn cache_path(video: &Path, root: &Path) -> Result<PathBuf> {
    let meta = video.metadata()?;
    let mut hash = Sha256::new();
    hash.update(video.as_os_str().as_encoded_bytes());
    hash.update(meta.len().to_le_bytes());
    hash.update(
        meta.modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
            .to_le_bytes(),
    );
    Ok(root
        .join("Dubbing/ocr")
        .join(format!("v2-{:x}.json", hash.finalize())))
}

pub fn cache_id(video: &Path, root: &Path) -> Option<String> {
    Some(
        cache_path(video, root)
            .ok()?
            .file_name()?
            .to_str()?
            .to_owned(),
    )
}
pub fn restore(video: &Path, root: &Path, id: &str) -> Vec<Line> {
    let Ok(path) = cache_path(video, root) else {
        return vec![];
    };
    if path.file_name().and_then(|n| n.to_str()) != Some(id) {
        return vec![];
    }
    fs::File::open(path)
        .ok()
        .and_then(|f| serde_json::from_reader(f).ok())
        .unwrap_or_default()
}

pub struct Output {
    pub transcript: Option<speech::Transcript>,
    pub evidence: Vec<Line>,
    pub warning: Option<String>,
}

pub fn run(mode: Mode, existing: bool, video: &Path, root: &Path, p: &Progress) -> Result<Output> {
    let mut transcript = None;
    let mut evidence = vec![];
    let mut warning = None;
    if mode != Mode::Ocr && !existing {
        transcript = Some(speech::transcribe(video, root, p)?);
    }
    if mode != Mode::Whisper {
        p.check()?;
        match extract(video, root, p) {
            Ok(lines) => evidence = lines,
            Err(err) if transcript.is_some() => warning = Some(format!("OCR: {err:#}")),
            Err(err) => return Err(err),
        }
    }
    p.check()?;
    if mode == Mode::Ocr && !existing {
        let cues = captions(&evidence)?;
        let language = if cues
            .iter()
            .any(|c| c.text.chars().any(|ch| ('一'..='鿿').contains(&ch)))
        {
            "zh"
        } else {
            "auto"
        };
        transcript = Some(speech::Transcript {
            cues,
            language: language.into(),
        });
    }
    Ok(Output {
        transcript,
        evidence,
        warning,
    })
}

pub fn extract(video: &Path, root: &Path, p: &Progress) -> Result<Vec<Line>> {
    let temp = tempfile::tempdir()?;
    let duration =
        (dubbing::validate_speech_source(video, temp.path(), &p.cancelled)? * 1000.).round() as u64;
    let path = cache_path(video, root)?;
    if let Ok(f) = fs::File::open(&path)
        && let Ok(lines) = serde_json::from_reader(f)
    {
        return Ok(lines);
    }
    let data = models(root, p).context("Download PaddleOCR models")?;
    let lines = match p.try_cuda(|| scan(video, duration, &data, true, p))? {
        Some(lines) => lines,
        None => scan(video, duration, &data, false, p)?,
    };
    p.check()?;
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut f, &lines)?;
    f.persist(path)?;
    Ok(lines)
}

pub fn captions(lines: &[Line]) -> Result<Vec<Cue>> {
    let mut cues: Vec<Cue> = vec![];
    for l in lines.iter().filter(|l| l.subtitle) {
        if let Some(last) = cues.last_mut()
            && last.end_ms > l.start_ms
        {
            if last.start_ms == l.start_ms {
                if last.text != l.text {
                    last.text.push(' ');
                    last.text.push_str(&l.text);
                }
                last.end_ms = last.end_ms.max(l.end_ms);
                continue;
            }
            last.end_ms = l.start_ms;
        }
        cues.push(Cue {
            start_ms: l.start_ms,
            end_ms: l.end_ms,
            text: l.text.clone(),
        })
    }
    ensure!(
        !cues.is_empty(),
        "No burned-in captions found. Try Whisper."
    );
    ensure!(
        cues.len() <= subtitles::MAX_CUES,
        "Too many OCR captions. Use Whisper + OCR instead."
    );
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(start_ms: u64, text: &str, subtitle: bool) -> Line {
        Line {
            start_ms,
            end_ms: start_ms + 500,
            text: text.into(),
            subtitle,
            confidence: 95,
        }
    }

    #[test]
    fn separate_screen_notes_and_merge_adjacent_captions() -> Result<()> {
        let mut lines = vec![sample(0, "phone", false)];
        for ms in [0, 500, 1500] {
            merge(&mut lines, sample(ms, "Hi", true));
        }
        let cues = captions(&lines)?;
        assert_eq!(cues.len(), 2);
        assert_eq!(
            (cues[0].start_ms, cues[0].end_ms, cues[0].text.as_str()),
            (0, 1000, "Hi")
        );
        assert_eq!(cues[1].start_ms, 1500);
        assert!(captions(&lines[..1]).is_err());
        Ok(())
    }

    #[test]
    fn modified_source_invalidates_cached_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let source = root.join("video.mp4");
        fs::write(&source, b"first")?;
        let path = cache_path(&source, root)?;
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, serde_json::to_vec(&[sample(0, "text", false)])?)?;
        let id = cache_id(&source, root).unwrap();
        assert_eq!(restore(&source, root, &id).len(), 1);
        fs::write(&source, b"replacement")?;
        assert!(restore(&source, root, &id).is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "Requires local video, FFmpeg and ONNX Runtime"]
    fn real_ocr() -> Result<()> {
        let root = PathBuf::from(std::env::var("VIE_OCR_TEST_ROOT")?);
        let video = PathBuf::from(std::env::var("VIE_OCR_TEST_VIDEO")?);
        let p = Progress::new(std::env::var_os("VIE_TEST_CUDA").is_some());
        let lines = extract(&video, &root, &p)?;
        println!("{} lines on {} {:?}", lines.len(), p.device(), p.fallback());
        for l in lines.iter().take(18) {
            println!("{l:?}")
        }
        println!("{} caption cues", captions(&lines)?.len());
        if std::env::var_os("VIE_TEST_COMBINED").is_some() {
            let output = run(Mode::Combined, false, &video, &root, &p)?;
            assert_eq!(output.evidence.len(), lines.len());
            let transcript = output.transcript.unwrap();
            println!("Combined device {} {:?}", p.device(), p.fallback());
            let preserved = run(Mode::Combined, true, &video, &root, &p)?;
            assert!(preserved.transcript.is_none());
            assert_eq!(preserved.evidence.len(), lines.len());
            println!(
                "{} Whisper cues in {}",
                transcript.cues.len(),
                transcript.language
            );
            assert!(lines.iter().any(|l| !l.subtitle && l.text.contains("沈念")));
            assert!(lines.iter().any(|l| l.subtitle && l.text.contains("继妹")));
        }
        Ok(())
    }
}
