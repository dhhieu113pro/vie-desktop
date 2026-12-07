use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Video {
    pub path: PathBuf,
    pub duration: Option<Duration>,
    #[serde(default)]
    pub thumbnail: Option<PathBuf>,
}

impl Video {
    pub fn open(path: PathBuf) -> Result<Self> {
        crate::dubbing::check_video_source(&path)?;
        let mut file = File::open(&path)?;
        let size = file.metadata()?.len();
        let duration = movie_duration(&mut file, size);
        Ok(Self {
            path,
            duration,
            thumbnail: None,
        })
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Project {
    pub id: String,
    pub title: String,
    pub video: Option<Video>,
    #[serde(default)]
    pub youtube_url: Option<String>,
    pub subtitles: String,
    pub take_id: Option<String>,
    pub export: Option<PathBuf>,
    #[serde(default)]
    pub voice: Option<VoiceSettings>,
    #[serde(default)]
    pub reviewed: bool,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct VoiceSettings {
    pub engine: crate::backend::Engine,
    pub voice: String,
    pub language: String,
    pub speed: i32,
}

impl Project {
    pub fn new() -> Self {
        Self {
            id: format!(
                "{:020}-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos(),
                std::process::id()
            ),
            title: String::new(),
            video: None,
            youtube_url: None,
            subtitles: String::new(),
            take_id: None,
            export: None,
            voice: None,
            reviewed: false,
        }
    }

    pub fn title_or_filename(&self) -> &str {
        let title = self.title.trim();
        if !title.is_empty() {
            return title;
        }
        self.video
            .as_ref()
            .and_then(|video| video.path.file_stem())
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    pub fn matches(&self, keywords: &[&str]) -> bool {
        if keywords.is_empty() {
            return true;
        }
        let name = self
            .video
            .as_ref()
            .and_then(|video| video.path.file_name())
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let fields = format!("{} {name} {}", self.title, self.subtitles).to_lowercase();
        keywords.iter().all(|word| fields.contains(word))
    }

    pub fn load(root: &Path) -> Result<Vec<Self>> {
        let entries = match fs::read_dir(root.join("DubbingProjects")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut projects: Vec<Self> = entries
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let path = entry.path();
                if path.extension()?.to_str()? != "json" {
                    return None;
                }
                let project: Self = serde_json::from_reader(File::open(&path).ok()?).ok()?;
                (valid_id(&project.id) && path.file_stem()?.to_str()? == project.id)
                    .then_some(project)
            })
            .collect();
        projects.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(projects)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        ensure!(valid_id(&self.id), "Invalid dubbing project ID.");
        let directory = root.join("DubbingProjects");
        fs::create_dir_all(&directory)?;
        let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer(&mut temporary, self)?;
        temporary.persist(directory.join(format!("{}.json", self.id)))?;
        Ok(())
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    let Some((time, pid)) = id.split_once('-') else {
        return false;
    };
    time.len() == 20 && time.bytes().all(|b| b.is_ascii_digit()) && pid.parse::<u32>().is_ok()
}

// Read the movie header without loading the video or invoking an external process.
fn movie_duration(input: &mut (impl Read + Seek), size: u64) -> Option<Duration> {
    let movie = find_box(input, 0..size, b"moov")?;
    let header = find_box(input, movie, b"mvhd")?;
    if header.end - header.start < 20 {
        return None;
    }
    let mut bytes = [0; 32];
    let length = (header.end - header.start).min(32) as usize;
    input.seek(SeekFrom::Start(header.start)).ok()?;
    input.read_exact(&mut bytes[..length]).ok()?;
    let (scale, ticks) = match bytes[0] {
        0 => (
            u32::from_be_bytes(bytes[12..16].try_into().ok()?),
            u64::from(u32::from_be_bytes(bytes[16..20].try_into().ok()?)),
        ),
        1 if length >= 32 => (
            u32::from_be_bytes(bytes[20..24].try_into().ok()?),
            u64::from_be_bytes(bytes[24..32].try_into().ok()?),
        ),
        _ => return None,
    };
    if scale == 0
        || ticks == 0
        || ticks == u64::MAX
        || (bytes[0] == 0 && ticks == u64::from(u32::MAX))
    {
        return None;
    }
    Duration::try_from_secs_f64(ticks as f64 / f64::from(scale)).ok()
}

fn find_box(
    input: &mut (impl Read + Seek),
    bounds: Range<u64>,
    name: &[u8; 4],
) -> Option<Range<u64>> {
    let mut position = bounds.start;
    for _ in 0..16_384 {
        let remaining = bounds.end.checked_sub(position)?;
        if remaining < 8 {
            return None;
        }
        input.seek(SeekFrom::Start(position)).ok()?;
        let mut header = [0; 8];
        input.read_exact(&mut header).ok()?;
        let (size, prefix) = match u32::from_be_bytes(header[..4].try_into().ok()?) {
            0 => (remaining, 8),
            1 if remaining >= 16 => {
                let mut extended = [0; 8];
                input.read_exact(&mut extended).ok()?;
                (u64::from_be_bytes(extended), 16)
            }
            size => (u64::from(size), 8),
        };
        if !(prefix..=remaining).contains(&size) {
            return None;
        }
        let end = position + size;
        if &header[4..] == name {
            return Some(position + prefix..end);
        }
        position = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut bytes = ((body.len() as u32) + 8).to_be_bytes().to_vec();
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(body);
        bytes
    }

    #[test]
    fn duration_reads_both_movie_header_versions_and_rejects_truncation() {
        let mut v0 = [0; 20];
        v0[12..16].copy_from_slice(&1000u32.to_be_bytes());
        v0[16..20].copy_from_slice(&2500u32.to_be_bytes());
        let mut v1 = [0; 32];
        v1[0] = 1;
        v1[20..24].copy_from_slice(&1000u32.to_be_bytes());
        v1[24..32].copy_from_slice(&2500u64.to_be_bytes());
        for header in [&v0[..], &v1[..]] {
            let mut file = atom(b"mdat", b"video data");
            file.extend(atom(b"moov", &atom(b"mvhd", header)));
            let mut input = std::io::Cursor::new(&file);
            assert_eq!(
                movie_duration(&mut input, file.len() as u64),
                Some(Duration::from_millis(2500))
            );
            assert_eq!(movie_duration(&mut input, file.len() as u64 - 1), None);
        }
    }
}
