use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const MAX_INPUT_BYTES: u64 = 40 * 1024 * 1024;
const MAX_PDF_CONTENT: usize = 4 * 1024 * 1024;
const MAX_DOCX_XML: u64 = 10 * 1024 * 1024;
const MAX_PAGES: usize = 300;
const MAX_EXTRACTED_TEXT: usize = 2 * 1024 * 1024;
const TARGET_SECTION_CHARS: usize = 4500;

type Edits = BTreeMap<usize, String>;

pub struct Imported {
    pub name: String,
    pub pages: Vec<String>,
    pub pdf: bool,
    pub unreadable_pages: usize,
    edit_id: String,
    edits: Edits,
}

pub struct PendingEdit {
    path: PathBuf,
    edits: Edits,
}

impl Imported {
    #[cfg(all(test, target_os = "linux", feature = "ui-smoke"))]
    pub fn render_fixture() -> Self {
        Self {
            name: "Local fixture.txt".into(),
            pages: vec!["Page one".into(), "Page two".into()],
            pdf: false,
            unreadable_pages: 0,
            edit_id: "render-fixture".into(),
            edits: BTreeMap::new(),
        }
    }

    pub fn text(&self, index: usize) -> &str {
        self.edits
            .get(&index)
            .map_or(&self.pages[index], String::as_str)
    }

    pub fn edited(&self, index: usize) -> bool {
        self.edits.contains_key(&index)
    }

    fn edit_path(&self, root: &Path) -> PathBuf {
        root.join("reader-edits")
            .join(format!("{}.json", self.edit_id))
    }

    pub fn restore_edits(&mut self, root: &Path) -> Result<()> {
        let path = self.edit_path(root);
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(meta.is_file(), "Invalid saved reader edits."),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        let bytes = read_bounded(
            File::open(path)?,
            8 * MAX_EXTRACTED_TEXT as u64,
            "Reader edits",
        )?;
        let edits: Edits = serde_json::from_slice(&bytes).context("Open saved reader edits")?;
        self.validate_edits(&edits)?;
        self.edits = edits;
        Ok(())
    }

    pub fn prepare_edit(&self, root: &Path, index: usize, text: String) -> Result<PendingEdit> {
        let original = self.pages.get(index).context("Invalid document section.")?;
        let mut edits = self.edits.clone();
        if &text == original {
            edits.remove(&index);
        } else {
            edits.insert(index, text);
        }
        self.validate_edits(&edits)?;
        Ok(PendingEdit {
            path: self.edit_path(root),
            edits,
        })
    }

    fn validate_edits(&self, edits: &Edits) -> Result<()> {
        ensure!(
            edits.keys().all(|index| *index < self.pages.len())
                && edits.values().map(String::len).sum::<usize>() <= MAX_EXTRACTED_TEXT
                && edits.values().all(|text| text.chars().count() <= 30_000),
            "Saved text exceeds the reader’s document or section limit."
        );
        Ok(())
    }

    pub fn apply_edit(&mut self, saved: PendingEdit) {
        self.edits = saved.edits;
    }

    pub fn queued_sections(
        &self,
        start: usize,
        to_end: bool,
    ) -> impl Iterator<Item = (usize, &str)> {
        let end = if to_end {
            self.pages.len()
        } else {
            (start + 1).min(self.pages.len())
        };
        (start..end)
            .map(|index| (index, self.text(index).trim()))
            .filter(|(_, text)| !text.is_empty())
    }
}

impl PendingEdit {
    pub fn write(self) -> Result<Self> {
        let directory = self.path.parent().context("No reader edit directory")?;
        fs::create_dir_all(directory)?;
        let mut temp = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut temp, &self.edits)?;
        temp.persist(&self.path)
            .context("Save edited document text")?;
        Ok(self)
    }
}

