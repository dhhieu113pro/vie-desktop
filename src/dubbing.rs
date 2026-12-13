use crate::{
    media::{self, LOCAL},
    subtitles, text_import,
};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    time::Duration,
};

const MAX_SECONDS: f64 = 1_800.;
const MAX_SOURCE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub(crate) const VIDEO: &[&str] = &["-f", "mov", "-enable_drefs", "0", "-use_absolute_path", "0"];
const PROGRESS_PREFIX: &str = "vie-download:";

#[derive(Default)]
pub struct DownloadProgress {
    pub cancelled: AtomicBool,
    pub loading_transcript: AtomicBool,
    // Zero represents an unknown total. Known percentages are stored plus one.
    percent: AtomicU8,
}

pub struct DownloadedVideo {
    pub title: String,
    pub path: PathBuf,
    pub transcript: Result<Option<YoutubeTranscript>>,
}

pub struct YoutubeTranscript {
    pub cues: Vec<subtitles::Cue>,
    pub language: String,
}

fn downloader() -> Command {
    let mut command = media::command("yt-dlp");
    command.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--js-runtimes",
        "node",
        "--no-playlist",
        "--no-cache-dir",
        "--socket-timeout",
        "20",
    ]);
    command
}

fn is_youtube(url: &reqwest::Url) -> bool {
    matches!(
        url.host_str(),
        Some("youtube.com" | "www.youtube.com" | "m.youtube.com" | "youtu.be")
    )
}

impl DownloadProgress {
    pub fn percent(&self) -> Option<u8> {
        self.percent.load(Ordering::Relaxed).checked_sub(1)
    }

    fn read_line(&self, line: &[u8]) {
        let percent = std::str::from_utf8(line)
            .ok()
            .and_then(|line| line.trim().strip_prefix(PROGRESS_PREFIX))
            .and_then(|value| value.trim().strip_suffix('%'))
            .and_then(|value| value.trim().parse::<f32>().ok());
        if let Some(percent) = percent.filter(|value| (0.0..=100.0).contains(value)) {
            self.percent.fetch_max(percent as u8 + 1, Ordering::Relaxed);
        }
    }
}

pub fn video_link(input: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(input.trim()).context("Paste a YouTube or Douyin video link.")?;
    ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none(),
        "Use an HTTPS link to a single YouTube or Douyin video."
    );
    let path = url.path();
    let supported = match url.host_str() {
        Some("youtube.com" | "www.youtube.com" | "m.youtube.com") => {
            (path == "/watch"
                && url
                    .query_pairs()
                    .any(|(key, value)| key == "v" && !value.is_empty()))
                || path.starts_with("/shorts/")
                || path.starts_with("/live/")
        }
        Some("youtu.be" | "v.douyin.com") => path.len() > 1,
        Some("douyin.com" | "www.douyin.com") => {
            if path.trim_end_matches('/') == "/jingxuan"
                && let Some((_, id)) = url.query_pairs().find(|(key, id)| {
                    key == "modal_id"
                        && !id.is_empty()
                        && id.bytes().all(|byte| byte.is_ascii_digit())
                })
            {
                return Ok(reqwest::Url::parse(&format!(
                    "https://www.douyin.com/video/{id}"
                ))?);
            }
            path.starts_with("/video/") || path.starts_with("/share/video/")
        }
        _ => false,
    };
    ensure!(
        supported,
        "Use an HTTPS link to a single YouTube or Douyin video."
    );
    Ok(url)
}

