use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use reqwest::{blocking::Client, redirect};
use sha2::{Digest, Sha256};

use crate::subtitles::{Cue, MAX_CUES, MAX_MS};

// Pinned at one upstream commit so the bytes we verify never move under us.
pub const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin";
pub const MODEL_FILE: &str = "ggml-small-q5_1.bin";
pub const MODEL_BYTES: u64 = 190_085_487;
pub const MODEL_SHA256: &str = "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb";

pub const CONTACTING: u8 = 0;
pub const TRANSFERRING: u8 = 1;
pub const EXTRACTING: u8 = 2;
pub const TRANSCRIBING: u8 = 3;

#[derive(Default)]
pub struct Progress {
    pub cancelled: AtomicBool,
    pub received: AtomicU64,
    pub total: AtomicU64,
    pub phase: AtomicU8,
    pub percent: AtomicU8,
}

impl Progress {
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Relaxed),
            "Transcription cancelled."
        );
        Ok(())
    }

    pub fn percent(&self) -> Option<u8> {
        match self.phase.load(Ordering::Relaxed) {
            TRANSFERRING => {
                let total = self.total.load(Ordering::Relaxed);
                (total > 0).then(|| {
                    (self.received.load(Ordering::Relaxed) * 100 / total).min(100) as u8
                })
            }
            TRANSCRIBING => Some(self.percent.load(Ordering::Relaxed).min(100)),
            _ => None,
        }
    }
}