pub fn open(path: &Path) -> Result<Imported> {
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let (pages, pdf, unreadable_pages) = match extension.as_str() {
        "txt" => (sections(&crate::text_import::read(path)?), false, 0),
        "pdf" => {
            let input = read_bounded(File::open(path)?, MAX_INPUT_BYTES, "PDF file")?;
            let (pages, failed) = pdf_pages(&input)?;
            (pages, true, failed)
        }
        "docx" => {
            let input = read_bounded(File::open(path)?, MAX_INPUT_BYTES, "DOCX file")?;
            (sections(&docx_text(input)?), false, 0)
        }
        "doc" => bail!("Save the old Word file as .docx before importing it."),
        _ => bail!("Choose a PDF, DOCX, or UTF-8 TXT file. Use the Subtitles tab for SRT."),
    };
    ensure!(
        pages.iter().any(|text| !text.trim().is_empty()),
        "No readable text was found. Scanned PDFs need OCR before import."
    );
    // Scope a reading copy to both the source path and the extracted revision.
    // Neither the path nor any text from unedited pages is written to the sidecar.
    let mut digest = Sha256::new();
    let canonical = fs::canonicalize(path)?;
    let name_bytes = canonical.as_os_str().as_encoded_bytes();
    digest.update((name_bytes.len() as u64).to_le_bytes());
    digest.update(name_bytes);
    for page in &pages {
        digest.update((page.len() as u64).to_le_bytes());
        digest.update(page.as_bytes());
    }
    Ok(Imported {
        name,
        pages,
        pdf,
        unreadable_pages,
        edit_id: format!("{:x}", digest.finalize()),
        edits: Edits::default(),
    })
}

fn read_bounded(input: impl Read, limit: u64, label: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "{label} exceeds Vie’s size limit."
    );
    Ok(bytes)
}

fn pdf_pages(bytes: &[u8]) -> Result<(Vec<String>, usize)> {
    let doc = lopdf::Document::load_mem(bytes).context("Open PDF")?;
    ensure!(!doc.is_encrypted(), "Unlock the PDF before importing it.");
    let ordered = doc.get_pages();
    ensure!(
        !ordered.is_empty() && ordered.len() <= MAX_PAGES,
        "Choose a PDF with 1–{MAX_PAGES} pages."
    );
    let mut total = 0;
    let mut unreadable = 0;
    let mut texts = Vec::with_capacity(ordered.len());
    for number in ordered.keys().copied() {
        let text = match doc.extract_text_with_limit(&[number], MAX_PDF_CONTENT) {
            Ok(text) => clean(&text),
            Err(_) => {
                unreadable += 1;
                String::new()
            }
        };
        total += text.len();
        ensure!(
            total <= MAX_EXTRACTED_TEXT,
            "The PDF has too much extracted text; import a smaller range."
        );
        texts.push(text);
    }
    Ok((texts, unreadable))
}

fn docx_text(bytes: Vec<u8>) -> Result<String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).context("Open DOCX package")?;
    let xml = zip
        .by_name("word/document.xml")
        .context("DOCX has no document body")?;
    ensure!(xml.size() <= MAX_DOCX_XML, "DOCX main body is too large.");
    let xml = read_bounded(xml, MAX_DOCX_XML, "DOCX XML")?;
    let mut reader = Reader::from_reader(xml.as_slice());
    let mut text = String::new();
    let mut in_text = false;
    loop {
        match reader.read_event()? {
            Event::Start(tag) if tag.local_name().as_ref() == b"t" => in_text = true,
            Event::End(tag) if tag.local_name().as_ref() == b"t" => in_text = false,
            Event::Text(value) if in_text => text.push_str(&value.unescape()?),
            Event::End(tag) if tag.local_name().as_ref() == b"p" => text.push_str("\n\n"),
            Event::Empty(tag) | Event::Start(tag)
                if matches!(tag.local_name().as_ref(), b"br" | b"cr") =>
            {
                text.push('\n')
            }
            Event::Empty(tag) | Event::Start(tag) if tag.local_name().as_ref() == b"tab" => {
                text.push(' ')
            }
            Event::DocType(_) => bail!("DOCX with a custom document type is not supported."),
            Event::Eof => break,
            _ => {}
        }
        ensure!(
            text.len() <= MAX_EXTRACTED_TEXT,
            "The DOCX has too much extracted text."
        );
    }
    Ok(clean(&text))
}

pub fn clean(source: &str) -> String {
    let mut output = String::new();
    let mut blank = false;
    for line in source.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let plain = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let plain: String = plain.chars().filter(|c| !c.is_control()).collect();
        if plain.is_empty() {
            blank = !output.is_empty();
        } else {
            if !output.is_empty() {
                output.push('\n');
                if blank {
                    output.push('\n');
                }
            }
            output.push_str(&plain);
            blank = false;
        }
    }
    output
}

