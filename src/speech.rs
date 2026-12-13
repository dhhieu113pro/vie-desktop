use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};

use anyhow::{Result, ensure};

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
}