pub fn model_path(root: &Path) -> PathBuf {
    root.join("Models").join("whisper").join(MODEL_FILE)
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(30 * 60))
        .redirect(redirect::Policy::custom(|attempt| {
            // Hugging Face answers with a signed CDN redirect on the hf.co family.
            let url = attempt.url();
            let host = url.host_str().unwrap_or_default();
            let allowed =
                host == "huggingface.co" || host == "hf.co" || host.ends_with(".hf.co");
            if attempt.previous().len() >= 5
                || url.scheme() != "https"
                || url.port().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
                || !allowed
            {
                attempt.error("Rejected model download redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()?)
}

fn model_ready(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == MODEL_BYTES)
}

fn stream_model(
    mut input: impl Read,
    mut file: impl Write,
    bytes: u64,
    sha256: &str,
    progress: &Progress,
) -> Result<()> {
    let mut digest = Sha256::new();
    let mut total = 0_u64;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        progress.check()?;
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(total <= bytes, "The speech model exceeded its advertised size.");
        digest.update(&buffer[..count]);
        file.write_all(&buffer[..count])?;
        progress.received.store(total, Ordering::Relaxed);
    }
    ensure!(total == bytes, "The speech model was shorter than advertised.");
    ensure!(
        format!("{:x}", digest.finalize()).eq_ignore_ascii_case(sha256),
        "Speech model checksum mismatch."
    );
    Ok(())
}

pub fn ensure_model(root: &Path, progress: &Progress) -> Result<PathBuf> {
    let path = model_path(root);
    if model_ready(&path) {
        return Ok(path);
    }
    let dir = path.parent().context("Invalid speech model destination")?;
    fs::create_dir_all(dir)?;
    let part = dir.join(format!("{MODEL_FILE}.part"));
    let download = (|| -> Result<()> {
        progress.phase.store(CONTACTING, Ordering::Relaxed);
        let response = client()?
            .get(MODEL_URL)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .context("Download the speech model")?;
        if let Some(length) = response.content_length() {
            ensure!(
                length == MODEL_BYTES,
                "Incorrect Content-Length for speech model."
            );
        }
        progress.total.store(MODEL_BYTES, Ordering::Relaxed);
        progress.phase.store(TRANSFERRING, Ordering::Relaxed);
        stream_model(
            response,
            File::create(&part)?,
            MODEL_BYTES,
            MODEL_SHA256,
            progress,
        )
    })();
    if let Err(error) = download {
        let _ = fs::remove_file(&part);
        return Err(error);
    }
    progress.phase.store(EXTRACTING, Ordering::Relaxed);
    fs::rename(&part, &path).context("Promote the verified speech model")?;
    Ok(path)
}

/// Whisper reports timestamps in centiseconds; merge adjacent cues when the
/// segment count is over the subtitle ceiling, keeping every word in order.
pub fn cues_from_segments(segments: impl IntoIterator<Item = (i64, i64, String)>) -> Vec<Cue> {
    let mut cues = Vec::new();
    for (start, end, text) in segments {
        let start_ms = (start.max(0) as u64).saturating_mul(10);
        let end_ms = (end.max(0) as u64).saturating_mul(10).min(MAX_MS);
        let text = text.trim();
        if start_ms >= MAX_MS || end_ms <= start_ms || text.is_empty() {
            continue;
        }
        cues.push(Cue {
            start_ms,
            end_ms,
            text: text.to_owned(),
        });
    }
    while cues.len() > MAX_CUES {
        cues = cues
            .chunks(2)
            .map(|pair| Cue {
                start_ms: pair[0].start_ms,
                end_ms: pair[pair.len() - 1].end_ms,
                text: pair
                    .iter()
                    .map(|cue| cue.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            })
            .collect();
    }
    cues
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_path_stays_under_the_given_root() {
        let root = Path::new("C:/data");
        assert_eq!(
            model_path(root),
            root.join("Models")
                .join("whisper")
                .join("ggml-small-q5_1.bin")
        );
    }

    #[test]
    fn model_pins_are_well_formed() {
        assert!(MODEL_URL.starts_with("https://huggingface.co/"));
        assert_eq!(MODEL_BYTES, 190_085_487);
        assert_eq!(MODEL_SHA256.len(), 64);
        assert!(MODEL_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn percent_is_transfer_share_then_whisper_share() {
        use std::sync::atomic::Ordering;
        let progress = Progress::default();
        assert_eq!(progress.percent(), None);
        progress.phase.store(TRANSFERRING, Ordering::Relaxed);
        progress.total.store(200, Ordering::Relaxed);
        progress.received.store(50, Ordering::Relaxed);
        assert_eq!(progress.percent(), Some(25));
        progress.phase.store(TRANSCRIBING, Ordering::Relaxed);
        progress.percent.store(60, Ordering::Relaxed);
        assert_eq!(progress.percent(), Some(60));
    }

    #[test]
    fn check_reports_cancellation() {
        use std::sync::atomic::Ordering;
        let progress = Progress::default();
        assert!(progress.check().is_ok());
        progress.cancelled.store(true, Ordering::Relaxed);
        assert!(progress.check().is_err());
    }

    #[test]
    fn maps_centiseconds_trims_and_drops_empty_segments() {
        let cues = cues_from_segments([
            (125, 250, " Hi ".into()),
            (300, 300, "".into()),
            (400, 500, "x".into()),
        ]);
        assert_eq!(
            cues,
            vec![
                Cue {
                    start_ms: 1250,
                    end_ms: 2500,
                    text: "Hi".into()
                },
                Cue {
                    start_ms: 4000,
                    end_ms: 5000,
                    text: "x".into()
                },
            ]
        );
    }

    #[test]
    fn drops_segments_beyond_thirty_minutes_and_clamps_the_tail() {
        let cues = cues_from_segments([
            (179_990, 179_995, "tail".into()),
            (179_995, 180_010, "clamped".into()),
            (180_000, 180_010, "outside".into()),
        ]);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].end_ms, 1_799_950);
        assert_eq!(cues[1].end_ms, MAX_MS);
        assert!(
            cues.iter()
                .all(|cue| cue.start_ms < cue.end_ms && cue.end_ms <= MAX_MS)
        );
    }

    #[test]
    fn merges_adjacent_cues_until_three_hundred_fit() {
        let segments = (1..=601).map(|i| (i * 100, i * 100 + 50, format!("t{i}")));
        let cues = cues_from_segments(segments);
        assert!(cues.len() <= MAX_CUES);
        assert_eq!(cues[0].start_ms, 1_000);
        assert_eq!(cues.last().unwrap().end_ms, 601_500);
        assert!(cues[0].text.starts_with("t1 "));
        assert!(cues.last().unwrap().text.ends_with("t601"));
        assert!(cues.windows(2).all(|pair| pair[0].end_ms <= pair[1].end_ms));
    }

    #[test]
    fn stream_model_accepts_only_exact_length_and_checksum() {
        let bytes = b"verified";
        let sha = format!("{:x}", Sha256::digest(bytes));
        assert!(stream_model(&bytes[..], Vec::new(), 8, &sha, &Progress::default()).is_ok());
        assert!(stream_model(&b"too long!"[..], Vec::new(), 8, &sha, &Progress::default()).is_err());
        assert!(stream_model(&b"short"[..], Vec::new(), 8, &sha, &Progress::default()).is_err());
        assert!(stream_model(&b"modified"[..], Vec::new(), 8, &sha, &Progress::default()).is_err());
    }

    #[test]
    fn stream_model_stops_on_cancel() {
        use std::sync::atomic::Ordering;
        let progress = Progress::default();
        progress.cancelled.store(true, Ordering::Relaxed);
        assert!(
            stream_model(
                &b"verified"[..],
                Vec::new(),
                8,
                &"00".repeat(32),
                &progress
            )
            .is_err()
        );
    }

    #[test]
    fn model_ready_requires_the_pinned_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.bin");
        std::fs::write(&path, b"short").unwrap();
        assert!(!model_ready(&path));
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MODEL_BYTES).unwrap();
        assert!(model_ready(&path));
    }
}
