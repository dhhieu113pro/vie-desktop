use crate::{
    backend::Engine,
    speech::{self, Progress},
    subtitles::Cue,
    voice_catalog,
};
use anyhow::{Context, Result, ensure};
use sherpa_onnx::*;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

#[derive(Default)]
pub struct Cast {
    pub turns: Vec<(u64, u64, usize)>,
    pub suggestions: Vec<crate::voice_match::Suggestion>,
    // No entry means automatic. An explicit None selects the global voice.
    pub voices: HashMap<(usize, Engine), Option<&'static str>>,
    pub assignments: HashMap<(u64, u64), usize>,
    pub count: usize,
    pub requested: Option<u8>,
    pub solo: Option<usize>,
    pub muted: std::collections::HashSet<usize>,
    // Bind rendered cue order to its actual take. Edited source times must
    // never be used to gate the audio of an unrelated history entry.
    pub rendered: Option<(String, Vec<Option<usize>>)>,
}

impl Cast {
    pub fn caption(&self, cue: &Cue) -> String {
        match self.speaker(cue) {
            Some(id) => format!("S{}  ·  {}", id + 1, cue.text),
            None => cue.text.clone(),
        }
    }
    pub fn audible(&self, position: u64, take: Option<(&str, &[Cue])>) -> bool {
        if self.solo.is_none() && self.muted.is_empty() {
            return true;
        }
        let allowed = |id: usize| {
            self.solo
                .map_or_else(|| !self.muted.contains(&id), |solo| solo == id)
        };
        if let Some((take_id, captions)) = take {
            let Some((key, ids)) = &self.rendered else {
                return true;
            };
            if key != take_id {
                return true;
            }
            let index = captions.partition_point(|cue| cue.end_ms <= position);
            return ids
                .get(index)
                .copied()
                .flatten()
                .map_or(self.solo.is_none(), allowed);
        }
        let mut speech = false;
        for &(a, b, id) in &self.turns {
            if a > position {
                break;
            }
            if position < b {
                speech = true;
                if allowed(id) {
                    return true;
                }
            }
        }
        !speech && self.solo.is_none()
    }

    pub fn speaker(&self, c: &Cue) -> Option<usize> {
        if let Some(id) = self.assignments.get(&(c.start_ms, c.end_ms)) {
            return Some(*id);
        }
        let mut times = vec![0; self.count];
        for &(a, b, id) in &self.turns {
            if a >= c.end_ms {
                break;
            }
            times[id] += b.min(c.end_ms).saturating_sub(a.max(c.start_ms));
        }
        times
            .into_iter()
            .enumerate()
            .filter(|(_, ms)| *ms > 0)
            .max_by_key(|(_, ms)| *ms)
            .map(|(id, _)| id)
    }
    pub fn plan(
        &self,
        cues: &[Cue],
        engine: Engine,
        language: &'static str,
    ) -> Vec<Option<String>> {
        let available =
            voice_catalog::visible(engine, language, voice_catalog::VoiceFilter::All, "");
        cues.iter()
            .map(|cue| {
                let id = self.speaker(cue)?;
                let voice = match self.voices.get(&(id, engine)) {
                    Some(choice) => (*choice)?,
                    None if engine == Engine::Turbo => self.suggestions.get(id)?.row.voice.id,
                    None => return None,
                };
                available
                    .iter()
                    .any(|r| r.voice.id == voice)
                    .then(|| voice.to_owned())
            })
            .collect()
    }
}

