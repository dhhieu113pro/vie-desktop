//! App-owned derivations, separate from model packs. Never copy the source WAV.
use anyhow::{Context as _, Result, ensure};
use hound::{SampleFormat, WavReader};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use vie_core::vieneu::VoicePack;

const DIRECTORY: &str = "custom-voices";
const MAX_WAV_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PACK_BYTES: u64 = 512 * 1024;
const MAX_VOICES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    name: String,
    codes: Vec<[i64; 16]>,
    embedding: Vec<f32>,
}

pub fn is_id(id: &str) -> bool {
    id.strip_prefix("clone-")
        .and_then(|suffix| suffix.split_once('-'))
        .is_some_and(|(stamp, pid)| {
            stamp.len() == 20
                && (1..=10).contains(&pid.len())
                && stamp.bytes().chain(pid.bytes()).all(|b| b.is_ascii_digit())
        })
}

pub fn name(value: &str) -> Result<String> {
    let value = value.trim();
    ensure!(
        (1..=48).contains(&value.chars().count()) && !value.chars().any(char::is_control),
        "Enter a voice name of 1 to 48 characters."
    );
    Ok(value.to_owned())
}

fn path(root: &Path, id: &str) -> Result<PathBuf> {
    ensure!(is_id(id), "Invalid custom voice ID.");
    Ok(root.join(DIRECTORY).join(format!("{id}.json")))
}

fn samples_ok(codes: &[[i64; 16]], embedding: &[f32]) -> bool {
    !codes.is_empty()
        && codes.len() <= 1024
        && codes
            .iter()
            .flatten()
            .all(|value| (0..1024).contains(value))
        && embedding.len() == 192
        && embedding.iter().all(|n| n.is_finite())
        && embedding.iter().any(|n| n.abs() > 1e-10)
}

fn read(path: &Path) -> Result<Stored> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_PACK_BYTES,
        "Invalid custom voice file."
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PACK_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_PACK_BYTES,
        "Custom voice file is too large."
    );
    let pack: Stored = serde_json::from_slice(&bytes)?;
    ensure!(
        pack.version == 1
            && name(&pack.name)? == pack.name
            && samples_ok(&pack.codes, &pack.embedding),
        "Custom voice data is invalid."
    );
    Ok(pack)
}

pub(crate) fn revision(root: &Path, id: &str) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let pack = read(&path(root, id)?)?;
    let mut hash = Sha256::new();
    hash.update(b"vie-desktop-custom-voice-v1\0");
    for frame in pack.codes {
        for code in frame {
            hash.update(code.to_le_bytes());
        }
    }
    for sample in pack.embedding {
        hash.update(sample.to_le_bytes());
    }
    Ok(hash.finalize().into())
}

pub fn list(root: &Path) -> Result<Vec<Voice>> {
    let items = match fs::read_dir(root.join(DIRECTORY)) {
        Ok(items) => items,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut voices = Vec::new();
    for entry in items.flatten().take(MAX_VOICES * 2) {
        let file = entry.path();
        if file.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = file
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|id| is_id(id))
        else {
            continue;
        };
        if let Ok(saved) = read(&file) {
            voices.push(Voice {
                id: id.into(),
                name: saved.name,
            });
        }
    }
    voices.sort_unstable_by(|a, b| b.id.cmp(&a.id));
    Ok(voices)
}

pub fn save(root: &Path, label: &str, pack: VoicePack) -> Result<Voice> {
    let label = name(label)?;
    ensure!(
        samples_ok(&pack.codes, &pack.emb),
        "The engine returned an invalid custom voice."
    );
    ensure!(
        list(root)?.len() < MAX_VOICES,
        "The custom voice library is full."
    );
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let id = format!("clone-{stamp:020}-{}", std::process::id());
    let dest = path(root, &id)?;
    let directory = root.join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(&directory)?;
    let stored = Stored {
        version: 1,
        name: label.clone(),
        codes: pack.codes,
        embedding: pack.emb.into(),
    };
    serde_json::to_writer(&mut temp, &stored)?;
    temp.persist_noclobber(dest).map_err(|e| e.error)?;
    Ok(Voice { id, name: label })
}