fn sections(source: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut page = String::new();
    let mut count = 0;
    for paragraph in clean(source).split("\n\n").filter(|text| !text.is_empty()) {
        let len = paragraph.chars().count();
        if !page.is_empty() && count + len > TARGET_SECTION_CHARS {
            pieces.push(std::mem::take(&mut page));
            count = 0;
        }
        if len > TARGET_SECTION_CHARS {
            // Prefer word boundaries. A single long token is also split to
            // keep each synthesis request bounded.
            for word in paragraph.split_whitespace() {
                if count > 0 && count + word.chars().count() + 1 > TARGET_SECTION_CHARS {
                    let section = std::mem::take(&mut page).trim().to_owned();
                    if !section.is_empty() {
                        pieces.push(section);
                    }
                    count = 0;
                }
                for ch in word.chars().chain(std::iter::once(' ')) {
                    if count >= TARGET_SECTION_CHARS {
                        pieces.push(std::mem::take(&mut page).trim().into());
                        count = 0;
                    }
                    page.push(ch);
                    count += 1;
                }
            }
        } else {
            if !page.is_empty() {
                page.push_str("\n\n");
                count += 2;
            }
            page.push_str(paragraph);
            count += len;
        }
    }
    if !page.trim().is_empty() {
        pieces.push(page.trim().into());
    }
    pieces
}

/// Byte ranges of the sentences in a page, in reading order.
// shortcut: no abbreviation list, so "Dr. Smith" reads as two sentences.
pub fn sentences(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut ended = false;
    let mut chars = text.char_indices().peekable();
    let mut push = |from: usize, to: usize| {
        let part = &text[from..to];
        let lead = part.len() - part.trim_start().len();
        if !part.trim().is_empty() {
            result.push(from + lead..from + part.trim_end().len());
        }
    };
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|&(_, c)| c);
        ended |= matches!(c, '.' | '!' | '?' | '…');
        let closes = |c| matches!(c, '"' | '\'' | '”' | '’' | '»' | ')' | ']');
        if ended && !next.is_some_and(|n| closes(n) || matches!(n, '.' | '!' | '?' | '…')) {
            let lower_follows = text[at + c.len_utf8()..]
                .trim_start()
                .starts_with(char::is_lowercase);
            if next.is_none_or(char::is_whitespace) && !lower_follows {
                push(start, at + c.len_utf8());
                start = at + c.len_utf8();
            }
            ended = false;
        }
        if c == '\n' {
            push(start, at);
            start = at + 1;
            ended = false;
        }
    }
    push(start, text.len());
    result
}