fn model(root: &Path, progress: &Progress, archive: bool) -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let dir = root.join("Models/speakers");
    fs::create_dir_all(&dir)?;
    let (name, url, size, hash) = if archive {
        (
            "segmentation.onnx",
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2",
            6958444,
            "24615ee884c897d9d2ba09bb4d30da6bb1b15e685065962db5b02e76e4996488",
        )
    } else {
        (
            "embedding.onnx",
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx",
            39593762,
            "f1ee61be04000b50392a63442e5dd9feaea7e81dddd494d3647cf1c3d88a1498",
        )
    };
    let path = dir.join(name);
    let digest = if archive {
        "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079"
    } else {
        hash
    };
    progress.check()?;
    if path.is_file() && format!("{:x}", Sha256::digest(fs::read(&path)?)) == digest {
        return Ok(path);
    }
    progress.received.store(0, Ordering::Relaxed);
    progress.total.store(size, Ordering::Relaxed);
    progress
        .phase
        .store(speech::TRANSFERRING, Ordering::Relaxed);
    let response = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(180))
        .build()?
        .get(url)
        .send()?
        .error_for_status()?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    if archive {
        let mut bytes = Vec::new();
        speech::stream_model(response, &mut bytes, size, hash, progress)?;
        let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(bytes.as_slice()));
        let mut found = false;
        for item in tar.entries()? {
            let entry = item?;
            if entry.path()?.ends_with("model.onnx") {
                speech::stream_model(entry, &mut file, 5992913, digest, progress)?;
                found = true;
                break;
            }
        }
        ensure!(found, "Missing speaker segmentation model");
    } else {
        speech::stream_model(response, &mut file, size, hash, progress)?;
    }
    file.persist(&path)?;
    Ok(path)
}
pub fn detect(video: &Path, root: &Path, p: &Progress, requested: Option<u8>) -> Result<Cast> {
    let scratch = tempfile::tempdir()?;
    crate::dubbing::validate_speech_source(video, scratch.path(), &p.cancelled)?;
    let segmentation = model(root, p, true)?;
    let embedding = model(root, p, false)?;
    let samples = speech::extract_audio(video, scratch.path(), p)?;
    p.phase.store(speech::DETECTING, Ordering::Relaxed);
    let config = OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                model: Some(segmentation.to_string_lossy().into_owned()),
                window_shift_ratio: 0.1,
            },
            num_threads: 4,
            ..Default::default()
        },
        embedding: SpeakerEmbeddingExtractorConfig {
            model: Some(embedding.to_string_lossy().into_owned()),
            num_threads: 4,
            ..Default::default()
        },
        clustering: FastClusteringConfig {
            num_clusters: requested.map_or(-1, i32::from),
            threshold: 0.65,
            ..Default::default()
        },
        min_duration_on: 0.3,
        min_duration_off: 0.25,
    };
    let detector =
        OfflineSpeakerDiarization::create(&config).context("Cannot load speaker models")?;
    ensure!(
        detector.sample_rate() == 16000,
        "Unexpected speaker sample rate"
    );
    let result = detector
        .process_with_callback(&samples, |n, total| {
            p.percent.store(
                ((n as i64 * 100) / total.max(1) as i64).clamp(0, 99) as u8,
                Ordering::Relaxed,
            );
        })
        .context("Speaker detection failed")?;
    p.check()?;
    let mut cast = Cast {
        requested,
        ..Default::default()
    };
    let mut ids = HashMap::new();
    for s in result.sort_by_start_time() {
        let next = ids.len();
        let id = *ids.entry(s.speaker).or_insert(next);
        cast.turns.push((
            (s.start * 1000.).round() as u64,
            (s.end * 1000.).round() as u64,
            id,
        ));
    }
    cast.count = ids.len();
    ensure!(cast.count > 0, "No speakers detected");
    cast.suggestions = crate::voice_match::suggest(&samples, &cast.turns, cast.count);
    p.check()?;
    Ok(cast)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solo_follows_rendered_timing_and_leaves_other_takes_alone() {
        let mut c = Cast {
            turns: vec![(0, 100, 0), (100, 200, 1)],
            count: 2,
            solo: Some(1),
            ..Default::default()
        };
        assert!(!c.audible(90, None));
        assert!(c.audible(100, None));
        assert!(!c.audible(200, None));
        c.rendered = Some(("take".into(), vec![Some(0)]));
        let cues = [Cue {
            start_ms: 0,
            end_ms: 190,
            text: "one".into(),
        }];
        assert!(!c.audible(150, Some(("take", &cues))));
        assert!(c.audible(150, Some(("other", &cues))));
        c.solo = None;
        c.muted.insert(1);
        assert!(!c.audible(150, None));
    }

    #[test]
    fn automatic_turbo_voice_respects_overrides_and_engine_switches() {
        let mut cast = Cast {
            count: 1,
            turns: vec![(0, 1000, 0)],
            ..Default::default()
        };
        cast.suggestions = crate::voice_match::suggest(&[], &cast.turns, 1);
        let cues = [Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "Test".into(),
        }];
        let key = (0, Engine::Turbo);
        let expected = cast.suggestions[0].row.voice.id.to_owned();
        assert_eq!(
            cast.plan(&cues, Engine::Turbo, "vi"),
            [Some(expected.clone())]
        );
        assert_eq!(cast.plan(&cues, Engine::Kokoro, "en-us"), [None]);
        cast.voices.insert(key, Some("mai_anh"));
        assert_eq!(
            cast.plan(&cues, Engine::Turbo, "vi"),
            [Some("mai_anh".into())]
        );
        cast.voices.insert(key, None);
        assert_eq!(cast.plan(&cues, Engine::Turbo, "vi"), [None]);
        cast.voices.remove(&key);
        assert_eq!(cast.plan(&cues, Engine::Turbo, "vi"), [Some(expected)]);
    }

    #[test]
    fn uses_total_overlap_and_preserves_user_choice() {
        let mut c = Cast {
            turns: vec![(0, 300, 0), (300, 700, 1), (700, 1000, 0)],
            count: 2,
            ..Default::default()
        };
        let mut cue = Cue {
            start_ms: 0,
            end_ms: 1000,
            text: "hello".into(),
        };
        assert_eq!(c.speaker(&cue), Some(0));
        c.assignments.insert((0, 1000), 1);
        cue.text = "Xin chào".into();
        assert_eq!(c.speaker(&cue), Some(1));
        cue.start_ms = 1000;
        cue.end_ms = 2000;
        assert_eq!(c.speaker(&cue), None);
    }
    #[test]
    #[ignore = "Requires turns.json from real_speakers and installed Turbo"]
    fn real_turbo_presets() -> Result<()> {
        let root = PathBuf::from(std::env::var("VIE_WHISPER_TEST_DATA")?);
        let video = PathBuf::from(std::env::var("VIE_WHISPER_TEST_VIDEO")?);
        let scratch = tempfile::tempdir()?;
        let samples = speech::extract_audio(&video, scratch.path(), &Progress::default())?;
        let turns: Vec<(u64, u64, usize)> =
            serde_json::from_slice(&fs::read(root.join("turns.json"))?)?;
        let count = turns.iter().map(|t| t.2).max().context("No speakers")? + 1;
        let suggestions = crate::voice_match::suggest(&samples, &turns, count);
        let cast = Cast {
            turns,
            count,
            suggestions,
            ..Default::default()
        };
        let mut backend = crate::backend::Backend::from_env()?;
        for id in 0..count {
            let &(start_ms, end_ms, _) = cast
                .turns
                .iter()
                .find(|t| t.2 == id)
                .context("Missing speaker")?;
            let cue = Cue {
                start_ms,
                end_ms,
                text: "Xin chào, đây là giọng đọc được chọn cho nhân vật này.".into(),
            };
            let voice = cast.plan(std::slice::from_ref(&cue), Engine::Turbo, "vi")[0]
                .clone()
                .context("No preset")?;
            let audio = backend.synthesize(crate::backend::Request {
                engine: Engine::Turbo,
                language: Some("vi".into()),
                speed: 1.,
                voice: voice.clone(),
                text: cue.text,
            })?;
            ensure!(audio.duration_seconds > 0., "Empty sample");
            println!(
                "Speaker {}: {} ({:.1}s)",
                id + 1,
                voice,
                audio.duration_seconds
            );
            fs::write(root.join(format!("turbo-{}.wav", id + 1)), audio.wav)?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "Requires local video and model download"]
    fn real_speakers() -> Result<()> {
        let root = PathBuf::from(std::env::var("VIE_WHISPER_TEST_DATA")?);
        let video = PathBuf::from(std::env::var("VIE_WHISPER_TEST_VIDEO")?);
        let expected = std::env::var("VIE_TEST_SPEAKERS")
            .ok()
            .map(|v| v.parse::<u8>())
            .transpose()?;
        let cast = detect(&video, &root, &Progress::default(), expected)?;
        if let Some(n) = expected {
            assert_eq!(cast.count, usize::from(n));
        }
        println!("{} speakers, {} turns", cast.count, cast.turns.len());
        for (i, s) in cast.suggestions.iter().enumerate() {
            println!(
                "Speaker {}: {} {:?} {:?} Hz",
                i + 1,
                s.row.voice.label,
                s.row.gender,
                s.pitch_hz
            );
        }
        fs::write(root.join("turns.json"), serde_json::to_vec(&cast.turns)?)?;
        Ok(())
    }
}
