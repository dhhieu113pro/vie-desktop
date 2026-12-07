use std::{
    fs::{self, File},
    io::{BufRead as _, BufReader, Read as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use reqwest::Url;
use serde::Deserialize;

use crate::{dubbing_projects::Video, media, subtitles, text_import};

const CAPTION_LANGUAGES: [&str; 6] = ["vi", "vi-orig", "en", "en-orig", "en-US", "en-GB"];
const MAX_DURATION: Duration = Duration::from_secs(30 * 60);

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Preparing,
    Downloading,
    Extras,
    Transcribing,
    Saving,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Snapshot {
    pub stage: Stage,
    pub received: u64,
    pub total: Option<u64>,
    pub estimated: bool,
}

#[derive(Default)]
pub(super) struct Progress {
    pub cancelled: AtomicBool,
    snapshot: Mutex<Snapshot>,
}

impl Progress {
    pub fn snapshot(&self) -> Snapshot {
        *self.snapshot.lock().unwrap()
    }

    fn stage(&self, stage: Stage) {
        self.snapshot.lock().unwrap().stage = stage;
    }

    fn download_line(&self, line: &str) {
        let mut fields = line
            .strip_prefix("vie-download ")
            .unwrap_or_default()
            .split(' ');
        let Some(received) = fields.next().and_then(|value| value.parse().ok()) else {
            return;
        };
        let total = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|&size| size > 0);
        let estimate = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|&size| size >= received && size > 0);
        *self.snapshot.lock().unwrap() = Snapshot {
            stage: Stage::Downloading,
            received,
            total: total.or(estimate),
            estimated: total.is_none() && estimate.is_some(),
        };
    }
}

pub(super) struct Link {
    id: String,
    pub url: String,
}

