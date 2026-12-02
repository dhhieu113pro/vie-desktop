use std::{fs::File, io::Read as _, path::Path};

use anyhow::{Context as _, Result, bail};

pub(super) const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;

pub fn read(path: &Path) -> Result<String> {
    read_ext(path, "txt")
}

pub fn read_ext(path: &Path, extension: &str) -> Result<String> {
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
    {
        bail!("Select a .{extension} file.");
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        bail!("Text files must be 2 MiB or smaller.");
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes).context("Select a UTF-8 encoded text file.")?;
    if text.contains('\0') {
        bail!("This file is not plain text.");
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_utf8_with_bom_and_normalizes_newlines() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("test.TXT");
        std::fs::write(&path, "\u{feff}Xin chào\r\nVie\r").unwrap();
        assert_eq!(read(&path).unwrap(), "Xin chào\nVie\n");
    }

    #[test]
    fn rejects_wrong_type_invalid_utf8_and_oversize() {
        let temp = tempfile::tempdir().unwrap();
        assert!(read(&temp.path().join("document.pdf")).is_err());
        let path = temp.path().join("test.txt");
        std::fs::write(&path, [0xff, 0xff]).unwrap();
        assert!(read(&path).is_err());
        File::create(&path)
            .unwrap()
            .set_len(MAX_TEXT_BYTES + 1)
            .unwrap();
        assert!(read(&path).is_err());
    }
}
