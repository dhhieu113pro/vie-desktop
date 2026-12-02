use crate::media::{self, LOCAL};
use anyhow::{Context as _, Result, ensure};
use std::{ffi::OsStr, path::Path, sync::atomic::AtomicBool};

/// Encode an app-owned WAV. Do not modify it or replace any existing file.
pub fn mp3(source: &Path, destination: &Path, cancel: &AtomicBool) -> Result<()> {
    media::check(cancel)?;
    ensure!(
        destination
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3")),
        "Choose an .mp3 output file."
    );
    ensure!(
        destination
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "Choose a new MP3 filename; existing files cannot be replaced."
    );
    let source = std::path::absolute(source)?;
    ensure!(
        source.metadata()?.is_file(),
        "The selected take is not a local WAV file."
    );
    let dir = tempfile::tempdir()?;
    let mut args: Vec<&OsStr> = LOCAL.iter().map(OsStr::new).collect();
    args.extend(["-xerror", "-f", "wav", "-i"].map(OsStr::new));
    args.push(source.as_os_str());
    args.extend(
        [
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-c:a",
            "libmp3lame",
            "-q:a",
            "2",
            "-f",
            "mp3",
            "take.mp3",
        ]
        .map(OsStr::new),
    );
    media::ffmpeg(dir.path(), &args, cancel)
        .context("MP3 export needs FFmpeg with the libmp3lame encoder")?;
    media::publish_file(&dir.path().join("take.mp3"), destination, cancel, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_cancelled_and_existing_destinations_before_transcoding() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("take.wav");
        let output = root.path().join("take.mp3");
        std::fs::write(&output, "old file").unwrap();
        assert!(
            mp3(&source, &output, &AtomicBool::default())
                .unwrap_err()
                .to_string()
                .contains("existing files")
        );
        assert_eq!(std::fs::read_to_string(output).unwrap(), "old file");
        let next = root.path().join("next.mp3");
        assert!(mp3(&source, &next, &AtomicBool::new(true)).is_err());
        assert!(!next.exists());
    }

    #[test]
    #[ignore = "requires FFmpeg with libmp3lame, plus ffprobe"]
    fn encodes_saved_pcm_as_mp3_without_changing_original() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("narration [fixture] 'mẫu'.wav");
        let target = root.path().join("output.mp3");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&source, spec).unwrap();
        for i in 0..24_000 {
            let phase = f64::from(i) * 440. * std::f64::consts::TAU / 24_000.;
            writer.write_sample((phase.sin() * 12_000.) as i16).unwrap();
        }
        writer.finalize().unwrap();
        let original = std::fs::read(&source).unwrap();
        let cancel = AtomicBool::default();
        mp3(&source, &target, &cancel).unwrap();
        let probe: serde_json::Value = serde_json::from_slice(
            &media::ffprobe(
                root.path(),
                ["-show_streams", "-of", "json", "output.mp3"],
                &cancel,
            )
            .unwrap(),
        )
        .unwrap();
        let stream = &probe["streams"][0];
        assert_eq!(stream["codec_name"], "mp3");
        assert_eq!(stream["channels"], 1);
        assert_eq!(stream["sample_rate"], "24000");
        let duration = stream["duration"].as_str().unwrap().parse::<f64>().unwrap();
        assert!((1.0..1.08).contains(&duration), "{probe}");
        assert_eq!(std::fs::read(&source).unwrap(), original);
        std::fs::write(&source, "not a WAV").unwrap();
        let invalid = root.path().join("invalid.mp3");
        assert!(mp3(&source, &invalid, &cancel).is_err());
        assert!(!invalid.exists());
    }
}
