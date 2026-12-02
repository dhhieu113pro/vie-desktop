use crate::{
    backend::{Artifact, Request},
    media::{self, LOCAL},
};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const MAX_SCENES: usize = 40;
const MAX_DRAFT: u64 = 2 * 1024 * 1024;
const MAX_IMAGE: u64 = 32 * 1024 * 1024;
const FPS: u32 = 25;
const SAMPLE_RATE: u32 = 24_000;
const SAMPLES_PER_FRAME: u32 = SAMPLE_RATE / FPS;
const MAX_FRAMES: u32 = FPS * 600;

// No serialized format changes: both editors turn their drafts into a transient
// video project only when the user exports.
pub enum Video {
    Compose(Project),
    Lecture(crate::lecture::Project),
}

impl Video {
    pub fn len(&self) -> usize {
        match self {
            Self::Compose(p) => p.scenes.len(),
            Self::Lecture(p) => p.slides.len(),
        }
    }

    pub fn narrated(&self) -> bool {
        match self {
            Self::Compose(p) => p.narrated(),
            Self::Lecture(p) => p.slides.iter().any(|s| s.spoken().is_some()),
        }
    }

    fn plan(self) -> Result<(Vec<RenderScene>, bool)> {
        match self {
            Self::Compose(p) => {
                p.validate()?;
                ensure!(
                    p.scenes.iter().any(|s| s.image.is_some()
                        || !s.title.trim().is_empty()
                        || !s.narration.trim().is_empty()),
                    "Add a title, image, or narration before exporting."
                );
                Ok((
                    p.scenes
                        .into_iter()
                        .map(|s| RenderScene {
                            narration: s.narration,
                            art: Visual::Compose {
                                title: s.title,
                                image: s.image,
                            },
                        })
                        .collect(),
                    p.portrait,
                ))
            }
            Self::Lecture(p) => {
                p.validate()?;
                ensure!(
                    p.slides.iter().any(|s| s.spoken().is_some()),
                    "Add slide text or narration before exporting."
                );
                let total = p.slides.len();
                let scenes = p
                    .slides
                    .iter()
                    .enumerate()
                    .map(|(i, slide)| {
                        let art = SlideCard::new(slide, i + 1, total)
                            .with_context(|| format!("Lecture slide {}", i + 1))?;
                        Ok(RenderScene {
                            narration: slide.spoken().unwrap_or_default(),
                            art: Visual::Lecture(art),
                        })
                    })
                    .collect::<Result<_>>()?;
                Ok((scenes, false))
            }
        }
    }
}

struct RenderScene {
    narration: String,
    art: Visual,
}

enum Visual {
    Compose {
        title: String,
        image: Option<PathBuf>,
    },
    Lecture(SlideCard),
}

struct SlideCard {
    heading: String,
    bullets: String,
    eyebrow: String,
    body_y: usize,
    minimum_frames: u32,
}

impl SlideCard {
    fn new(slide: &crate::lecture::Slide, number: usize, total: usize) -> Result<Self> {
        ensure!(
            !slide.title.contains('\0') && !slide.bullets.iter().any(|b| b.contains('\0')),
            "Remove invalid control characters from the title or bullets."
        );
        let heading = title_lines(&slide.title, 39);
        let heading_lines = heading.lines().count();
        let body_y = if heading.is_empty() {
            145
        } else {
            150 + heading_lines * 52
        };
        let bullets = slide
            .bullets
            .iter()
            .filter(|b| !b.trim().is_empty())
            .map(|b| format!("• {}", title_lines(b, 64).replace('\n', "\n  ")))
            .collect::<Vec<_>>()
            .join("\n");
        ensure!(
            heading_lines <= 5 && body_y + bullets.lines().count() * 34 <= 651,
            "This slide has too much text for a readable video card. Split it into more slides or shorten its title or bullets."
        );
        let words = slide.title.split_whitespace().count()
            + slide
                .bullets
                .iter()
                .map(|b| b.split_whitespace().count())
                .sum::<usize>();
        let min_seconds = words.div_ceil(3).max(3);
        Ok(Self {
            heading,
            bullets,
            eyebrow: format!("VIE LECTURE  /  {number:02} OF {total:02}"),
            body_y,
            minimum_frames: (min_seconds as u32).saturating_mul(FPS),
        })
    }