pub fn display_name(root: &Path, id: &str) -> Result<String> {
    Ok(read(&path(root, id)?)?.name)
}

pub fn load(root: &Path, id: &str) -> Result<VoicePack> {
    let file = path(root, id)?;
    let pack = read(&file)
        .context("Could not load this custom voice. Select a preset or create it again.")?;
    let embedding = pack
        .embedding
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid voice embedding."))?;
    Ok(VoicePack {
        codes: pack.codes,
        emb: embedding,
        dir: file,
    })
}

pub fn remove(root: &Path, id: &str) -> Result<()> {
    fs::remove_file(path(root, id)?).context("Could not delete the selected custom voice")
}

pub fn read_reference(path: &Path) -> Result<(Vec<f32>, u32)> {
    read_audio(path, 8)
}
pub fn read_clip(path: &Path) -> Result<(Vec<f32>, u32)> {
    read_audio(path, 600)
}
fn read_audio(path: &Path, seconds: usize) -> Result<(Vec<f32>, u32)> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_WAV_BYTES,
        "Choose a regular WAV file under 64 MB."
    );
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav")),
        "Choose a WAV recording."
    );
    let mut reader =
        WavReader::new(BufReader::new(File::open(path)?)).context("Open the WAV recording")?;
    let spec = reader.spec();
    ensure!(
        (1..=2).contains(&spec.channels)
            && (8_000..=96_000).contains(&spec.sample_rate)
            && match spec.sample_format {
                SampleFormat::Int => (8..=32).contains(&spec.bits_per_sample),
                SampleFormat::Float => spec.bits_per_sample == 32,
            },
        "Choose mono or stereo PCM WAV at 8–96 kHz."
    );
    ensure!(
        reader.duration() >= spec.sample_rate,
        "Choose a clip with at least one second of speech."
    );
    let sample_limit = (spec.sample_rate as usize) * seconds * usize::from(spec.channels);
    let samples = match spec.sample_format {
        SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .take(sample_limit)
                .map(|sample| sample.map(|n| n as f32 / scale))
                .collect::<Result<Vec<_>, _>>()?
        }
        SampleFormat::Float => reader
            .samples::<f32>()
            .take(sample_limit)
            .collect::<Result<Vec<_>, _>>()?,
    };
    ensure!(
        samples.iter().all(|sample| sample.is_finite()),
        "The WAV contains invalid samples."
    );
    let channels = usize::from(spec.channels);
    let mono = samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().map(|x| x.clamp(-1., 1.)).sum::<f32>() / channels as f32)
        .collect::<Vec<_>>();
    let peak = mono.iter().fold(0.0_f32, |max, n| max.max(n.abs()));
    ensure!(
        mono.len() >= spec.sample_rate as usize && peak >= 0.001,
        "This clip is silent or too quiet. Choose clear speech."
    );
    Ok((mono, spec.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_is_local_bounded_and_delete_is_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let voice = save(
            root,
            "  Giọng thử  ",
            VoicePack {
                codes: vec![[42; 16]],
                emb: [0.5; 192],
                dir: PathBuf::new(),
            },
        )
        .unwrap();
        assert_eq!(list(root).unwrap(), [voice.clone()]);
        assert_eq!(load(root, &voice.id).unwrap().codes, [[42; 16]]);
        assert!(load(root, "../reference.wav").is_err());
        assert!(remove(root, "ngoc_huyen").is_err());
        let wav = root.join("reference.wav");
        fs::write(&wav, b"outside the voice directory").unwrap();
        remove(root, &voice.id).unwrap();
        assert!(wav.exists());
        assert!(list(root).unwrap().is_empty());
    }

    #[test]
    fn wav_trims_to_eight_seconds_and_rejects_silence() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fixture.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let write = |sample| {
            let mut wav = hound::WavWriter::create(&file, spec).unwrap();
            for _ in 0..144_000 {
                wav.write_sample::<i16>(sample).unwrap();
            }
            wav.finalize().unwrap();
        };
        write(2000);
        assert_eq!(read_reference(&file).unwrap().0.len(), 64_000);
        write(0);
        assert!(read_reference(&file).is_err());
    }
}
