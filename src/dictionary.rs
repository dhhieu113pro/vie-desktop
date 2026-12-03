use std::{borrow::Cow, fs, io::Write as _, path::Path};

use anyhow::{Context as _, Result, bail};
use regex::Regex;

const FILE: &str = "pronunciation.csv";
const MAX_ROWS: usize = 2000;
const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const HEADER: &str = "Từ gốc,Cách đọc,Phân biệt hoa thường\n";
pub const SAMPLE: &str =
    "Từ gốc,Cách đọc,Phân biệt hoa thường\nAI,ây ai,có\nFacebook,phây búc,không\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub(super) word: String,
    pub(super) reading: String,
    pub(super) match_case: bool,
}

pub fn parse(input: &str) -> Result<Vec<Entry>> {
    if input.len() > MAX_BYTES {
        bail!("Dictionary exceeds 2 MiB.");
    }
    let input = input.trim_start_matches('\u{feff}');
    let first = input
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let delimiter = [b'\t', b';', b',']
        .into_iter()
        .max_by_key(|byte| first.bytes().filter(|value| value == byte).count())
        .unwrap_or(b',');
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(input.as_bytes());
    let mut entries: Vec<Entry> = Vec::new();
    let mut row_indexes = std::collections::HashMap::new();
    for (index, line) in reader.records().enumerate() {
        let line = line.with_context(|| format!("Invalid CSV at row {}", index + 1))?;
        let word = line.get(0).unwrap_or_default();
        let reading = line.get(1).unwrap_or_default();
        if index == 0 && matches!(word.to_lowercase().as_str(), "word" | "từ gốc" | "tu goc") {
            continue;
        }
        if word.is_empty() && reading.is_empty() {
            continue;
        }
        if index > MAX_ROWS
            || line.len() > 3
            || word.is_empty()
            || reading.is_empty()
            || word.chars().count() > 64
            || reading.chars().count() > 200
            || word.contains('\0')
            || reading.contains('\0')
        {
            bail!(
                "Invalid rule at row {} (maximum {MAX_ROWS} rules, 64 characters per word, 200 per reading).",
                index + 1
            );
        }
        let raw_flag = line.get(2).unwrap_or_default().to_lowercase();
        let match_case = match raw_flag.as_str() {
            "" | "có" | "co" | "c" | "x" | "1" | "true" | "yes" | "y" | "bật" => true,
            "không" | "khong" | "k" | "0" | "false" | "no" | "n" | "tắt" => false,
            _ => bail!("Invalid match-case setting at row {}.", index + 1),
        };
        let row = Entry {
            word: word.split_whitespace().collect::<Vec<_>>().join(" "),
            reading: reading.split_whitespace().collect::<Vec<_>>().join(" "),
            match_case,
        };
        if let Some(previous) = row_indexes.get(&row.word).copied() {
            entries[previous] = row;
        } else {
            row_indexes.insert(row.word.clone(), entries.len());
            entries.push(row);
        }
        if entries.len() > MAX_ROWS {
            bail!("Dictionary has more than {MAX_ROWS} rules.");
        }
    }
    Ok(entries)
}

pub(super) fn to_csv(entries: &[Entry]) -> Result<String> {
    let mut writer = csv::Writer::from_writer(HEADER.as_bytes().to_vec());
    for entry in entries {
        writer.write_record([
            entry.word.as_str(),
            entry.reading.as_str(),
            if entry.match_case { "có" } else { "không" },
        ])?;
    }
    let bytes = writer.into_inner().map_err(|error| error.into_error())?;
    let csv = String::from_utf8(bytes)?;
    parse(&csv)?;
    Ok(csv)
}

pub struct Dictionary {
    pattern: Option<Regex>,
    entries: Vec<Entry>,
}