pub fn download(
    url: reqwest::Url,
    douyin_cookies: Option<&Path>,
    import_transcript: bool,
    progress: &DownloadProgress,
    downloads: &Path,
) -> Result<DownloadedVideo> {
    fs::create_dir_all(downloads)?;
    let directory = tempfile::tempdir_in(downloads)?;
    let mut command = downloader();
    let fetch_transcript = import_transcript && is_youtube(&url);
    if fetch_transcript {
        command.args(["--write-info-json", "--output", "infojson:youtube"]);
    }
    let cookies = douyin_cookies
        .filter(|_| {
            matches!(
                url.host_str(),
                Some("douyin.com" | "www.douyin.com" | "v.douyin.com")
            )
        })
        .map(|source| -> Result<_> {
            local_input(source, &["txt"], 1024 * 1024)?;
            let scratch = tempfile::tempdir()?;
            let copy = scratch.path().join("cookies.txt");
            fs::copy(source, &copy).context("Could not read the Douyin cookies file")?;
            command.arg("--cookies").arg(copy);
            Ok(scratch)
        })
        .transpose()?;
    command
        .args([
            "--progress",
            "--newline",
            "--color",
            "never",
            "--progress-template",
            "download:vie-download:%(progress._percent_str)s",
            "--progress-delta",
            "0.2",
            "--no-mtime",
            "--match-filters",
            "!is_live & duration <= 1800",
            "--max-filesize",
            "1G",
            "--format",
            "best[ext=mp4]",
            "--print-to-file",
            "after_move:%(title)s",
            "title.txt",
            "--restrict-filenames",
            "--output",
            "%(title).100s [%(id)s].%(ext)s",
            "--",
        ])
        .arg(url.as_str());
    let output = tempfile::NamedTempFile::new_in(directory.path())?;
    let mut reader = BufReader::new(output.reopen()?);
    let mut line = Vec::new();
    media::run_with_poll(
        command,
        "yt-dlp",
        directory.path(),
        Stdio::from(output.reopen()?),
        &progress.cancelled,
        Duration::from_secs(600),
        || {
            while reader
                .read_until(b'\n', &mut line)
                .is_ok_and(|bytes| bytes > 0)
            {
                if line.last() != Some(&b'\n') {
                    break;
                }
                progress.read_line(&line);
                line.clear();
            }
        },
    )?;
    drop(cookies);
    let mut files = fs::read_dir(directory.path())?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        });
    let path = files.next().context(
        "No MP4 was downloaded. Choose a video with an available MP4 under 30 minutes and 1 GB.",
    )?;
    ensure!(
        files.next().is_none(),
        "The link returned more than one video."
    );
    local_input(&path, &["mp4"], 1024 * 1024 * 1024)?;
    let transcript = if fetch_transcript {
        progress.loading_transcript.store(true, Ordering::Relaxed);
        youtube_transcript(&url, directory.path(), &progress.cancelled)
    } else {
        Ok(None)
    };
    let title = fs::read_to_string(directory.path().join("title.txt")).unwrap_or_default();
    // Keep only the MP4, never the downloader's metadata or logs.
    let saved = tempfile::Builder::new()
        .prefix("video-")
        .tempdir_in(downloads)?;
    let destination = saved.path().join(path.file_name().unwrap());
    fs::rename(path, &destination)?;
    let _ = saved.keep();
    let path = destination;
    Ok(DownloadedVideo {
        title: title.trim().to_owned(),
        path,
        transcript,
    })
}

#[derive(Deserialize)]
struct SubtitleInventory {
    language: Option<String>,
    #[serde(default)]
    subtitles: BTreeMap<String, serde::de::IgnoredAny>,
    #[serde(default)]
    automatic_captions: BTreeMap<String, serde::de::IgnoredAny>,
}

