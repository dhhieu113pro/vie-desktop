use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

use anyhow::{Context as _, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use zip::ZipArchive;

const MAX_INPUT_BYTES: u64 = 40 * 1024 * 1024;
const MAX_PDF_CONTENT: usize = 4 * 1024 * 1024;
const MAX_DOCX_XML: u64 = 10 * 1024 * 1024;
const MAX_PAGES: usize = 300;
const MAX_EXTRACTED_TEXT: usize = 2 * 1024 * 1024;
const TARGET_SECTION_CHARS: usize = 4500;

pub struct Imported {
    pub name: String,
    pub pages: Vec<String>,
    pub pdf: bool,
    pub unreadable_pages: usize,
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
    Ok(Imported {
        name,
        pages,
        pdf,
        unreadable_pages,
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

#[cfg(test)]
mod tests {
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
