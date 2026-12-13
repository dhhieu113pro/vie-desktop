use std::{
    fmt::Write as _,
    io::Cursor,
    sync::{Arc, atomic::Ordering},
};

use anyhow::{Context as _, Result, anyhow, bail};
use hound::{SampleFormat, WavReader, WavWriter};

use crate::{
    backend::{Artifact, Request},
    dialogue::Progress,
};

pub const MAX_CUES: usize = 300;
pub const MAX_MS: u64 = 30 * 60 * 1000;

#[derive(Debug, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

pub fn parse(text: &str) -> Result<Vec<Cue>> {
    let mut result = Vec::new();
    let mut block = Vec::new();
    let normalized = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = normalized.lines().peekable();
    let vtt = lines.peek().is_some_and(|line| {
        line.strip_prefix("WEBVTT")
            .is_some_and(|tail| tail.is_empty() || tail.starts_with([' ', '\t']))
    });
    if vtt {
        lines.next();
        for line in lines.by_ref() {
            if line.trim().is_empty() {
                break;
            }
            if line.contains("-->") {
                bail!("WebVTT needs a blank line after its header.");
            }
        }
    }
    for line in lines.chain(std::iter::once("")) {
        if !line.trim().is_empty() {
            block.push(line.trim());
            continue;
        }
        if block.is_empty() {
            continue;
        }
        if vtt
            && (matches!(block[0], "NOTE" | "STYLE" | "REGION")
                || block[0]
                    .strip_prefix("NOTE")
                    .is_some_and(|tail| tail.starts_with([' ', '\t'])))
        {
            block.clear();
            continue;
        }
        let index = result.len() + 1;
        let cue = parse_block(&block, vtt).with_context(|| format!("Subtitle cue {index}"))?;
        if result
            .last()
            .is_some_and(|prev: &Cue| prev.start_ms > cue.start_ms)
        {
            bail!("Subtitle cue {index} starts before the previous cue.");
        }
        if index > MAX_CUES {
            bail!("Split this script into {MAX_CUES} cues or fewer.");
        }
        result.push(cue);
        block.clear();
    }
    Ok(result)
}

fn parse_block(lines: &[&str], vtt: bool) -> Result<Cue> {
    let index = usize::from(if vtt {
        !lines[0].contains("-->")
    } else {
        lines[0].bytes().all(|b| b.is_ascii_digit())
    });
    let (start, end) = lines
        .get(index)
        .and_then(|s| s.split_once("-->"))
        .context("Expected a subtitle time range (00:00:00,000 --> 00:00:01,000).")?;
    let start_ms = time_ms(start.trim(), vtt)?;
    let end_ms = time_ms(end.split_whitespace().next().unwrap_or_default(), vtt)?;
    if start_ms >= end_ms || end_ms > MAX_MS {
        bail!("Cue needs a positive duration within the first 30 minutes.");
    }
    let text = lines[index + 1..].join("\n");
    let text = if vtt { plain_vtt(&text) } else { text };
    if text.trim().is_empty() {
        bail!("Cue has no text.");
    }
    Ok(Cue {
        start_ms,
        end_ms,
        text,
    })
}

fn time_ms(value: &str, vtt: bool) -> Result<u64> {
    let invalid = || anyhow!("Invalid timecode '{value}'.");
    let (main, millis) = if vtt {
        value.split_once('.')
    } else {
        value.split_once([',', '.'])
    }
    .ok_or_else(invalid)?;
    let parts: Vec<_> = main.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [m, s] if vtt => ("00", *m, *s),
        _ => return Err(invalid()),
    };
    if hours.len() != 2
        || minutes.len() != 2
        || seconds.len() != 2
        || millis.len() != 3
        || ![hours, minutes, seconds, millis]
            .iter()
            .all(|v| v.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(invalid());
    }
    let (h, m, s, ms): (u64, u64, u64, u64) = (
        hours.parse()?,
        minutes.parse()?,
        seconds.parse()?,
        millis.parse()?,
    );
    if m >= 60 || s >= 60 {
        return Err(invalid());
    }
    Ok(((h * 60 + m) * 60 + s) * 1000 + ms)
}

fn plain_vtt(source: &str) -> String {
    let mut text = String::new();
    let mut rest = source;
    while let Some(open) = rest.find('<') {
        let suffix = &rest[open + 1..];
        let Some(close) = suffix.find('>') else {
            break;
        };
        let tag = suffix[..close].trim().trim_start_matches('/');
        let kind = tag.split(['.', ' ']).next().unwrap_or_default();
        text.push_str(&rest[..open]);
        if !matches!(kind, "b" | "i" | "u" | "v" | "c" | "lang" | "ruby" | "rt")
            && time_ms(tag, true).is_err()
        {
            text.push_str(&rest[open..open + close + 2]);
        }
        rest = &suffix[close + 1..];
    }
    text.push_str(rest);
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&lrm;", "")
        .replace("&rlm;", "")
        .replace("&amp;", "&")
}

