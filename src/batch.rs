use std::{
    fs::File,
    path::{Path, PathBuf},
};

use crate::subtitles::{Cue, MAX_CUES};
use anyhow::{Result, ensure};
use std::io::Write as _;

#[derive(PartialEq, Eq)]
pub struct Snapshot {
    pub text: String,
    pub engine: crate::backend::Engine,
    pub voice: &'static str,
    pub language: &'static str,
    pub speed: i32,
    pub captions: bool,
}

pub struct ResultItem {
    pub index: usize,
    pub label: String,
    pub take: crate::studio::Take,
}

pub struct ExportItem {
    pub index: usize,
    pub label: String,
    pub wav: PathBuf,
    pub srt: Option<PathBuf>,
}

#[derive(Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub text: String,
}

#[derive(Default, Debug, PartialEq)]
pub struct Script {
    pub items: Vec<Item>,
    pub empty_markers: usize,
}

fn marker(line: &str) -> Option<(u16, &str)> {
    let line = line.trim_start_matches([' ', '\t']);
    let (marker, text) = line.strip_prefix('[')?.split_once(']')?;
    let marker = marker.trim();
    if !marker.starts_with(['p', 'P']) {
        return None;
    }
    let digits = marker[1..].trim_start();
    if !(1..=4).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let text = text.trim_start_matches([' ', '\t']);
    Some((
        digits.parse().ok()?,
        text.strip_prefix(':')
            .unwrap_or(text)
            .trim_start_matches([' ', '\t']),
    ))
}

fn flush(result: &mut Script, current: Option<u16>, text: &mut String) {
    if !text.trim().is_empty() {
        result.items.push(Item {
            label: current.map_or_else(|| "Mở đầu".into(), |value| format!("P{value}")),
            text: text.trim().into(),
        });
    } else if current.is_some() {
        result.empty_markers += 1;
    }
    text.clear();
}

pub fn parse(input: &str) -> Script {
    let mut result = Script::default();
    let mut current = None;
    let mut buffer = String::new();
    for line in input.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let text = if let Some((index, rest)) = marker(line) {
            flush(&mut result, current, &mut buffer);
            current = Some(index);
            rest
        } else {
            line
        };
        buffer.push_str(text);
        buffer.push('\n');
    }
    flush(&mut result, current, &mut buffer);
    if current.is_none()
        && let Some(item) = result.items.first_mut()
    {
        item.label = "P1".into();
    }
    result
}

/// Split at sentence endings and line breaks, without splitting decimals or
/// common titles. Caption times come from real synthesis, not text length.
pub fn caption_cues(text: &str) -> Result<Vec<Cue>> {
    ensure!(
        text.len() <= 1024 * 1024,
        "Split the script into smaller items before generating captions."
    );
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut captions = Vec::new();
    let mut start = 0;
    let mut iter = normalized.char_indices().peekable();
    let mut push = |span: &str| -> Result<()> {
        let span = span.trim();
        if !span.is_empty() {
            ensure!(
                captions.len() < MAX_CUES,
                "Split an item into {MAX_CUES} sentences or fewer."
            );
            captions.push(Cue {
                start_ms: 0,
                end_ms: 1,
                text: span.into(),
            });
        }
        Ok(())
    };
    while let Some((i, ch)) = iter.next() {
        let end = i + ch.len_utf8();
        if ch == '\n' {
            push(&normalized[start..i])?;
            start = end;
        } else if matches!(ch, '.' | '!' | '?' | '…' | '。' | '！' | '？') {
            let mut end = end;
            // Include trailing punctuation/closing quotation marks in the cue.
            while let Some(&(j, next)) = iter.peek() {
                if !matches!(
                    next,
                    '.' | '!'
                        | '?'
                        | '…'
                        | '”'
                        | '’'
                        | '"'
                        | '\''
                        | ')'
                        | ']'
                        | '»'
                        | '。'
                        | '！'
                        | '？'
                ) {
                    break;
                }
                end = j + next.len_utf8();
                iter.next();
            }
            let next_whitespace = iter.peek().is_none_or(|(_, c)| c.is_whitespace());
            let word = normalized[start..i]
                .split_whitespace()
                .next_back()
                .unwrap_or("");
            let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '.');
            let abbreviation = ch == '.'
                && end == i + 1
                && (word.chars().count() == 1 && word.chars().all(char::is_alphabetic)
                    || matches!(
                        word.to_lowercase().as_str(),
                        "mr" | "mrs"
                            | "ms"
                            | "dr"
                            | "prof"
                            | "ts"
                            | "pgs"
                            | "ths"
                            | "tp"
                            | "u.s"
                            | "e.g"
                            | "i.e"
                    ));
            if (!abbreviation && next_whitespace) || matches!(ch, '。' | '！' | '？') {
                push(&normalized[start..end])?;
                start = end;
            }
        }
    }
    push(&normalized[start..])?;
    ensure!(
        !captions.is_empty(),
        "Enter some text to generate captions."
    );
    Ok(captions)
}

