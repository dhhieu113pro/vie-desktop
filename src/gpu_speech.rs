//! Windows CUDA workers have their own DLL directories. In particular the
//! desktop process imports CPU Sherpa, while synthesis loads its own ORT.
use crate::{
    diarize::Turn,
    media,
    speech::{self, Progress, Transcript},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::Ordering,
    time::Duration,
};

fn worker(name: &str) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let path = exe
        .parent()
        .context("Missing application directory")?
        .join("runtime")
        .join(name);
    ensure!(path.is_file(), "Missing CUDA worker: {}", path.display());
    Ok(path)
}

pub fn installed() -> (bool, bool) {
    (
        worker("whisper-cuda/whisper-cli.exe").is_ok(),
        worker("cuda/vie-speakers.exe").is_ok(),
    )
}

fn update_percent(text: &str, p: &Progress) {
    for part in text.split("progress =").skip(1) {
        if let Some((number, _)) = part.split_once('%')
            && let Ok(value) = number.trim().parse::<u8>()
        {
            p.percent.fetch_max(value.min(99), Ordering::Relaxed);
        }
    }
}

fn run(mut command: Command, dir: &Path, p: &Progress) -> Result<String> {
    let log = dir.join("device.log");
    let writer = File::create(&log)?;
    let mut reader = File::open(&log)?;
    let mut pending = String::new();
    let mut output = String::new();
    command.env("ORT_DISABLE_TELEMETRY", "1");
    media::run_logged(
        command,
        "CUDA",
        dir,
        Stdio::null(),
        &p.cancelled,
        Duration::from_secs(3600),
        writer,
        || {
            let mut data = [0u8; 8192];
            while let Ok(n) = reader.read(&mut data) {
                if n == 0 {
                    break;
                }
                pending.push_str(&String::from_utf8_lossy(&data[..n]));
                if let Some(i) = pending.rfind(['\n', '\r']) {
                    let rest = pending.split_off(i + 1);
                    update_percent(&pending, p);
                    if output.len() < 65536 {
                        output.push_str(&pending)
                    }
                    pending = rest;
                }
                if pending.len() > 65536 {
                    pending.clear()
                }
            }
        },
    )?;
    p.check()?;
    output.push_str(&pending);
    Ok(output)
}

pub fn whisper(dir: &Path, model: &Path, p: &Progress) -> Result<Transcript> {
    let mut command = Command::new(worker("whisper-cuda/whisper-cli.exe")?);
    command.arg("-m").arg(model).args([
        "-f",
        "speech.wav",
        "-l",
        "auto",
        "-oj",
        "-of",
        "transcript",
        "-pp",
        "-bs",
        "1",
        "-bo",
        "1",
    ]);
    let log = run(command, dir, p)?;
    ensure!(
        log.lines().any(|line| line.contains("CUDA")
            && (line.contains("buffer") || line.contains("backend") || line.contains("device 0"))),
        "Whisper did not initialize CUDA"
    );
    parse_whisper(&fs::read(dir.join("transcript.json"))?)
}

fn parse_whisper(bytes: &[u8]) -> Result<Transcript> {
    #[derive(serde::Deserialize)]
    struct Output {
        result: Language,
        transcription: Vec<Segment>,
    }
    #[derive(serde::Deserialize)]
    struct Language {
        language: String,
    }
    #[derive(serde::Deserialize)]
    struct Segment {
        offsets: Offsets,
        text: String,
    }
    #[derive(serde::Deserialize)]
    struct Offsets {
        from: i64,
        to: i64,
    }
    let out: Output = serde_json::from_slice(bytes)?;
    let cues = speech::cues_from_segments(
        out.transcription
            .into_iter()
            .map(|s| (s.offsets.from / 10, s.offsets.to / 10, s.text)),
    );
    ensure!(
        !cues.is_empty() && !out.result.language.is_empty(),
        "Missing CUDA transcript"
    );
    Ok(Transcript {
        language: out.result.language,
        cues,
    })
}

pub fn speakers(
    dir: &Path,
    segmentation: &Path,
    embedding: &Path,
    requested: Option<u8>,
    model: crate::diarize::Model,
    p: &Progress,
) -> Result<Vec<Turn>> {
    let mut command = Command::new(worker("cuda/vie-speakers.exe")?);
    command
        .arg(segmentation)
        .arg(embedding)
        .arg(requested.unwrap_or_default().to_string())
        .arg(match model {
            crate::diarize::Model::CamPlus => "camplus",
            crate::diarize::Model::ERes2Net => "eres2net",
        });
    let log = run(command, dir, p)?;
    let log = log.to_ascii_lowercase();
    ensure!(
        !log.contains("fall back to cpu")
            && !log.contains("fallback to cpu")
            && !log.contains("failed to create cuda"),
        "CUDA provider unavailable"
    );
    let turns: Vec<Turn> = serde_json::from_slice(&fs::read(dir.join("speakers.json"))?)?;
    ensure!(
        !turns.is_empty()
            && turns.iter().all(|&(a, b, id)| a < b && id < turns.len())
            && turns.windows(2).all(|pair| pair[0].0 <= pair[1].0),
        "Invalid speaker timings"
    );
    Ok(turns)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn milliseconds_and_language() {
        let t=parse_whisper(br#"{"result":{"language":"vi"},"transcription":[{"offsets":{"from":230,"to":3250},"text":" Hi "}]}"#).unwrap();
        assert_eq!((t.cues[0].start_ms, t.cues[0].end_ms), (230, 3250));
        assert_eq!(t.language, "vi");
    }
    #[test]
    fn fallback_and_cancel() {
        let p = Progress::new(true);
        update_percent("whisper_print_progress_callback: progress =  45%\n", &p);
        assert_eq!(p.percent.load(Ordering::Relaxed), 45);
        assert_eq!(
            p.try_cuda::<()>(|| anyhow::bail!("no device")).unwrap(),
            None
        );
        assert_eq!(p.percent.load(Ordering::Relaxed), 0);
        assert!(p.fallback().is_some());
        let p = Progress::new(true);
        assert!(
            p.try_cuda::<()>(|| {
                p.cancelled.store(true, Ordering::Relaxed);
                anyhow::bail!("cancelled")
            })
            .is_err()
        );
        assert!(p.fallback().is_none());
        assert!(
            Progress::default()
                .try_cuda::<()>(|| panic!())
                .unwrap()
                .is_none()
        );
    }
}