    fn filters(&self, dir: &Path, filters: &mut String) -> Result<()> {
        filters.push_str(",drawbox=x=86:y=112:w=1108:h=2:color=0x505050:t=fill");
        fs::write(dir.join("eyebrow.txt"), &self.eyebrow)?;
        filters.push_str(",drawtext=textfile=eyebrow.txt:expansion=none:font=monospace:fontsize=22:fontcolor=0xc6c6c6:x=86:y=68");
        if !self.heading.is_empty() {
            fs::write(dir.join("title.txt"), &self.heading)?;
            filters.push_str(",drawtext=textfile=title.txt:expansion=none:font=monospace:fontsize=42:fontcolor=white:x=86:y=142:line_spacing=10");
        }
        if !self.bullets.is_empty() {
            fs::write(dir.join("bullets.txt"), &self.bullets)?;
            write!(
                filters,
                ",drawtext=textfile=bullets.txt:expansion=none:font=monospace:fontsize=27:fontcolor=0xf2f2f2:x=86:y={}:line_spacing=7",
                self.body_y
            )?;
        }
        Ok(())
    }
}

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
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (1..=MAX_SCENES).contains(&self.scenes.len()),
            "Compose needs 1–{MAX_SCENES} scenes."
        );
        for (i, scene) in self.scenes.iter().enumerate() {
            ensure!(
                scene.title.chars().count() <= 80
                    && !scene.title.contains('\0')
                    && !scene.narration.contains('\0')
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
        media::check(&self.cancelled)
    }
}

fn ffmpeg(dir: &Path, args: &[&str], progress: &Progress) -> Result<()> {
    media::ffmpeg(dir, args, &progress.cancelled)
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

fn append_voice(
    audio: &mut hound::WavWriter<std::io::BufWriter<File>>,
    artifact: Option<Artifact>,
    frames_left: u32,
    minimum_frames: u32,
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
            "These videos are limited to ten minutes."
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
        .max(minimum_frames);
    ensure!(
        frames <= frames_left,
        "These videos are limited to ten minutes."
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
        let length = word.width();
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
            let advance = ch.width().unwrap_or_default();
            if col > 0 && col + advance > width {
                result.push('\n');
                col = 0;
            }
            result.push(ch);
            col += advance;
        }
    }
    result
}

