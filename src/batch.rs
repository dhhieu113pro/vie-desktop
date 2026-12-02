use std::{
    fs::File,
    path::{Path, PathBuf},
};

use anyhow::Result;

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

pub fn export(path: &Path, files: &[(String, PathBuf)]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut zip = zip::ZipWriter::new(temp.as_file_mut());
    for (index, (label, file)) in files.iter().enumerate() {
        let label = if label
            .strip_prefix('P')
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        {
            label
        } else {
            "intro"
        };
        zip.start_file(
            format!("{:03}-{label}.wav", index + 1),
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )?;
        std::io::copy(&mut File::open(file)?, &mut zip)?;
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
        export(
            &output,
            &[("../unsafe".into(), audio.clone()), ("P7".into(), audio)],
        )
        .unwrap();
        let mut zip = zip::ZipArchive::new(File::open(output).unwrap()).unwrap();
        assert_eq!(
            zip.file_names().collect::<Vec<_>>(),
            ["001-intro.wav", "002-P7.wav"]
        );
        let mut data = vec![];
        zip.by_name("002-P7.wav")
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data, [1, 2, 3]);
    }
}
