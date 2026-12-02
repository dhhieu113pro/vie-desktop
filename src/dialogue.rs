use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use anyhow::{Context as _, Result, bail};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

use crate::backend::{Artifact, Request};

pub const MAX_TURNS: usize = 100;
pub const MAX_SPEAKERS: usize = 16;
pub const MAX_GAP_MS: u32 = 2_000;
const MAX_SECONDS: u64 = 30 * 60;

#[derive(Debug, PartialEq, Eq)]
pub struct Turn {
    pub speaker: usize,
    pub text: String,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Script {
    pub speakers: Vec<String>,
    pub turns: Vec<Turn>,
}

fn speaker_marker(raw: &str, in_turn: bool) -> Option<(&str, &str)> {
    let line = raw.trim();
    if let Some(bracket) = line.strip_prefix('[') {
        let (name, tail) = bracket.split_once(']')?;
        return tail
            .trim_start()
            .strip_prefix(':')
            .map(|text| (name.trim(), text.trim()));
    }
    // An indented plain line belongs to the preceding turn. Bracket markers
    // still work with indentation, as they did before bare names were supported.
    if in_turn && raw.starts_with(char::is_whitespace) {
        return None;
    }
    let (name, text) = line.split_once(':')?;
    let name = name.trim();
    let text = text.trim();
    let letters = name.chars().count();
    if !(1..=40).contains(&letters)
        || !name.starts_with(char::is_alphabetic)
        || !name.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    ' ' | '.' | '-' | '_' | '\'' | '’' | '\u{300}'..='\u{36f}'
                )
        })
        || text.starts_with(['/', '\\'])
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "http" | "https" | "ftp" | "file" | "mailto" | "data" | "tel" | "urn"
        )
    {
        return None;
    }
    Some((name, text))
}

pub fn next_speaker_line(script: &Script, prefix: &str) -> Option<String> {
    if script.speakers.len() >= MAX_SPEAKERS || script.turns.len() >= MAX_TURNS {
        return None;
    }
    (1..=MAX_SPEAKERS)
        .map(|i| format!("{prefix} {i}"))
        .find(|name| !script.speakers.iter().any(|s| s.eq_ignore_ascii_case(name)))
        .map(|name| format!("[{name}]: "))
}

pub fn parse(source: &str) -> Result<Script> {
    let mut script = Script::default();
    let mut turn: Option<Turn> = None;
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            if let Some(turn) = turn.as_mut() {
                turn.text.push('\n');
            }
            continue;
        }
        if let Some((name, text)) = speaker_marker(raw, turn.is_some()) {
            if let Some(previous) = turn.take() {
                push_turn(&mut script, previous)?;
            }
            if name.is_empty() || name.chars().count() > 40 {
                bail!("Invalid speaker at line {}.", index + 1);
            }
            let speaker = match script.speakers.iter().position(|speaker| speaker == name) {
                Some(existing) => existing,
                None if script.speakers.len() < MAX_SPEAKERS => {
                    script.speakers.push(name.into());
                    script.speakers.len() - 1
                }
                None => bail!("Dialogue supports at most {MAX_SPEAKERS} speakers."),
            };
            turn = Some(Turn {
                speaker,
                text: text.into(),
            });
        } else if let Some(turn) = turn.as_mut() {
            if !turn.text.is_empty() {
                turn.text.push('\n');
            }
            turn.text.push_str(line);
        } else {
            bail!(
                "Start with Name: or [Name]: followed by their lines (line {}).",
                index + 1
            );
        }
    }
    if let Some(last) = turn {
        push_turn(&mut script, last)?;
    }
    Ok(script)
}

fn push_turn(script: &mut Script, mut turn: Turn) -> Result<()> {
    if turn.text.trim().is_empty() {
        bail!(
            "Speaker '{}' has an empty turn.",
            script.speakers[turn.speaker]
        );
    }
    if script.turns.len() >= MAX_TURNS {
        bail!("Dialogue supports at most {MAX_TURNS} turns.");
    }
    turn.text = turn.text.trim().into();
    script.turns.push(turn);
    Ok(())
}