pub fn render(
    video: Video,
    voice: &Request,
    output: &Path,
    progress: &Progress,
    mut say: impl FnMut(Request) -> Result<Artifact>,
) -> Result<()> {
    ensure!(
        output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "Choose an .mp4 output file."
    );
    let (scenes, portrait) = video.plan()?;
    let scratch = tempfile::tempdir()?;
    let dir = scratch.path();
    ffmpeg(dir, &["-version"], progress)?;
    let (w, h) = if portrait { (720, 1280) } else { (1280, 720) };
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
    for (i, scene) in scenes.into_iter().enumerate() {
        let result = (|| -> Result<()> {
            progress.check()?;
            let mut input = Vec::new();
            let canvas = format!("color=c=0x161616:s={w}x{h}:r={FPS}");
            let image = match &scene.art {
                Visual::Compose { image, .. } => image.as_deref(),
                Visual::Lecture(_) => None,
            };
            if let Some(path) = image {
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
            let minimum_frames = match &scene.art {
                Visual::Compose { .. } => 2 * FPS,
                Visual::Lecture(card) => card.minimum_frames,
            };
            let frames = append_voice(&mut soundtrack, artifact, frames_left, minimum_frames)?;
            frames_left -= frames;
            let mut filters = format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,setsar=1,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=0x161616"
            );
            if image.is_some() {
                filters.push_str(",loop=loop=-1:size=1:start=0");
            }
            match &scene.art {
                Visual::Compose { title, .. } => {
                    let title = title_lines(title, if portrait { 23 } else { 36 });
                    if !title.is_empty() {
                        fs::write(dir.join("title.txt"), title)?;
                        let y = if image.is_some() {
                            "h-th-60"
                        } else {
                            "(h-th)/2"
                        };
                        write!(
                            filters,
                            ",drawtext=textfile=title.txt:expansion=none:fontsize=30:fontcolor=white:x=(w-tw)/2:y={y}:box=1:boxcolor=black@0.7:boxborderw=18:line_spacing=10"
                        )?;
                    }
                }
                Visual::Lecture(card) => card.filters(dir, &mut filters)?,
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
        result.with_context(|| format!("Video scene {}", i + 1))?;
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
    media::publish_file(&dir.join("finished.mp4"), output, &progress.cancelled, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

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
                MAX_FRAMES,
                2 * FPS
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
        render(
            Video::Compose(project),
            &request,
            &output,
            &progress,
            |req| {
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
            },
        )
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

    fn lecture_fixture() -> crate::lecture::Project {
        crate::lecture::Project {
            title: "Test lecture".into(),
            lecturer: String::new(),
            slides: vec![
                crate::lecture::Slide {
                    title: "First topic".into(),
                    bullets: vec!["First bullet".into()],
                    narration: "Welcome to this lesson.".into(),
                },
                crate::lecture::Slide {
                    title: "Second topic".into(),
                    bullets: vec!["Next".into(), "Last".into()],
                    narration: String::new(),
                },
            ],
        }
    }

    #[test]
    fn lecture_card_keeps_visible_bullets_and_distinct_narration() {
        let (scenes, portrait) = Video::Lecture(lecture_fixture()).plan().unwrap();
        assert!(!portrait);
        let Visual::Lecture(one) = &scenes[0].art else {
            panic!("missing lecture card")
        };
        let Visual::Lecture(two) = &scenes[1].art else {
            panic!("missing lecture card")
        };
        assert_eq!(one.heading, "First topic");
        assert_eq!(one.bullets, "• First bullet");
        assert_eq!(two.bullets, "• Next\n• Last");
        assert_eq!(scenes[0].narration, "Welcome to this lesson.");
        assert_eq!(scenes[1].narration, "Second topic. Next. Last");
        assert!(one.minimum_frames >= 3 * FPS);
        assert_eq!(title_lines("世界您好", 4), "世界\n您好");
        let mut dense = lecture_fixture();
        dense.slides[0].bullets = vec!["long ".repeat(60); 20];
        assert!(
            format!("{:#}", Video::Lecture(dense).plan().err().unwrap()).contains("too much text")
        );
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264, fontconfig/drawtext, AAC, plus ffprobe"]
    fn exports_lecture_with_visible_bullets_and_ordered_voice() {
        use crate::backend::{Backend, Engine};
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("lecture.mp4");
        let request = Request {
            engine: Engine::Kokoro,
            voice: "af_heart".into(),
            language: Some("en-us".into()),
            speed: 1.,
            text: String::new(),
        };
        let progress = Progress::default();
        let mut backend =
            std::env::var_os("VIE_LECTURE_TEST_REAL_VOICE").map(|_| Backend::from_env().unwrap());
        let mut spoken = Vec::new();
        render(
            Video::Lecture(lecture_fixture()),
            &request,
            &output,
            &progress,
            |req| {
                spoken.push(req.text.clone());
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
                    duration_seconds: 1.,
                })
            },
        )
        .unwrap();
        assert_eq!(
            spoken,
            ["Welcome to this lesson.", "Second topic. Next. Last"]
        );
        assert_eq!(progress.complete.load(Ordering::Relaxed), 2);
        let probe: serde_json::Value = serde_json::from_slice(
            &media::ffprobe(
                dir.path(),
                [
                    "-show_streams",
                    "-show_format",
                    "-of",
                    "json",
                    "lecture.mp4",
                ],
                &progress.cancelled,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(probe["streams"][0]["codec_name"], "h264");
        assert_eq!(probe["streams"][0]["width"], 1280);
        assert_eq!(probe["streams"][0]["height"], 720);
        assert_eq!(probe["streams"][1]["codec_name"], "aac");
        let duration = probe["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((6.0..11.0).contains(&duration));
        let read_region = |at: String, y: u32| {
            let region = format!("crop=300:26:84:{y},format=gray");
            let frame = Command::new("ffmpeg")
                .current_dir(dir.path())
                .args([
                    "-v",
                    "error",
                    "-ss",
                    &at,
                    "-i",
                    "lecture.mp4",
                    "-vf",
                    &region,
                    "-frames:v",
                    "1",
                    "-f",
                    "rawvideo",
                    "-",
                ])
                .output()
                .unwrap();
            assert!(
                frame.status.success() && frame.stdout.len() == 300 * 26,
                "{}",
                String::from_utf8_lossy(&frame.stderr)
            );
            frame.stdout.iter().filter(|&&v| v > 160).count()
        };
        assert!(
            read_region("0.8".into(), 201) > 50,
            "First bullet was not visible"
        );
        assert_eq!(
            read_region("0.8".into(), 230),
            0,
            "Unexpected second bullet on the first slide"
        );
        assert!(
            read_region(format!("{:.2}", duration - 0.7), 230) > 50,
            "Second slide's last bullet was not visible"
        );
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
        assert!(media::publish_file(&a, &b, &progress.cancelled, true).is_err());
        assert_eq!(fs::read_to_string(b).unwrap(), "existing");
    }
}