pub fn stamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn srt(cues: &[Cue]) -> String {
    let mut text = String::new();
    for (index, cue) in cues.iter().enumerate() {
        writeln!(
            text,
            "{}\n{} --> {}\n{}\n",
            index + 1,
            stamp(cue.start_ms),
            stamp(cue.end_ms),
            cue.text
        )
        .expect("writing to a String cannot fail");
    }
    text
}

pub struct Job {
    pub voices: Vec<Option<String>>,
    pub cues: Vec<Cue>,
    pub progress: Arc<Progress>,
}

#[derive(Default, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Fit {
    pub adjusted: usize,
    #[serde(default)]
    pub natural_ms: Vec<u64>,
    pub fastest: f64,
    pub rapid: Vec<usize>,
}

fn compress(
    samples: Vec<i16>,
    spec: hound::WavSpec,
    budget: usize,
    progress: &Progress,
    index: usize,
    fit: &mut Fit,
) -> Result<Vec<i16>> {
    if samples.len() <= budget {
        return Ok(samples);
    }
    if budget < spec.sample_rate as usize / 10 || samples.len() > budget * 4 {
        bail!(
            "Cue {} needs a shorter translation or a longer time slot.",
            index + 1
        )
    }
    let dir = tempfile::tempdir()?;
    let mut wav = WavWriter::create(dir.path().join("in.wav"), spec)?;
    for &sample in &samples {
        wav.write_sample(sample)?
    }
    wav.finalize()?;
    // atempo works in audio windows. Measure its actual output and retry
    // from the original if rounding leaves speech past the next cue.
    let mut speed = samples.len() as f64 / budget as f64;
    for _ in 0..4 {
        let mut chain = vec![];
        let mut factor = speed;
        while factor > 2. {
            chain.push("atempo=2".to_owned());
            factor /= 2.;
        }
        chain.push(format!("atempo={factor:.8}"));
        crate::media::ffmpeg(
            dir.path(),
            [
                "-i",
                "in.wav",
                "-af",
                &chain.join(","),
                "-c:a",
                "pcm_s16le",
                "out.wav",
            ],
            &progress.cancelled,
        )?;
        let result = WavReader::open(dir.path().join("out.wav"))?
            .into_samples::<i16>()
            .collect::<hound::Result<Vec<_>>>()?;
        if result.is_empty() {
            bail!("Empty audio after fitting cue {}", index + 1)
        }
        if result.len() <= budget {
            fit.adjusted += 1;
            fit.fastest = fit.fastest.max(speed);
            if speed > 1.5 {
                fit.rapid.push(index + 1)
            }
            return Ok(result);
        }
        speed *= result.len() as f64 / budget as f64 + 0.01;
    }
    bail!(
        "Could not fit cue {} without cutting audio. Shorten the line.",
        index + 1
    )
}

pub fn refit(
    wav: &std::path::Path,
    rendered: &[Cue],
    target: &[Cue],
    progress: &Progress,
) -> Result<(Artifact, String, Fit)> {
    if rendered.len() != target.len() || rendered.iter().zip(target).any(|(a, b)| a.text != b.text)
    {
        bail!("The text changed. Generate dubbed audio again to fit the edited cues.");
    }
    let mut reader = WavReader::open(wav)?;
    let spec = reader.spec();
    let at = |ms: u64| (ms * spec.sample_rate as u64 / 1000) as u32;
    assemble(target, progress, true, |i, _| {
        let c = &rendered[i];
        let start = at(c.start_ms);
        let end = at(c.end_ms).min(reader.duration());
        if end <= start {
            bail!("Invalid timing for cue {}", i + 1)
        }
        reader.seek(start)?;
        let samples = reader
            .samples::<i16>()
            .take((end - start) as usize)
            .collect::<hound::Result<Vec<_>>>()?;
        Ok((spec, samples))
    })
}
pub fn render(
    job: Job,
    settings: &Request,
    synthesize: impl FnMut(Request) -> Result<Artifact>,
) -> Result<(Artifact, String)> {
    let (audio, text, _) = render_timed(job, settings, synthesize, false)?;
    Ok((audio, text))
}