/// The word of a sentence being spoken, `elapsed` samples into it. `length`
/// is the sentence's audio, or `None` while it is still being generated.
// shortcut: the model gives no word times, so words share the audio evenly
// (Vietnamese words are mostly one syllable); align the audio if it drifts.
pub fn spoken_word(
    sentence: &str,
    elapsed: u64,
    length: Option<u64>,
) -> Option<std::ops::Range<usize>> {
    /// Samples per word at 48 kHz, for a sentence of unknown length.
    const PACE: u64 = 11_500;
    // A word before punctuation gets a second share, for the pause.
    let share = |word: &str| 1 + u64::from(word.ends_with([',', ';', ':', ']']));
    let total: u64 = sentence.split_whitespace().map(share).sum();
    let length = length.unwrap_or(total * PACE).max(1);
    let mut heard = 0;
    let mut last = None;
    for word in sentence.split_whitespace() {
        let from = word.as_ptr() as usize - sentence.as_ptr() as usize;
        last = Some(from..from + word.len());
        heard += share(word);
        if elapsed < length * heard / total {
            break;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    #[test]
    fn walks_the_words_and_waits_on_the_last_one() {
        let text = "Vâng, tôi đây.";
        let word = |at, length| &text[super::spoken_word(text, at, length).unwrap()];
        assert_eq!(word(0, Some(400)), "Vâng,");
        assert_eq!(word(199, Some(400)), "Vâng,");
        assert_eq!(word(200, Some(400)), "tôi");
        assert_eq!(word(999, Some(400)), "đây.");
        assert_eq!(word(23_000, None), "tôi");
        assert!(super::spoken_word("  ", 0, None).is_none());
    }

    #[test]
    fn splits_sentences_and_lines_but_not_numbers_or_lowercase_follows() {
        let text = "Giá 3.5 đô. \"Thật sao?\" Vâng, v.v. và hơn thế…\n\n  Dòng mới";
        let parts: Vec<_> = super::sentences(text)
            .into_iter()
            .map(|r| &text[r])
            .collect();
        assert_eq!(
            parts,
            [
                "Giá 3.5 đô.",
                "\"Thật sao?\"",
                "Vâng, v.v. và hơn thế…",
                "Dòng mới"
            ]
        );
    }

    use super::*;
    use lopdf::{
        Document, Object, Stream,
        content::{Content, Operation},
        dictionary,
    };
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;

    fn pdf() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica", "Encoding"=>"WinAnsiEncoding"});
        let mut ids = Vec::new();
        for phrase in ["Page one", "Page two"] {
            let operations = vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Tj", vec![Object::string_literal(phrase)]),
                Operation::new("ET", vec![]),
            ];
            let stream = doc.add_object(Stream::new(
                dictionary! {},
                Content { operations }.encode().unwrap(),
            ));
            ids.push(
                doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages_id,
                "Contents"=>stream, "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}}),
            );
        }
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {"Type"=>"Pages",
            "Kids"=>ids.into_iter().map(Object::Reference).collect::<Vec<_>>(), "Count"=>2,
            "MediaBox"=>vec![0.into(),0.into(),300.into(),300.into()]}),
        );
        let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages_id});
        doc.trailer.set("Root", root);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        buf
    }

    #[test]
    fn reads_pages_in_order_and_bounds_input() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("reading.PDF");
        std::fs::write(&path, pdf()).unwrap();
        let document = open(&path).unwrap();
        assert!(document.pdf);
        assert_eq!(document.pages, ["Page one", "Page two"]);
        assert_eq!(document.unreadable_pages, 0);
        assert!(read_bounded(&b"big"[..], 2, "test").is_err());
    }

    #[test]
    fn docx_preserves_paragraphs_and_reads_entities() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("word/document.xml", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(br#"<w:document xmlns:w="urn:w"><w:body><w:p><w:r><w:t>A &amp; B</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t><w:br/><w:t>line</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
        let input = zip.finish().unwrap().into_inner();
        assert_eq!(docx_text(input).unwrap(), "A & B\n\nSecond\nline");
    }

    #[test]
    fn reader_edits_survive_reopen_without_touching_an_identical_other_source() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("reader.txt");
        let other = tmp.path().join("other.txt");
        let original = "Tiếng Việt có dấu.";
        fs::write(&source, original).unwrap();
        fs::write(&other, original).unwrap();
        let mut doc = open(&source).unwrap();
        let saved = doc
            .prepare_edit(tmp.path(), 0, "Đã sửa.".into())
            .unwrap()
            .write()
            .unwrap();
        doc.apply_edit(saved);
        assert!(doc.edited(0));
        assert_eq!(
            doc.queued_sections(0, true).collect::<Vec<_>>(),
            [(0, "Đã sửa.")]
        );
        let mut reloaded = open(&source).unwrap();
        reloaded.restore_edits(tmp.path()).unwrap();
        assert_eq!(reloaded.text(0), "Đã sửa.");
        let mut separate = open(&other).unwrap();
        separate.restore_edits(tmp.path()).unwrap();
        assert_eq!(separate.text(0), original);
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        fs::write(&source, "Original changed.").unwrap();
        let mut changed_source = open(&source).unwrap();
        changed_source.restore_edits(tmp.path()).unwrap();
        assert_eq!(changed_source.text(0), "Original changed.");
    }

    #[test]
    fn ordered_playback_starts_at_selected_page_and_skips_blank_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("reading.pdf");
        fs::write(&source, pdf()).unwrap();
        let mut doc = open(&source).unwrap();
        assert_eq!(
            doc.queued_sections(0, true).collect::<Vec<_>>(),
            [(0, "Page one"), (1, "Page two")]
        );
        assert_eq!(
            doc.queued_sections(1, false).collect::<Vec<_>>(),
            [(1, "Page two")]
        );
        let edit = doc.prepare_edit(tmp.path(), 0, String::new()).unwrap();
        doc.apply_edit(edit);
        assert_eq!(
            doc.queued_sections(0, true).collect::<Vec<_>>(),
            [(1, "Page two")]
        );
        assert_eq!(doc.queued_sections(0, false).count(), 0);
        assert!(doc.prepare_edit(tmp.path(), 1, "a".repeat(30_001)).is_err());
    }

    #[test]
    fn text_cleanup_preserves_paragraphs_and_bounds_long_runs() {
        assert_eq!(
            clean("  First   line\r\n\r\n\r\n next  "),
            "First line\n\nnext"
        );
        let pieces = sections(&"a".repeat(10_000));
        assert_eq!(pieces.concat().len(), 10_000);
        assert!(
            pieces
                .iter()
                .all(|p| p.chars().count() <= TARGET_SECTION_CHARS)
        );
    }
}