fn youtube_transcript(
    url: &reqwest::Url,
    directory: &Path,
    cancel: &AtomicBool,
) -> Result<Option<YoutubeTranscript>> {
    let info = directory.join("youtube.info.json");
    let file = fs::File::open(&info)?;
    let inventory: SubtitleInventory = serde_json::from_reader(BufReader::new(file))?;
    let _ = fs::remove_file(info);
    let original = inventory
        .automatic_captions
        .keys()
        .find_map(|key| key.strip_suffix("-orig"));
    let language = inventory.language.as_deref().or(original);
    let track = language
        .and_then(|language| {
            inventory
                .subtitles
                .get_key_value(language)
                .map(|(key, _)| key)
                .or_else(|| {
                    inventory
                        .automatic_captions
                        .get_key_value(&format!("{language}-orig"))
                        .map(|(key, _)| key)
                })
                .or_else(|| {
                    inventory
                        .automatic_captions
                        .get_key_value(language)
                        .map(|(key, _)| key)
                })
        })
        .or_else(|| {
            inventory
                .automatic_captions
                .keys()
                .find(|key| key.ends_with("-orig"))
        })
        .or_else(|| inventory.subtitles.keys().find(|key| *key != "live_chat"));
    let Some(track) = track else {
        return Ok(None);
    };
    let mut command = downloader();
    command
        .args([
            "--skip-download",
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            &format!("^{}$", regex::escape(track)),
            "--sub-format",
            "json3/vtt",
            "--no-progress",
            "--output",
            "captions.%(ext)s",
            "--",
        ])
        .arg(url.as_str());
    media::run(
        command,
        "yt-dlp captions",
        directory,
        Stdio::null(),
        cancel,
        Duration::from_secs(60),
    )?;
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| name.starts_with("captions."))
        {
            let cues = match path.extension().and_then(OsStr::to_str) {
                Some("json3") => youtube_json3(&text_import::read_ext(&path, "json3")?)?,
                Some("vtt") => subtitles::parse(&text_import::read_ext(&path, "vtt")?)?,
                _ => continue,
            };
            if !cues.is_empty() {
                return Ok(Some(YoutubeTranscript {
                    cues,
                    language: track.trim_end_matches("-orig").to_owned(),
                }));
            }
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
struct YoutubeCaptions {
    events: Vec<YoutubeCaption>,
}

#[derive(Deserialize)]
struct YoutubeCaption {
    #[serde(rename = "tStartMs")]
    start_ms: u64,
    #[serde(rename = "dDurationMs", default)]
    duration_ms: u64,
    #[serde(default)]
    segs: Vec<YoutubeSegment>,
}

#[derive(Deserialize)]
struct YoutubeSegment {
    #[serde(default)]
    utf8: String,
}

fn youtube_json3(text: &str) -> Result<Vec<subtitles::Cue>> {
    let captions: YoutubeCaptions = serde_json::from_str(text)?;
    let mut cues: Vec<_> = captions
        .events
        .into_iter()
        .filter_map(|event| {
            let text: String = event.segs.into_iter().map(|segment| segment.utf8).collect();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let end_ms = event
                .start_ms
                .saturating_add(event.duration_ms)
                .min(subtitles::MAX_MS);
            (!text.is_empty() && end_ms > event.start_ms).then_some(subtitles::Cue {
                start_ms: event.start_ms,
                end_ms,
                text,
            })
        })
        .collect();
    cues.sort_by_key(|cue| cue.start_ms);
    for index in 1..cues.len() {
        let start = cues[index].start_ms;
        let previous = &mut cues[index - 1];
        previous.end_ms = previous.end_ms.min(start.max(previous.start_ms + 1));
    }
    let per_cue = cues.len().div_ceil(subtitles::MAX_CUES);
    if per_cue <= 1 {
        return Ok(cues);
    }
    Ok(cues
        .chunks(per_cue)
        .map(|group| subtitles::Cue {
            start_ms: group[0].start_ms,
            end_ms: group.last().expect("nonempty caption group").end_ms,
            text: group
                .iter()
                .map(|cue| cue.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        })
        .collect())
}

pub struct Preview {
    directory: tempfile::TempDir,
    pub duration_ms: u64,
}

impl Preview {
    pub fn image(&self) -> std::path::PathBuf {
        self.directory.path().join("frame.png")
    }
}

pub fn preview(video: &Path, at_ms: u64, cancel: &AtomicBool) -> Result<Preview> {
    local_input(video, &["mp4", "mov"], MAX_SOURCE_BYTES)?;
    let directory = tempfile::tempdir()?;
    let duration = video_duration(video, directory.path(), cancel)?;
    let preview = Preview {
        directory,
        duration_ms: (duration * 1000.).round() as u64,
    };
    let at = (at_ms as f64 / 1000.).min((duration - 0.1).max(0.));
    let mut args = Vec::new();
    add(&mut args, LOCAL);
    add(&mut args, VIDEO);
    add(&mut args, &["-ss", &format!("{at:.3}"), "-i"]);
    args.push(video.as_os_str().into());
    add(
        &mut args,
        &[
            "-map",
            "0:V:0",
            "-frames:v",
            "1",
            "-vf",
            "scale=640:-2",
            "-threads",
            "1",
        ],
    );
    args.push(preview.image().into_os_string());
    media::ffmpeg(preview.directory.path(), &args, cancel)?;
    ensure!(
        preview.image().is_file(),
        "No video frame is available at that time."
    );
    Ok(preview)
}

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

pub(crate) fn validate_speech_source(
    video: &Path,
    scratch: &Path,
    cancel: &AtomicBool,
) -> Result<f64> {
    local_input(video, &["mp4", "mov"], MAX_SOURCE_BYTES)?;
    video_duration(video, scratch, cancel)
}

pub(crate) fn has_audio(video: &Path, scratch: &Path, cancel: &AtomicBool) -> Result<bool> {
    let probe = crate::media::ffprobe(
        scratch,
        crate::media::LOCAL
            .iter()
            .chain(VIDEO)
            .chain(&[
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=index",
                "-of",
                "csv=p=0",
                "-i",
            ])
            .map(std::ffi::OsStr::new)
            .chain([video.as_os_str()]),
        cancel,
    )?;
    Ok(!probe.is_empty())
}

pub fn export(
    video: &Path,
    narration: &Path,
    captions: &Path,
    destination: &Path,
    original: u8,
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
    local_input(video, &["mp4", "mov"], MAX_SOURCE_BYTES)?;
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
    let mix = original > 0 && has_audio(video, dir.path(), cancel)?;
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
    add(&mut args, &["-f", "srt", "-i", "captions.srt"]);
    if mix {
        // Keep the dub at unity gain. Compensate limiter latency and pad the
        // longer track to the video duration, including gaps after narration.
        let graph = format!(
            "[0:a:0]aresample=48000:async=1:first_pts=0,volume={:.2}[bg];[1:a:0]asetpts=PTS-STARTPTS,aresample=48000,pan=stereo|c0=c0|c1=c0[voice];[voice][bg]amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.98:level=false:latency=true,apad[mix]",
            original.min(100) as f32 / 100.
        );
        add(&mut args, &["-filter_complex", &graph]);
    } else {
        add(&mut args, &["-af", "asetpts=PTS-STARTPTS,apad"]);
    }
    add(
        &mut args,
        &[
            "-map",
            "0:V:0",
            "-map",
            if mix { "[mix]" } else { "1:a:0" },
            "-map",
            "2:s:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-vf",
            "setpts=PTS-STARTPTS,fps=30,scale=w='min(1920,iw)':h='min(1920,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,tpad=stop_mode=clone:stop=-1",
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
        assert!(checked_duration(1800.0).is_ok());
        assert!(checked_duration(1800.5).is_err());
        assert!(
            export(&input, &input, &input, &input, 0, &AtomicBool::default())
                .unwrap_err()
                .to_string()
                .contains("existing files")
        );
        let output = dir.path().join("dubbed.mp4");
        assert!(export(&input, &input, &input, &output, 0, &AtomicBool::new(true)).is_err());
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
                voices: vec![],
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
        export(&video, &wav, &srt, &output, 0, &cancel).unwrap();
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
        let mixed = dir.path().join("mixed.mp4");
        export(&video, &wav, &srt, &mixed, 75, &cancel).unwrap();
        let rms = |path: &Path, at: &str| {
            let pcm = media::command("ffmpeg")
                .args(["-v", "error", "-ss", at, "-i"])
                .arg(path)
                .args(["-t", "0.45", "-ac", "2", "-ar", "48000", "-f", "s16le", "-"])
                .output()
                .unwrap();
            assert!(pcm.status.success() && !pcm.stdout.is_empty());
            (pcm.stdout
                .chunks_exact(2)
                .map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])).powi(2))
                .sum::<f64>()
                / (pcm.stdout.len() / 2) as f64)
                .sqrt()
        };
        let ratio = rms(&mixed, "0.2") / rms(&video, "0.2");
        println!("Original RMS ratio {ratio}");
        assert!((ratio - 0.75).abs() < 0.04, "Mix gain {ratio}");
        assert!(rms(&mixed, "1.4") > 500.);
        let silent = dir.path().join("silent.mp4");
        media::ffmpeg(
            dir.path(),
            [
                "-i",
                video.to_str().unwrap(),
                "-an",
                "-c:v",
                "copy",
                "silent.mp4",
            ],
            &cancel,
        )
        .unwrap();
        export(
            &silent,
            &wav,
            &srt,
            &dir.path().join("dub-only.mp4"),
            75,
            &cancel,
        )
        .unwrap();
        cancel.store(true, Ordering::Relaxed);
        assert!(
            export(
                &video,
                &wav,
                &srt,
                &dir.path().join("cancelled.mp4"),
                75,
                &cancel
            )
            .is_err()
        );
    }
}