#[derive(Default)]
pub struct Progress {
    pub cancelled: AtomicBool,
    pub complete: AtomicUsize,
}

pub struct Job {
    pub turns: Vec<Request>,
    pub gap_ms: u32,
    pub progress: Arc<Progress>,
}

pub fn render(
    job: Job,
    mut synthesize: impl FnMut(Request) -> Result<Artifact>,
) -> Result<Artifact> {
    if job.turns.is_empty() || job.turns.len() > MAX_TURNS || job.gap_ms > MAX_GAP_MS {
        bail!("Invalid dialogue plan.");
    }
    // At most one segment plus the output is held in memory. None of the
    // intermediate segments are written to History as separate takes.
    let mut output = Cursor::new(Vec::new());
    let mut output_ref = Some(&mut output);
    let mut writer = None;
    let mut frames = 0_u64;
    let mut rate = 0_u32;
    for (index, request) in job.turns.into_iter().enumerate() {
        check_cancelled(&job.progress)?;
        let artifact =
            synthesize(request).with_context(|| format!("Dialogue turn {}", index + 1))?;
        check_cancelled(&job.progress)?;
        let wav = WavReader::new(Cursor::new(artifact.wav))?;
        let spec = wav.spec();
        if spec.channels != 1
            || spec.bits_per_sample != 16
            || spec.sample_format != SampleFormat::Int
            || spec.sample_rate == 0
            || spec.sample_rate > 192_000
        {
            bail!("Dialogue synthesis returned an unexpected audio format.");
        }
        if writer.is_none() {
            rate = spec.sample_rate;
            writer = Some(WavWriter::new(
                output_ref.take().expect("writer created only once"),
                WavSpec {
                    channels: 1,
                    sample_rate: rate,
                    bits_per_sample: 16,
                    sample_format: SampleFormat::Int,
                },
            )?);
        } else if rate != spec.sample_rate {
            bail!("Dialogue segments have different sample rates.");
        }
        let dst = writer.as_mut().expect("writer initialized");
        let gap = if index == 0 {
            0
        } else {
            u64::from(rate) * u64::from(job.gap_ms) / 1000
        };
        frames = frames
            .checked_add(gap + u64::from(wav.duration()))
            .context("Dialogue duration overflow")?;
        if frames > u64::from(rate) * MAX_SECONDS {
            bail!("This dialogue is longer than 30 minutes.");
        }
        for _ in 0..gap {
            dst.write_sample(0_i16)?;
        }
        for sample in wav.into_samples::<i16>() {
            dst.write_sample(sample?)?;
        }
        job.progress.complete.store(index + 1, Ordering::Relaxed);
    }
    check_cancelled(&job.progress)?;
    writer.take().context("No dialogue audio")?.finalize()?;
    drop(writer);
    Ok(Artifact {
        wav: output.into_inner(),
        duration_seconds: frames as f64 / f64::from(rate),
        sample_rate: rate,
    })
}

