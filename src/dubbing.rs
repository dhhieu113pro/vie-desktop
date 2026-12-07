use crate::{
    media::{self, LOCAL},
    subtitles, text_import,
};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use std::{
    ffi::{OsStr, OsString},
    fs,
    path::Path,
    sync::atomic::AtomicBool,
};

const MAX_SECONDS: f64 = 1_800.;
const MAX_SOURCE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const VIDEO: &[&str] = &["-f", "mov", "-enable_drefs", "0", "-use_absolute_path", "0"];

#[derive(Deserialize)]
struct Probe {
    streams: Vec<VideoStream>,
}

#[derive(Deserialize)]
struct VideoStream {
    duration: Option<String>,
}

fn checked_duration(seconds: f64) -> Result<f64> {
    ensure!(
        seconds.is_finite() && seconds > 0. && seconds <= MAX_SECONDS,
        "Choose a video and narration between 0 and 30 minutes."
    );
    Ok(seconds)
}

fn add(args: &mut Vec<OsString>, flags: &[&str]) {
    args.extend(flags.iter().map(OsString::from));
}

fn local_input(path: &Path, extensions: &[&str], max_bytes: u64) -> Result<()> {
    ensure!(
        path.is_absolute()
            && path.extension().is_some_and(|ext| {
                extensions
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            }),
        "Choose a local {} file.",
        extensions.join(" or ")
    );
    let meta = path.metadata()?;
    ensure!(
        meta.is_file() && (1..=max_bytes).contains(&meta.len()),
        "The selected file is empty, too large, or not a regular file."
    );
    Ok(())
}

pub(super) fn check_video_source(video: &Path) -> Result<()> {
    local_input(video, &["mp4", "mov"], MAX_SOURCE_BYTES)
}

fn video_duration(video: &Path, scratch: &Path, cancel: &AtomicBool) -> Result<f64> {
    let mut args = Vec::new();
    add(&mut args, LOCAL);
    add(&mut args, VIDEO);
    add(
        &mut args,
        &[
            "-select_streams",
            "V:0",
            "-show_entries",
            "stream=duration",
            "-of",
            "json",
            "-i",
        ],
    );
    args.push(video.as_os_str().into());
    let probe: Probe = serde_json::from_slice(&media::ffprobe(scratch, &args, cancel)?)?;
    let duration = probe.streams.first().and_then(|s| s.duration.as_deref())
        .and_then(|s| s.parse::<f64>().ok())
        .context("Could not read the source video duration. Choose a finalized MP4 or MOV with a video track.")?;
    checked_duration(duration)
}