impl Link {
    pub fn parse(input: &str) -> Result<Self> {
        let url = Url::parse(input.trim()).context("Paste a YouTube video URL.")?;
        ensure!(
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none(),
            "Use an HTTPS YouTube video URL."
        );
        let host = url.host_str().unwrap_or("");
        let path = url.path().trim_end_matches('/');
        let id = match host {
            "youtu.be" => path.strip_prefix('/').map(str::to_owned),
            "youtube.com" | "www.youtube.com" | "m.youtube.com" => match path {
                "/watch" => url
                    .query_pairs()
                    .find_map(|(name, value)| (name == "v").then(|| value.into_owned())),
                _ => path
                    .strip_prefix("/shorts/")
                    .or_else(|| path.strip_prefix("/live/"))
                    .map(str::to_owned),
            },
            _ => None,
        }
        .filter(|id| {
            id.len() == 11
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .context("Enter a YouTube link for one video.")?;
        Ok(Self {
            url: format!("https://www.youtube.com/watch?v={id}"),
            id,
        })
    }
}

pub(super) struct Imported {
    pub video: Video,
    pub title: String,
    pub captions: Option<String>,
    pub transcription_error: Option<String>,
}

#[derive(Default, Deserialize)]
struct Info {
    title: Option<String>,
    duration: Option<f64>,
}

pub(super) fn download(
    root: &Path,
    project_id: &str,
    link: &Link,
    needs_subtitles: bool,
    progress: &Progress,
) -> Result<Imported> {
    download_with(
        root,
        project_id,
        link,
        needs_subtitles,
        progress,
        |link, directory, args, cancel, timeout| {
            run_yt_dlp(link, directory, args, cancel, timeout, progress)
        },
        transcribe,
    )
}

fn download_with(
    root: &Path,
    project_id: &str,
    link: &Link,
    needs_subtitles: bool,
    progress: &Progress,
    run: impl Fn(&Link, &Path, &[&str], &AtomicBool, Duration) -> Result<()>,
    transcribe: impl Fn(&Path, &Path, &AtomicBool) -> Result<String>,
) -> Result<Imported> {
    let cancel = &progress.cancelled;
    ensure!(
        crate::dubbing_projects::valid_id(project_id),
        "Invalid dubbing project ID."
    );
    media::check(cancel)?;
    let target = root.join("DubbingProjects").join("media").join(project_id);
    let installed = target.join(format!("youtube-{}.mp4", link.id));
    let scratch = tempfile::tempdir()?;
    let info;
    let source = if installed.is_file() {
        info = Info::default();
        installed.clone()
    } else {
        run(
            link,
            scratch.path(),
            &[
                "--format",
                "b[ext=mp4][vcodec^=avc1][height<=720]/b[ext=mp4][height<=720]",
                "--max-filesize",
                "300M",
                "--match-filters",
                "!is_live & duration <= 1800",
                "--write-info-json",
            ],
            cancel,
            Duration::from_secs(600),
        )?;
        info = File::open(scratch.path().join("source.info.json"))
            .ok()
            .and_then(|file| serde_json::from_reader(file.take(4 * 1024 * 1024)).ok())
            .unwrap_or_default();
        scratch.path().join("source.mp4")
    };
    let mut video = Video::open(source.clone())
        .context("YouTube did not return a usable MP4 under the import limits.")?;
    let size = fs::metadata(&source)?.len();
    *progress.snapshot.lock().unwrap() = Snapshot {
        stage: Stage::Extras,
        received: size,
        total: Some(size),
        estimated: false,
    };
    video.duration = video.duration.or_else(|| {
        Duration::try_from_secs_f64(info.duration?)
            .ok()
            .filter(|duration| !duration.is_zero())
    });
    ensure!(
        video
            .duration
            .is_none_or(|duration| duration <= MAX_DURATION),
        "Choose a YouTube video under 30 minutes."
    );

    let mut extras = vec!["--skip-download", "--write-thumbnail"];
    let languages = CAPTION_LANGUAGES.join(",");
    if needs_subtitles {
        extras.extend([
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            &languages,
            "--sub-format",
            "vtt/srt",
        ]);
    }
    // Optional YouTube assets can fail independently of the video.
    let _ = run(
        link,
        scratch.path(),
        &extras,
        cancel,
        Duration::from_secs(60),
    );
    media::check(cancel)?;
    let mut captions = needs_subtitles
        .then(|| read_captions(scratch.path()))
        .flatten();
    let mut transcription_error = None;
    if needs_subtitles && captions.is_none() {
        progress.stage(Stage::Transcribing);
        match transcribe(&source, scratch.path(), cancel) {
            Ok(transcript) => captions = Some(transcript),
            Err(error) => transcription_error = Some(format!("{error:#}")),
        }
    }
    media::check(cancel)?;
    progress.stage(Stage::Saving);
    if source != installed {
        fs::create_dir_all(&target)?;
        media::publish_file(&source, &installed, cancel, false)?;
        video.path = installed;
    }
    // The video is committed at this point. Cache the thumbnail as a best-effort sidecar.
    video.thumbnail = ["jpg", "jpeg", "png", "webp"]
        .into_iter()
        .find_map(|extension| {
            let saved = video.path.with_extension(extension);
            if saved.is_file() {
                return Some(saved);
            }
            let image = scratch.path().join(format!("source.{extension}"));
            let size = image.metadata().ok()?.len();
            (size > 0
                && size <= 10 * 1024 * 1024
                && media::publish_file(&image, &saved, cancel, false).is_ok())
            .then_some(saved)
        });
    let title = info
        .title
        .map(|title| title.trim().chars().take(180).collect::<String>())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| format!("YouTube {}", link.id));
    Ok(Imported {
        video,
        title,
        captions,
        transcription_error,
    })
}

fn transcribe(source: &Path, directory: &Path, cancel: &AtomicBool) -> Result<String> {
    let model = std::env::var_os("VIE_WHISPER_MODEL")
        .context("Set VIE_WHISPER_MODEL to a multilingual Whisper model file to transcribe videos without YouTube captions.")?;
    let model = fs::canonicalize(model).context("Could not open the configured Whisper model.")?;
    ensure!(
        model.is_file(),
        "VIE_WHISPER_MODEL must point to a model file."
    );
    let audio = directory.join("speech.wav");
    let args = media::LOCAL
        .iter()
        .map(std::ffi::OsStr::new)
        .chain([std::ffi::OsStr::new("-i"), source.as_os_str()])
        .chain(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"].map(std::ffi::OsStr::new))
        .chain([audio.as_os_str()]);
    media::ffmpeg(directory, args, cancel)?;
    let mut command = Command::new("whisper-cli");
    command
        .arg("-m")
        .arg(model)
        .arg("-f")
        .arg(audio)
        .args(["-l", "auto", "-osrt", "-of", "speech"]);
    media::run(
        command,
        "whisper-cli",
        directory,
        Stdio::null(),
        cancel,
        Duration::from_secs(3600),
    )?;
    let transcript = text_import::read_ext(&directory.join("speech.srt"), "srt")
        .context("Whisper did not produce subtitles.")?;
    ensure!(
        !subtitles::parse(&transcript)?.is_empty(),
        "No speech was detected."
    );
    Ok(transcript)
}

fn run_yt_dlp(
    link: &Link,
    directory: &Path,
    args: &[&str],
    cancel: &AtomicBool,
    timeout: Duration,
    progress: &Progress,
) -> Result<()> {
    let mut command = Command::new("yt-dlp");
    command.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-playlist",
        "--no-mtime",
        "--socket-timeout",
        "20",
        "--retries",
        "2",
        "--js-runtimes",
        "node",
        "--output",
        "source.%(ext)s",
    ]);
    let extras = args.contains(&"--skip-download");
    if extras {
        command.arg("--no-progress");
    } else {
        command.args([
            "--progress", "--newline", "--progress-delta", "0.25",
            "--progress-template",
            "download:vie-download %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s",
        ]);
    }
    command.args(args).args(["--", &link.url]);
    if extras {
        return media::run(command, "yt-dlp", directory, Stdio::null(), cancel, timeout);
    }
    let output = tempfile::NamedTempFile::new_in(directory)?;
    let writer = output.reopen()?;
    let mut reader = BufReader::new(File::open(output.path())?);
    let mut line = String::new();
    media::run_with_poll(
        command,
        "yt-dlp",
        directory,
        Stdio::from(writer),
        cancel,
        timeout,
        || {
            while matches!(reader.read_line(&mut line), Ok(bytes) if bytes > 0) {
                if !line.ends_with('\n') {
                    break;
                }
                progress.download_line(line.trim_end());
                line.clear();
            }
        },
    )
}