pub fn render_timed(
    job: Job,
    settings: &Request,
    mut synthesize: impl FnMut(Request) -> Result<Artifact>,
    fit: bool,
) -> Result<(Artifact, String, Fit)> {
    assemble(&job.cues, &job.progress, fit, |index, cue| {
        let mut spoken = cue.text.clone();
        for tag in [
            "<i>", "</i>", "<b>", "</b>", "<u>", "</u>", "<I>", "</I>", "<B>", "</B>", "<U>",
            "</U>",
        ] {
            spoken = spoken.replace(tag, "");
        }
        let request = Request {
            text: spoken,
            engine: settings.engine,
            voice: job
                .voices
                .get(index)
                .and_then(Clone::clone)
                .unwrap_or_else(|| settings.voice.clone()),
            language: settings.language.clone(),
            speed: settings.speed,
        };
        let audio = synthesize(request).with_context(|| format!("Subtitle cue {}", index + 1))?;
        if job.progress.cancelled.load(Ordering::Relaxed) {
            bail!("Subtitles stopped. No incomplete take was saved.");
        }
        let wav = WavReader::new(Cursor::new(audio.wav))?;
        let spec = wav.spec();
        let samples = wav
            .into_samples::<i16>()
            .collect::<hound::Result<Vec<_>>>()?;
        Ok((spec, samples))
    })
}

fn assemble(
    cues: &[Cue],
    progress: &Progress,
    fit: bool,
    mut clip: impl FnMut(usize, &Cue) -> Result<(hound::WavSpec, Vec<i16>)>,
) -> Result<(Artifact, String, Fit)> {
    let mut report = Fit::default();
    let mut output = Cursor::new(Vec::new());
    let mut output_ref = Some(&mut output);
    let mut writer = None;
    let mut rate = 0;
    let mut position = 0_u64;
    let mut last_end = 0;
    let mut transcript = String::new();
    for (index, cue) in cues.iter().enumerate() {
        if progress.cancelled.load(Ordering::Relaxed) {
            bail!("Subtitles stopped. No incomplete take was saved.");
        }
        let (spec, mut samples) = clip(index, cue)?;
        if spec.channels != 1
            || spec.bits_per_sample != 16
            || spec.sample_format != SampleFormat::Int
            || spec.sample_rate == 0
            || spec.sample_rate > 192_000
            || samples.is_empty()
        {
            bail!("Subtitle synthesis returned an invalid audio format.");
        }
        if writer.is_none() {
            writer = Some(WavWriter::new(
                output_ref.take().expect("allocate one WAV"),
                spec,
            )?);
            rate = u64::from(spec.sample_rate);
        } else if rate != u64::from(spec.sample_rate) {
            bail!("Subtitle clips have different sample rates.");
        }
        let original = (cue.start_ms * rate).div_ceil(1000);
        if fit {
            report
                .natural_ms
                .push((samples.len() as u64 * 1000).div_ceil(rate));
            let until = cues
                .get(index + 1)
                .map_or(cue.end_ms, |next| next.start_ms.min(cue.end_ms));
            if until <= cue.start_ms {
                bail!(
                    "Cue {} has no available time. Separate overlapping starts.",
                    index + 1
                )
            }
            let budget = (until * rate / 1000).saturating_sub(original);
            samples = compress(samples, spec, budget as usize, progress, index, &mut report)?;
        }
        let start = original.max(position);
        let end = start + samples.len() as u64;
        if end > MAX_MS * rate / 1000 {
            bail!("Rendered subtitles exceed 30 minutes.");
        }
        let dst = writer.as_mut().expect("WAV initialized");
        for _ in position..start {
            dst.write_sample(0_i16)?;
        }
        for sample in samples {
            dst.write_sample(sample)?;
        }
        let start_ms = if fit {
            cue.start_ms
        } else {
            (start * 1000).div_ceil(rate)
        };
        let end_ms = (end * 1000).div_ceil(rate).max(start_ms + 1);
        writeln!(
            transcript,
            "{}\n{} --> {}\n{}\n",
            index + 1,
            stamp(start_ms),
            stamp(end_ms),
            cue.text
        )?;
        position = end;
        last_end = last_end.max(cue.end_ms);
        progress.complete.store(index + 1, Ordering::Relaxed);
    }
    if progress.cancelled.load(Ordering::Relaxed) {
        bail!("Subtitles stopped. No incomplete take was saved.");
    }
    let mut completed = writer.take().context("No subtitle audio.")?;
    drop(writer);
    let final_position = position.max(last_end * rate / 1000);
    for _ in position..final_position {
        completed.write_sample(0_i16)?;
    }
    completed.finalize()?;
    Ok((
        Artifact {
            wav: output.into_inner(),
            duration_seconds: final_position as f64 / rate as f64,
            sample_rate: rate as u32,
        },
        transcript,
        report,
    ))
}