impl Dictionary {
    pub fn compile(mut entries: Vec<Entry>) -> Result<Self> {
        if entries.is_empty() {
            return Ok(Self {
                pattern: None,
                entries,
            });
        }
        entries.sort_by_cached_key(|entry| {
            (
                std::cmp::Reverse(entry.word.chars().count()),
                !entry.match_case,
            )
        });
        let word = Regex::new(r"\w").expect("constant Unicode character class");
        let mut parts = vec![String::from(r"<[^<>\r\n]{1,80}>|\[[^\[\]\r\n]{1,80}\]")];
        for entry in &entries {
            let edge = |symbol: char| {
                if word.is_match(symbol.encode_utf8(&mut [0; 4])) {
                    r"\b"
                } else {
                    ""
                }
            };
            let before = edge(
                entry
                    .word
                    .chars()
                    .next()
                    .expect("validated rules have words"),
            );
            let after = edge(
                entry
                    .word
                    .chars()
                    .next_back()
                    .expect("validated rules have words"),
            );
            let literal = regex::escape(&entry.word);
            let literal = if entry.match_case {
                literal
            } else {
                format!("(?i:{literal})")
            };
            parts.push(format!("({before}{literal}{after})"));
        }
        let pattern = regex::RegexBuilder::new(&parts.join("|"))
            .size_limit(48 * 1024 * 1024)
            .build()
            .context("The combined pronunciation dictionary is too large")?;
        Ok(Self {
            pattern: Some(pattern),
            entries,
        })
    }

    pub fn apply<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let Some(pattern) = &self.pattern else {
            return Cow::Borrowed(text);
        };
        pattern.replace_all(text, |matched: &regex::Captures<'_>| {
            (1..matched.len())
                .find(|index| matched.get(*index).is_some())
                .map_or_else(
                    || matched[0].to_owned(),
                    |index| self.entries[index - 1].reading.clone(),
                )
        })
    }

    pub fn load(root: &Path) -> Result<Self> {
        Self::compile(parse(&read_saved(root)?)?)
    }
}

pub fn read_saved(root: &Path) -> Result<String> {
    match fs::read_to_string(root.join(FILE)) {
        Ok(raw) => Ok(raw),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HEADER.into()),
        Err(error) => Err(error).context("Cannot read local pronunciation dictionary"),
    }
}

pub fn save(root: &Path, raw: &str) -> Result<usize> {
    let entries = parse(raw)?;
    let total = entries.len();
    Dictionary::compile(entries)?;
    write_csv(root.join(FILE).as_path(), raw, false)?;
    Ok(total)
}

pub fn write_csv(path: &Path, raw: &str, bom: bool) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    let raw = raw.trim_start_matches('\u{feff}');
    if bom {
        file.write_all("\u{feff}".as_bytes())?;
    }
    file.write_all(raw.as_bytes())?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_compatibility_and_longest_unrepeated_unicode_rules() {
        let entries = parse("\u{feff}Từ gốc;Cách đọc;Phân biệt hoa thường\nAI;first;có\nAI;\"ây ai; chuẩn\";có\nAI Việt;special;không\nViệt;changed;false\nchanged;again;true").unwrap();
        let dictionary = Dictionary::compile(entries).unwrap();
        assert_eq!(
            dictionary.apply("AI việt; AI ai; AI2; <AI> [AI]; Việt"),
            "special; ây ai; chuẩn ai; AI2; <AI> [AI]; changed"
        );
        assert!(parse("word,reading,case\nA,B,maybe").is_err());
    }

    #[test]
    fn validation_keeps_previous_rules_and_export_adds_exactly_one_bom() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(save(temp.path(), SAMPLE).unwrap(), 2);
        assert!(save(temp.path(), "garbage").is_err());
        assert_eq!(read_saved(temp.path()).unwrap(), SAMPLE);
        let path = temp.path().join("export.csv");
        write_csv(&path, SAMPLE, true).unwrap();
        assert!(fs::read_to_string(path).unwrap().starts_with("\u{feff}Từ"));
        assert_eq!(Dictionary::load(temp.path()).unwrap().apply("AI"), "ây ai");
    }
}