fn check_cancelled(progress: &Progress) -> Result<()> {
    if progress.cancelled.load(Ordering::Relaxed) {
        bail!("Dialogue stopped; no incomplete take was saved.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Engine;

    fn request(text: &str) -> Request {
        Request {
            engine: Engine::Kokoro,
            text: text.into(),
            voice: "af_heart".into(),
            language: Some("en-us".into()),
            speed: 1.0,
        }
    }

    fn audio(value: i16, rate: u32) -> Result<Artifact> {
        let mut bytes = Cursor::new(Vec::new());
        let mut wav = WavWriter::new(
            &mut bytes,
            WavSpec {
                channels: 1,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )?;
        wav.write_sample(value)?;
        wav.finalize()?;
        Ok(Artifact {
            wav: bytes.into_inner(),
            sample_rate: rate,
            duration_seconds: 1. / f64::from(rate),
        })
    }

    #[test]
    fn original_markers_preserve_speaker_order_and_continuation() {
        let script =
            parse(" [Linh]: Xin chào\r\nmọi người.\r\n[Nam] : Chào Linh!\r\n[Linh]: Tạm biệt.")
                .unwrap();
        assert_eq!(script.speakers, ["Linh", "Nam"]);
        assert_eq!(
            script.turns.iter().map(|t| t.speaker).collect::<Vec<_>>(),
            [0, 1, 0]
        );
        assert_eq!(script.turns[0].text, "Xin chào\nmọi người.");
        assert!(parse("Lost preamble\n[A]: Hello").is_err());
        assert!(parse("[A]:\n[B]: Hey").is_err());
        assert!(parse("  ").unwrap().turns.is_empty());
    }

    #[test]
    fn reads_legacy_bare_names_without_treating_urls_or_indented_labels_as_speakers() {
        let script = parse("Linh: Chào.\nhttps://example.invalid/a\n  Note: private\n10:30 tomorrow\n [Nam]: Xin chào.\nLinh: Tạm biệt.").unwrap();
        assert_eq!(script.speakers, ["Linh", "Nam"]);
        assert_eq!(
            script.turns.iter().map(|s| s.speaker).collect::<Vec<_>>(),
            [0, 1, 0]
        );
        assert_eq!(
            script.turns[0].text,
            "Chào.\nhttps://example.invalid/a\nNote: private\n10:30 tomorrow"
        );
        let decomposed = parse("Nguye\u{302}\u{303}n: A sentence.\nD\u{301}ang: Salut.").unwrap();
        assert_eq!(decomposed.speakers.len(), 2);
        assert!(parse("https://example.invalid").is_err());
        assert!(parse("Linh:\nNam: Hello").is_err());
    }

    #[test]
    fn adds_next_unused_number_and_respects_limits() {
        let script = parse("speaker 1: Hello.\n[Speaker 3]: Hi.").unwrap();
        assert_eq!(
            next_speaker_line(&script, "Speaker").as_deref(),
            Some("[Speaker 2]: ")
        );
        let full = (1..=MAX_SPEAKERS)
            .map(|n| format!("Speaker {n}: Hello.\n"))
            .collect::<String>();
        assert!(next_speaker_line(&parse(&full).unwrap(), "Speaker").is_none());
    }

    #[test]
    fn renders_one_mono_wave_with_exact_interturn_silence() {
        let progress = Arc::new(Progress::default());
        let job = Job {
            turns: vec![request("one"), request("two")],
            gap_ms: 50,
            progress: progress.clone(),
        };
        let artifact =
            render(job, |r| audio(if r.text == "one" { 17 } else { -24 }, 1000)).unwrap();
        let wav = WavReader::new(Cursor::new(artifact.wav)).unwrap();
        let samples = wav
            .into_samples::<i16>()
            .collect::<hound::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(samples.len(), 52);
        assert_eq!(samples[0], 17);
        assert!(samples[1..51].iter().all(|sample| *sample == 0));
        assert_eq!(samples[51], -24);
        assert_eq!(progress.complete.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn stop_does_not_publish_partial_audio_and_rate_mismatch_fails() {
        let progress = Arc::new(Progress::default());
        let job = Job {
            turns: vec![request("one"), request("two")],
            gap_ms: 0,
            progress: progress.clone(),
        };
        let result = render(job, |_| {
            progress.cancelled.store(true, Ordering::Relaxed);
            audio(3, 24000)
        });
        assert!(result.unwrap_err().to_string().contains("stopped"));
        let mismatch = Job {
            turns: vec![request("one"), request("two")],
            gap_ms: 0,
            progress: Arc::new(Progress::default()),
        };
        assert!(
            render(mismatch, |r| audio(
                1,
                if r.text == "one" { 24000 } else { 48000 }
            ))
            .is_err()
        );
    }
}