#[cfg(test)]
#[test]
#[ignore = "Needs FFmpeg and a saved dub in VIE_FIT_SAMPLE"]
fn real_fit() -> Result<()> {
    let base = std::path::PathBuf::from(std::env::var("VIE_FIT_SAMPLE")?);
    let input = parse(&std::fs::read_to_string(base.with_extension("script"))?)?;
    let rendered = parse(&std::fs::read_to_string(base.with_extension("srt"))?)?;
    let (audio, srt, report) = refit(
        &base.with_extension("wav"),
        &rendered,
        &input,
        &Progress::default(),
    )?;
    let actual = parse(&srt)?;
    println!(
        "{} cues, {:.3}s, {report:?}",
        actual.len(),
        audio.duration_seconds
    );
    assert_eq!(actual.len(), input.len());
    for (new, old) in actual.iter().zip(input) {
        assert_eq!(new.start_ms, old.start_ms);
        assert!(new.end_ms <= old.end_ms);
        assert_eq!(new.text, old.text);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Engine;
    use hound::WavSpec;

    #[test]
    fn webvtt_reads_short_times_comments_cue_ids_and_plain_text() {
        let input = "\u{feff}WEBVTT - Lesson\r\nKind: captions\r\n\r\nNOTE a comment\r\nignored\r\n\r\ncue-id\r\n00:01.250 --> 00:00:02.500 align:start\r\n<v Linh><c.blue>Hi &amp; bye</c></v>\r\n\r\n00:02.500 --> 00:03.000\r\n<00:02.750><i>Next</i>";
        let cues = parse(input).unwrap();
        assert_eq!(
            cues[0],
            Cue {
                start_ms: 1250,
                end_ms: 2500,
                text: "Hi & bye".into()
            }
        );
        assert_eq!(cues[1].text, "Next");
        assert!(parse("WEBVTT\n00:01.000 --> 00:03.000\nBad").is_err());
    }

    #[test]
    fn parses_srt_bom_crlf_and_multiline_but_rejects_bad_timecodes_and_order() {
        let text = "\u{feff}1\r\n00:00:00,250 --> 00:00:01,000 X1:10\r\nXin chào\r\nVie.\r\n\r\n00:00:01.000 --> 00:00:02.000\r\nNext";
        let cues = parse(text).unwrap();
        assert_eq!(
            cues[0],
            Cue {
                start_ms: 250,
                end_ms: 1000,
                text: "Xin chào\nVie.".into()
            }
        );
        assert_eq!(cues[1].start_ms, 1000);
        assert!(parse("00:70:00,000 --> 00:71:00,000\nInvalid").is_err());
        assert!(parse("00:00:01,000 --> 00:00:00,999\nInvalid").is_err());
        assert!(parse("00:00:01,000 --> 00:00:02,000\nFirst\n\n00:00:00,000 --> 00:00:01,000\nOut of order").is_err());
    }

    fn audio(samples: &[i16]) -> Result<Artifact> {
        let mut bytes = Cursor::new(Vec::new());
        let mut wav = WavWriter::new(
            &mut bytes,
            WavSpec {
                channels: 1,
                sample_rate: 1000,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )?;
        for &sample in samples {
            wav.write_sample(sample)?;
        }
        wav.finalize()?;
        Ok(Artifact {
            wav: bytes.into_inner(),
            sample_rate: 1000,
            duration_seconds: samples.len() as f64 / 1000.,
        })
    }

    #[test]
    fn uses_actual_audio_timing_and_moves_overlapping_turns_without_truncation() {
        let cues = parse(
            "00:00:00,002 --> 00:00:00,004\n<i>One</i>\n\n00:00:00,003 --> 00:00:00,007\nTwo",
        )
        .unwrap();
        let p = Arc::new(Progress::default());
        let request = Request {
            engine: Engine::Kokoro,
            voice: "af_heart".into(),
            language: None,
            speed: 1.,
            text: "".into(),
        };
        let (result, srt) = render(
            Job {
                cues,
                voices: vec![Some("speaker-a".into()), None],
                progress: p.clone(),
            },
            &request,
            |r| {
                assert_eq!(
                    r.voice,
                    if r.text == "One" {
                        "speaker-a"
                    } else {
                        "af_heart"
                    }
                );
                if r.text == "One" {
                    audio(&[1, 2, 3])
                } else {
                    assert_eq!(r.text, "Two");
                    audio(&[4])
                }
            },
        )
        .unwrap();
        let samples = WavReader::new(Cursor::new(result.wav))
            .unwrap()
            .into_samples::<i16>()
            .collect::<hound::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(samples, [0, 0, 1, 2, 3, 4, 0]);
        assert!(srt.contains("00:00:00,002 --> 00:00:00,005"));
        assert!(srt.contains("00:00:00,005 --> 00:00:00,006"));
        assert_eq!(p.complete.load(Ordering::Relaxed), 2);
    }
}