fn read_captions(directory: &Path) -> Option<String> {
    CAPTION_LANGUAGES.into_iter().find_map(|language| {
        ["vtt", "srt"].into_iter().find_map(|extension| {
            let path: PathBuf = directory.join(format!("source.{language}.{extension}"));
            let text = text_import::read_ext(&path, extension).ok()?;
            (!subtitles::parse(&text).ok()?.is_empty()).then_some(text)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_exact_estimated_and_unknown_download_sizes() {
        let progress = Progress::default();
        progress.download_line("unrelated output");
        assert!(progress.snapshot().stage == Stage::Preparing);
        progress.download_line("vie-download 1024 NA NA");
        assert!(progress.snapshot().stage == Stage::Downloading);
        assert_eq!(progress.snapshot().received, 1024);
        assert_eq!(progress.snapshot().total, None);
        progress.download_line("vie-download 2048 NA 4096");
        assert_eq!(progress.snapshot().total, Some(4096));
        assert!(progress.snapshot().estimated);
        progress.download_line("vie-download 4096 4096 NA");
        assert_eq!(progress.snapshot().received, 4096);
        assert_eq!(progress.snapshot().total, Some(4096));
        assert!(!progress.snapshot().estimated);
    }

    #[test]
    fn accepts_one_video_and_canonicalizes_youtube_links() -> Result<()> {
        let expected = "https://www.youtube.com/watch?v=abcdefghijk";
        for url in [
            "https://www.youtube.com/watch?v=abcdefghijk&list=abc",
            "https://youtu.be/abcdefghijk?t=10",
            "https://m.youtube.com/shorts/abcdefghijk",
        ] {
            assert_eq!(Link::parse(url)?.url, expected);
        }
        for url in [
            "https://www.youtube.com/playlist?list=abc",
            "https://youtube.com.example.invalid/watch?v=abcdefghijk",
            "https://user@youtube.com/watch?v=abcdefghijk",
            "https://youtu.be/abcdefghijk/playlist",
            "https://youtube.com/watch?v=too-short",
            "file:///C:/video.mp4",
        ] {
            assert!(Link::parse(url).is_err(), "{url}");
        }
        Ok(())
    }

    #[test]
    fn imports_the_first_parseable_caption_track() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        fs::write(scratch.path().join("source.vi.vtt"), "unusable")?;
        let english = "WEBVTT\n\n00:00:00.000 --> 00:00:02.000\nHello!";
        fs::write(scratch.path().join("source.en.vtt"), english)?;
        assert_eq!(read_captions(scratch.path()).as_deref(), Some(english));
        Ok(())
    }

    #[test]
    fn publishes_a_project_video_only_after_a_successful_import() -> Result<()> {
        let root = tempfile::tempdir()?;
        let link = Link::parse("https://youtu.be/abcdefghijk")?;
        let project_id = "00000000000000000001-1";
        let cancelled_id = "00000000000000000002-1";
        let caption = "WEBVTT\n\n00:00:00.000 --> 00:00:02.000\nHello!";
        let import = |directory: &Path, args: &[&str]| -> Result<()> {
            if args.contains(&"--skip-download") {
                assert!(args.contains(&"--write-thumbnail"));
                fs::write(directory.join("source.webp"), b"thumbnail fixture")?;
            } else {
                fs::write(directory.join("source.mp4"), b"MP4 fixture")?;
                fs::write(
                    directory.join("source.info.json"),
                    br#"{"title":"Imported clip","duration":2.5}"#,
                )?;
            }
            Ok(())
        };
        let progress = Progress::default();
        let result = download_with(
            root.path(),
            project_id,
            &link,
            true,
            &progress,
            |_, directory, args, _, _| import(directory, args),
            |source, _, _| {
                assert!(source.is_file());
                Ok(caption.to_owned())
            },
        )?;
        assert_eq!(result.title, "Imported clip");
        assert_eq!(result.video.duration, Some(Duration::from_millis(2500)));
        assert_eq!(result.captions.as_deref(), Some(caption));
        assert!(result.video.path.starts_with(root.path()) && result.video.path.is_file());
        assert_eq!(
            fs::read(result.video.thumbnail.unwrap())?,
            b"thumbnail fixture"
        );

        let existing = download_with(
            root.path(),
            project_id,
            &link,
            false,
            &progress,
            |_, directory, args, _, _| {
                assert!(!args.contains(&"--write-subs"));
                import(directory, args)
            },
            |_, _, _| panic!("Existing subtitles must skip transcription"),
        )?;
        assert!(existing.captions.is_none());
        assert!(existing.video.thumbnail.unwrap().is_file());

        let result = download_with(
            root.path(),
            cancelled_id,
            &link,
            true,
            &progress,
            |_, directory, args, cancel, _| {
                import(directory, args)?;
                if args.contains(&"--skip-download") {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            },
            |_, _, _| panic!("A cancelled import must skip transcription"),
        );
        assert!(result.is_err());
        assert!(
            !root
                .path()
                .join("DubbingProjects/media")
                .join(cancelled_id)
                .exists()
        );
        Ok(())
    }
}