pub fn export(
    video: &Path,
    narration: &Path,
    captions: &Path,
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    media::check(cancel)?;
    ensure!(
        destination
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "Choose an .mp4 output file."
    );
    // Protect source videos, symlinks and aliases. Publication also checks this atomically.
    ensure!(
        destination
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "Choose a new MP4 filename; existing files cannot be replaced here."
    );
    check_video_source(video)?;
    local_input(narration, &["wav"], 512 * 1024 * 1024)?;
    local_input(captions, &["srt"], 2 * 1024 * 1024)?;
    let wav = hound::WavReader::open(narration)?;
    let audio_duration =
        checked_duration(f64::from(wav.duration()) / f64::from(wav.spec().sample_rate))?;
    let srt = text_import::read_ext(captions, "srt")?;
    let cues = subtitles::parse(&srt)?;
    ensure!(!cues.is_empty(), "This take has no adjusted subtitle cues.");
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("captions.srt"), srt)?;
    let duration = video_duration(video, dir.path(), cancel)?
        .max(audio_duration)
        .max(cues.iter().map(|cue| cue.end_ms).max().unwrap_or_default() as f64 / 1_000.);
    // Round up to the next video frame so rounding cannot remove the speech tail.
    let duration = format!("{:.6}", (checked_duration(duration)? * 30.).ceil() / 30.);
    let mut args = Vec::new();
    add(&mut args, &["-xerror", "-filter_threads", "2"]);
    add(&mut args, LOCAL);
    add(&mut args, VIDEO);
    add(
        &mut args,
        &["-threads", "2", "-max_pixels", "36000000", "-i"],
    );
    args.push(video.as_os_str().into());
    add(&mut args, LOCAL);
    add(&mut args, &["-f", "wav", "-i"]);
    args.push(narration.as_os_str().into());
    add(&mut args, LOCAL);
    add(
        &mut args,
        &[
            "-f",
            "srt",
            "-i",
            "captions.srt",
            "-map",
            "0:V:0",
            "-map",
            "1:a:0",
            "-map",
            "2:s:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-vf",
            "setpts=PTS-STARTPTS,fps=30,scale=w='min(1920,iw)':h='min(1920,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,tpad=stop_mode=clone:stop=-1",
            "-af",
            "asetpts=PTS-STARTPTS,apad",
            "-t",
        ],
    );
    args.push(OsStr::new(&duration).into());
    add(
        &mut args,
        &[
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-threads",
            "2",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-c:s",
            "mov_text",
            "-metadata:s:s:0",
            "handler_name=Vie adjusted captions",
            "-disposition:s:0",
            "0",
            "-movflags",
            "+faststart",
            "dubbed.mp4",
        ],
    );
    media::ffmpeg(dir.path(), &args, cancel)?;
    media::publish_file(&dir.path().join("dubbed.mp4"), destination, cancel, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Cursor,
        process::Command,
        sync::{Arc, atomic::Ordering},
    };

    #[test]
    fn requires_local_regular_inputs_and_rejects_overwrite_or_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("owned.mp4");
        fs::write(&input, b"original").unwrap();
        assert!(local_input(&input, &["mp4", "mov"], MAX_SOURCE_BYTES).is_ok());
        assert!(
            local_input(
                Path::new("https://example.org/m.mp4"),
                &["mp4"],
                MAX_SOURCE_BYTES
            )
            .is_err()
        );
        assert!(local_input(dir.path(), &["mp4"], MAX_SOURCE_BYTES).is_err());
        assert!(checked_duration(f64::NAN).is_err());
        assert!(checked_duration(1800.5).is_err());
        assert!(
            export(&input, &input, &input, &input, &AtomicBool::default())
                .unwrap_err()
                .to_string()
                .contains("existing files")
        );
        let output = dir.path().join("dubbed.mp4");
        assert!(export(&input, &input, &input, &output, &AtomicBool::new(true)).is_err());
        assert!(!output.exists());
        assert_eq!(fs::read(&input).unwrap(), b"original");
    }

    #[test]
    #[ignore = "requires FFmpeg with H.264/AAC, and ffprobe"]
    fn replaces_audio_and_muxes_adjusted_captions_without_truncating_speech() {
        use crate::backend::{Artifact, Backend, Engine, Request};
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("source [video] 'one'.mov");
        let wav = dir.path().join("take.wav");
        let srt = dir.path().join("take.srt");
        let output = dir.path().join("dubbed.mp4");
        let cancel = AtomicBool::default();
        media::ffmpeg(
            dir.path(),
            [
                "-f",
                "lavfi",
                "-i",
                "color=white:s=320x240:r=30:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=400:duration=1",
                "-threads",
                "2",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
                video.file_name().unwrap().to_str().unwrap(),
            ],
            &cancel,
        )
        .unwrap();
        let source = fs::read(&video).unwrap();
        let request = Request {
            engine: Engine::Kokoro,
            voice: "af_heart".into(),
            language: Some("en-us".into()),
            speed: 1.,
            text: String::new(),
        };
        let mut backend =
            std::env::var_os("VIE_DUBBING_TEST_REAL_VOICE").map(|_| Backend::from_env().unwrap());
        let (audio, captions) = subtitles::render(
            subtitles::Job {
                cues: subtitles::parse(
                    "1\n00:00:01,200 --> 00:00:02,000\nThe video still holds.\n",
                )
                .unwrap(),
                progress: Arc::new(Default::default()),
            },
            &request,
            |req| {
                if let Some(backend) = &mut backend {
                    return backend.synthesize(req);
                }
                let mut buf = Cursor::new(Vec::new());
                let mut wav = hound::WavWriter::new(
                    &mut buf,
                    hound::WavSpec {
                        channels: 1,
                        sample_rate: 24_000,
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
                    sample_rate: 24_000,
                    duration_seconds: 1.,
                })
            },
        )
        .unwrap();
        fs::write(&wav, &audio.wav).unwrap();
        fs::write(&srt, captions).unwrap();
        export(&video, &wav, &srt, &output, &cancel).unwrap();
        assert_eq!(fs::read(&video).unwrap(), source);
        let info: serde_json::Value = serde_json::from_slice(
            &media::ffprobe(
                dir.path(),
                ["-show_streams", "-show_format", "-of", "json", "dubbed.mp4"],
                &cancel,
            )
            .unwrap(),
        )
        .unwrap();
        let tracks = info["streams"].as_array().unwrap();
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0]["codec_name"], "h264");
        assert_eq!(tracks[1]["codec_name"], "aac");
        assert_eq!(tracks[2]["codec_name"], "mov_text");
        let length =
            |v: &serde_json::Value| v["duration"].as_str().unwrap().parse::<f64>().unwrap();
        assert!(
            (length(&tracks[0]) - audio.duration_seconds).abs() < 0.05,
            "{info}"
        );
        assert!(
            (length(&tracks[1]) - audio.duration_seconds).abs() < 0.05,
            "{info}"
        );
        let caption = Command::new("ffmpeg")
            .current_dir(dir.path())
            .args([
                "-v",
                "error",
                "-i",
                "dubbed.mp4",
                "-map",
                "0:s:0",
                "-f",
                "srt",
                "-",
            ])
            .output()
            .unwrap();
        assert!(caption.status.success());
        let caption = String::from_utf8(caption.stdout).unwrap();
        assert!(caption.contains("00:00:01,200 -->") && caption.contains("The video still holds."));
        let frame = Command::new("ffmpeg")
            .current_dir(dir.path())
            .args([
                "-v",
                "error",
                "-ss",
                "1.6",
                "-i",
                "dubbed.mp4",
                "-vf",
                "crop=2:2:50:50,format=gray",
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap();
        assert!(frame.status.success() && frame.stdout.len() == 4 && frame.stdout[0] > 220);
        let pcm = Command::new("ffmpeg")
            .current_dir(dir.path())
            .args([
                "-v",
                "error",
                "-i",
                "dubbed.mp4",
                "-map",
                "0:a:0",
                "-ac",
                "1",
                "-ar",
                "24000",
                "-f",
                "s16le",
                "-",
            ])
            .output()
            .unwrap();
        assert!(pcm.status.success());
        let samples: Vec<_> = pcm
            .stdout
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .collect();
        assert!(
            samples[..23_000].iter().all(|&s| s < 10),
            "Original source audio was not fully replaced"
        );
        assert!(samples[29_500..].iter().any(|&s| s > 500));
        cancel.store(true, Ordering::Relaxed);
        assert!(
            export(
                &video,
                &wav,
                &srt,
                &dir.path().join("cancelled.mp4"),
                &cancel
            )
            .is_err()
        );
    }
}
