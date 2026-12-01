use regex::Regex;
use std::{path::Path, sync::LazyLock, time::{Duration, Instant}};

pub(crate) const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;

static PAGE_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[\t ]*\[\[PAGE[\t ]+[0-9]+\]\][\t ]*(?:\r?\n|$)").unwrap()
});

#[derive(Clone, Copy, Debug)]
pub(crate) enum ExtractError {
    UnsupportedFile,
    UnreadablePdf,
    ScannedPdf,
    InvalidText,
    EmptyText,
}

impl ExtractError {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::UnsupportedFile => "Upload a PDF or a UTF-8 .txt file.",
            Self::UnreadablePdf => "This PDF could not be read. Try an unlocked PDF or a text export.",
            Self::ScannedPdf => "This PDF looks scanned or has too little selectable text. Upload a text-based PDF or a .txt file.",
            Self::InvalidText => "This text file is not valid UTF-8. Save it as UTF-8 and upload it again.",
            Self::EmptyText => "This file contains no judgment text.",
        }
    }
}

pub(crate) fn text_pages(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if PAGE_MARKER.is_match(text) {
        let mut parts = PAGE_MARKER.split(text);
        let prefix = parts.next().filter(|prefix| !prefix.trim().is_empty());
        return prefix.into_iter().chain(parts).map(str::to_owned).collect();
    }
    let mut pages: Vec<_> = text.split('\u{c}').map(str::to_owned).collect();
    if pages.len() > 1 && pages.last().is_some_and(|page| page.trim().is_empty()) {
        pages.pop();
    }
    pages
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) enum Format {
    Pdf,
    Text,
}

impl Format {
    pub(crate) fn from_name(name: &str) -> Result<Self, ExtractError> {
        let extension = Path::new(name).extension().and_then(|value| value.to_str());
        match extension.map(str::to_ascii_lowercase).as_deref() {
            Some("pdf") => Ok(Self::Pdf),
            Some("txt") => Ok(Self::Text),
            _ => Err(ExtractError::UnsupportedFile),
        }
    }

    pub(crate) fn extract(self, content: &[u8]) -> Result<(Vec<String>, Duration, Duration), ExtractError> {
        let started = Instant::now();
        match self {
        Self::Pdf => {
            let pages = pdf_extract::extract_text_from_mem_by_pages(content)
                .map_err(|_| ExtractError::UnreadablePdf)?;
            let non_whitespace = pages.iter().flat_map(|page| page.chars())
                .filter(|character| !character.is_whitespace()).take(500).count();
            if non_whitespace < 500 {
                return Err(ExtractError::ScannedPdf);
            }
            let parsed = started.elapsed();
            let cleaning = Instant::now();
            let pages = crate::clean::clean_pages(pages);
            Ok((pages, parsed, cleaning.elapsed()))
        }
        Self::Text => {
            let text = std::str::from_utf8(content).map_err(|_| ExtractError::InvalidText)?;
            let pages = text_pages(text);
            if pages.iter().all(|page| page.trim().is_empty()) {
                return Err(ExtractError::EmptyText);
            }
            Ok((pages, started.elapsed(), Duration::ZERO))
        }
        }
    }
}

#[cfg(test)]
pub(crate) fn extract_pages(name: &str, content: &[u8]) -> Result<Vec<String>, ExtractError> {
    Format::from_name(name)?.extract(content).map(|(pages, _, _)| pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_paginated_utf8_and_preserves_blank_middle_pages() {
        let fixture = include_bytes!("../fixtures/mini_judgment.txt");
        let pages = extract_pages("mini.TXT", fixture).unwrap();
        assert_eq!(pages.len(), 3);
        assert!(pages[0].starts_with("SUPREME COURT"));
        assert_eq!(text_pages("\u{feff}पहला\u{c}\u{c}third\u{c}"), ["पहला", "", "third"]);
    }

    #[test]
    fn rejects_empty_and_invalid_uploads() {
        assert!(matches!(extract_pages("empty.pdf", b"not a PDF"), Err(ExtractError::UnreadablePdf)));
        assert!(matches!(extract_pages("empty.txt", b"[[PAGE 1]]\n \n"), Err(ExtractError::EmptyText)));
        assert!(matches!(extract_pages("file.txt", &[0xff]), Err(ExtractError::InvalidText)));
    }
}