pub fn export(path: &Path, files: &[ExportItem]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut zip = zip::ZipWriter::new(temp.as_file_mut());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for item in files {
        let label =
            if item.label.strip_prefix('P').is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            }) {
                &item.label
            } else {
                "intro"
            };
        let name = format!("{:03}-{label}", item.index + 1);
        zip.start_file(format!("{name}.wav"), options)?;
        std::io::copy(&mut File::open(&item.wav)?, &mut zip)?;
        if let Some(path) = &item.srt {
            let text = crate::text_import::read_ext(path, "srt")?;
            zip.start_file(format!("{name}.srt"), options)?;
            zip.write_all(b"\xef\xbb\xbf")?;
            zip.write_all(text.as_bytes())?;
        }
    }
    zip.finish()?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn keeps_preamble_multiline_content_emotion_tags_and_duplicate_marks_in_order() {
        let batch = parse("Intro\r\n[p 01]: First\r\n[cuoi]\r\n [P1] Next\r\n[P2]\r\n[P3] End");
        assert_eq!(batch.empty_markers, 1);
        assert_eq!(
            batch
                .items
                .iter()
                .map(|x| x.label.as_str())
                .collect::<Vec<_>>(),
            ["Mở đầu", "P1", "P1", "P3"]
        );
        assert_eq!(batch.items[1].text, "First\n[cuoi]");
        assert_eq!(parse("Unmarked text").items[0].label, "P1");
        assert!(parse("\n").items.is_empty());
    }

    #[test]
    fn archive_has_safe_ordered_names_and_exact_audio() {
        let tmp = tempfile::tempdir().unwrap();
        let audio = tmp.path().join("take.wav");
        let output = tmp.path().join("batch.zip");
        std::fs::write(&audio, [1, 2, 3]).unwrap();
        let srt = tmp.path().join("take.srt");
        std::fs::write(&srt, "\u{feff}1\n00:00:00,000 --> 00:00:01,000\nChào.\n").unwrap();
        export(
            &output,
            &[
                ExportItem {
                    index: 0,
                    label: "../unsafe".into(),
                    wav: audio.clone(),
                    srt: None,
                },
                ExportItem {
                    index: 3,
                    label: "P7".into(),
                    wav: audio,
                    srt: Some(srt),
                },
            ],
        )
        .unwrap();
        let mut zip = zip::ZipArchive::new(File::open(output).unwrap()).unwrap();
        assert_eq!(
            zip.file_names().collect::<Vec<_>>(),
            ["001-intro.wav", "004-P7.wav", "004-P7.srt"]
        );
        let mut data = vec![];
        zip.by_name("004-P7.wav")
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data, [1, 2, 3]);
        let mut text = String::new();
        zip.by_name("004-P7.srt")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.starts_with("\u{feff}1\n"));
        assert!(text.contains("Chào."));
    }

    #[test]
    fn captions_keep_decimals_abbreviations_and_quotes() {
        let cues =
            caption_cues("TS. Minh nói: “Giá 1.5 đô!” Xin chào.\n[Praise] Rất tốt?").unwrap();
        assert_eq!(
            cues.iter().map(|cue| cue.text.as_str()).collect::<Vec<_>>(),
            [
                "TS. Minh nói: “Giá 1.5 đô!”",
                "Xin chào.",
                "[Praise] Rất tốt?"
            ]
        );
        assert!(caption_cues(&"Hi. ".repeat(MAX_CUES + 1)).is_err());
        assert!(caption_cues("   ").is_err());
    }
}
