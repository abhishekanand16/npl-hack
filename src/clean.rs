//! Cleans page text extracted from court PDFs before citation extraction,
//! verification and retrieval see it.
//!
//! Supreme Court Reports (SCR) PDFs carry A–H margin letters, page numbers and
//! running headers; neutral-citation (INSC) PDFs repeat a case-number header,
//! are double spaced and end the first page with a digital-signature block.
//! None of that is judgment text, and it splits citations and case names.

use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

/// Running headers and footers sit within this many non-empty lines of a page
/// edge, once margin letters are gone.
const HEADER_ZONE: usize = 3;
const FOOTER_ZONE: usize = 3;

static MARGIN_LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-H]$").unwrap());
static PAGE_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:page\s+)?[0-9]{1,4}(?:\s+of\s+[0-9]{1,4})?$").unwrap());
static SIGNATURE_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:digitally\s+signed\s+by\b.*|signature\s+not\s+verified)$").unwrap()
});
static SIGNATURE_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:reason:?|date:\s*[0-9]{4}[.\-/][0-9]{2}[.\-/][0-9]{2}.*|[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\s*(?:IST|[+-][0-9]{2}:?[0-9]{2}))?)$").unwrap()
});
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t\u{a0}\u{2000}-\u{200a}\u{202f}\u{3000}]+").unwrap());
static WORD_DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\p{L})[\u{2010}\u{2011}\u{2013}](\p{L})").unwrap());
static NUMBERED_PARAGRAPH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[0-9]{1,3}(?:\.[0-9]{1,2})?\.|\((?:[0-9]{1,3}|[a-z]{1,2}|[ivxl]{1,5})\))\s").unwrap());
static PAGE_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bpage\s+[0-9]+(?:\s+of\s+[0-9]+)?$").unwrap());
/// The Digital SCR running header: the volume citation with the page number before or after it.
static SCR_VOLUME_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[0-9]{1,4}\s+)?(?P<volume>\[[0-9]{4}\]\s+[0-9]{1,2}\s+S\.\s?C\.\s?R\.)(?:\s+[0-9]{1,4})?$").unwrap()
});

fn normalize_characters(text: &str) -> String {
    let text = text
        .replace('\u{ad}', "")
        .replace('\u{fb00}', "ff")
        .replace('\u{fb01}', "fi")
        .replace('\u{fb02}', "fl")
        .replace('\u{fb03}', "ffi")
        .replace('\u{fb04}', "ffl")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    // "predecessors–in–interest" uses an en dash as a hyphen inside a word.
    WORD_DASH.replace_all(&WORD_DASH.replace_all(&text, "$1-$2"), "$1-$2").into_owned()
}

/// A page-independent key for a header line: case-folded, with only page
/// numbers removed. Other digits stay, so different footnote citations such as
/// "12 (2011) 15 SCC 762" never look like one repeated footer.
fn header_key(line: &str) -> Option<String> {
    let lower = line.to_lowercase();
    if let Some(label) = PAGE_LABEL.find(&lower) {
        return Some(lower[..label.start()].trim().to_owned());
    }
    let key = lower.trim_start_matches(|character: char| character.is_ascii_digit()).trim_start();
    let uppercase = |text: &str| !text.chars().any(char::is_lowercase);
    let caption = (uppercase(line)
        && (key.contains(" v. ") || key.contains(" versus ") || key.starts_with("thr. lrs")))
        || line.split_once(" v. ").or_else(|| line.split_once(" versus "))
            .is_some_and(|(left, right)| uppercase(left) && uppercase(right));
    if SCR_VOLUME_HEADER.is_match(line.trim()) {
        // "1076 [2025] 3 S.C.R." and "[2024] 11 S.C.R. 2283": one key whatever the page number.
        return Some(SCR_VOLUME_HEADER.replace(line.trim(), "$volume").to_lowercase());
    }
    (key.starts_with("supreme court reports") || key.starts_with("digital supreme court reports") || caption).then(|| key.to_owned())
}

fn edge_lines(lines: &[String]) -> impl Iterator<Item = usize> + '_ {
    let filled: Vec<_> = lines.iter().enumerate().filter(|(_, line)| !line.is_empty()).map(|(index, _)| index).collect();
    let head = filled.iter().take(HEADER_ZONE).copied().collect::<Vec<_>>();
    let tail = filled.iter().rev().take(FOOTER_ZONE).copied().collect::<Vec<_>>();
    head.into_iter().chain(tail)
}

/// Lines that repeat near the edges of many pages are running headers or footers.
fn running_headers(pages: &[Vec<String>]) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for lines in pages {
        let mut seen: Vec<String> = edge_lines(lines).filter_map(|index| header_key(&lines[index])).collect();
        seen.sort_unstable();
        seen.dedup();
        for key in seen {
            *counts.entry(key).or_default() += 1;
        }
    }
    let threshold = (pages.len() * 3).div_ceil(10).max(3);
    counts.retain(|key, count| *count >= threshold && key.chars().any(char::is_alphabetic));
    counts
}

/// How to join a wrapped line to the previous one inside a paragraph.
fn line_joiner(previous: &str, next: &str) -> &'static str {
    if NUMBERED_PARAGRAPH.is_match(next) {
        "\n"
    } else if previous.ends_with('-') && previous[..previous.len() - 1].ends_with(char::is_alphabetic) {
        // Line-end hyphens in judgments are mostly real compounds ("self-employment").
        ""
    } else {
        " "
    }
}

/// Rejoins wrapped lines into paragraphs so case names and citations split by a
/// line break read as one string. INSC PDFs put a blank line after every text
/// line, so single blank lines there do not end a paragraph.
fn tidy_blank_lines(lines: Vec<String>) -> String {
    let filled = lines.iter().filter(|line| !line.is_empty()).count();
    let single_gaps = lines
        .windows(3)
        .filter(|window| !window[0].is_empty() && window[1].is_empty() && !window[2].is_empty())
        .count();
    let double_spaced = filled >= 6 && single_gaps * 2 >= filled;

    let mut output = String::new();
    let mut previous = String::new();
    let mut blanks = 0;
    for line in lines {
        if line.is_empty() {
            blanks += 1;
            continue;
        }
        if !output.is_empty() {
            let paragraph_break = if double_spaced { blanks >= 2 } else { blanks >= 1 };
            output.push_str(if paragraph_break { "\n\n" } else { line_joiner(&previous, &line) });
        }
        blanks = 0;
        output.push_str(&line);
        previous = line;
    }
    output
}

/// Cleans every page of a PDF. Page count and order are preserved.
pub(crate) fn clean_pages(pages: Vec<String>) -> Vec<String> {
    let mut pages: Vec<Vec<String>> = pages
        .into_iter()
        .map(|page| {
            let mut lines: Vec<String> = normalize_characters(&page)
                .lines()
                .map(|line| SPACES.replace_all(line, " ").trim().to_owned())
                .collect();
            let margin_letters = lines.iter().filter(|line| MARGIN_LETTER.is_match(line)).count();
            let mut in_signature = false;
            for line in &mut lines {
                if line.is_empty() {
                    continue;
                }
                in_signature = SIGNATURE_MARKER.is_match(line)
                    || (in_signature && SIGNATURE_FIELD.is_match(line));
                if in_signature || (margin_letters >= 3 && MARGIN_LETTER.is_match(line)) {
                    line.clear();
                }
            }
            lines
        })
        .collect();
    let headers = if pages.len() >= 4 { running_headers(&pages) } else { HashMap::new() };

    for (index, lines) in pages.iter_mut().enumerate() {
        let edges: Vec<usize> = edge_lines(lines).collect();
        for line_index in edges {
            let line = &mut lines[line_index];
            // The first page carries the real title, so its lines are never treated as headers.
            if PAGE_NUMBER.is_match(line)
                || (index > 0 && header_key(line).is_some_and(|key| headers.contains_key(&key)))
            {
                line.clear();
            }
        }
    }
    pages.into_iter().map(tidy_blank_lines).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(lines: &[&str]) -> String {
        lines.join("\n")
    }

    fn body(page: usize, lines: usize) -> Vec<String> {
        // Spell the page number in letters so body lines differ between pages.
        let tag: String = page.to_string().bytes().map(|digit| char::from(b'a' + digit - b'0')).collect();
        (0..lines)
            .map(|line| {
                let word = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"][line % 8];
                format!("Paragraph {tag} text {word} on page {page}  with  extra   spaces.")
            })
            .collect()
    }

    fn tidy(line: &str) -> String {
        SPACES.replace_all(line, " ").into_owned()
    }

    #[test]
    fn removes_scr_margin_letters_page_numbers_and_running_headers() {
        let mut pages = vec![page(&[
            "A", "B", "C", "1049", "STATE OF ORISSA & ANR.", "v.", "LAXMI NARAYAN DAS", "Held: the appeal is allowed.",
            "[2023] 10 S.C.R. 1049 : 2023 INSC 619",
        ])];
        for number in 1050..1056 {
            let mut lines = vec!["A".to_owned(), "B".to_owned(), "C".to_owned(), "D".to_owned()];
            if number % 2 == 0 {
                lines.push(format!("{number} SUPREME  COURT  REPORTS [2023] 10 S.C.R."));
                lines.extend(body(number, 12));
            } else {
                lines.push(number.to_string());
                lines.extend(body(number, 12));
                lines.push("STATE OF ORISSA & ANR. v. LAXMI NARAYAN DAS (DEAD)".to_owned());
                lines.push("THR. LRS & ORS.".to_owned());
            }
            pages.push(lines.join("\n"));
        }
        let cleaned = clean_pages(pages);
        assert_eq!(cleaned.len(), 7);
        assert_eq!(
            cleaned[0],
            "STATE OF ORISSA & ANR. v. LAXMI NARAYAN DAS Held: the appeal is allowed. [2023] 10 S.C.R. 1049 : 2023 INSC 619"
        );
        for (page, number) in cleaned[1..].iter().zip(1050..) {
            let expected: Vec<_> = body(number, 12).iter().map(|line| tidy(line)).collect();
            assert_eq!(page, &expected.join(" "));
        }
    }

    #[test]
    fn removes_insc_headers_signature_and_double_spacing() {
        let mut pages = vec![page(&[
            "2025 INSC 1086", "", "C. A. No. 4296 of 2025 Page 1 of 18", "", "AMIT NEHRA & ANR.", "", "VERSUS", "",
            "PAWAN KUMAR GARG & ORS.", "", "1. This Civil Appeal under Section 62 of the", "", "Bankruptcy Code, 2016 is filed.",
            "Digitally signed by", "Date: 2025.09.09", "16:55:18 IST", "Reason:", "Signature Not Verified",
        ])];
        for number in 2..6 {
            let mut lines = vec![" ".to_owned(), format!("C. A. No. 4296 of 2025     Page {number} of 18 "), " ".to_owned(), String::new()];
            for (index, line) in body(number, 8).into_iter().enumerate() {
                lines.push(line);
                lines.push(String::new());
                if index == 3 {
                    lines.push(String::new());
                }
            }
            pages.push(lines.join("\n"));
        }
        let cleaned = clean_pages(pages);
        assert!(!cleaned[0].contains("Signature") && !cleaned[0].contains("16:55"));
        assert!(cleaned[0].contains("1. This Civil Appeal under Section 62 of the Bankruptcy Code, 2016 is filed."));
        let expected: Vec<_> = body(2, 8).iter().map(|line| tidy(line)).collect();
        assert_eq!(cleaned[1], format!("{}\n\n{}", expected[..4].join(" "), expected[4..].join(" ")));
    }

    #[test]
    fn keeps_footnote_citations_at_page_bottoms() {
        let pages: Vec<String> = (2..8)
            .map(|number| {
                let mut lines = body(number, 10);
                lines.push(format!("{number} ({}) {} SCC {}", 2000 + number, number + 3, number * 97));
                lines.join("\n")
            })
            .collect();
        let cleaned = clean_pages(pages);
        assert!(cleaned.iter().all(|page| page.contains(" SCC ")), "{cleaned:#?}");
    }

    #[test]
    fn rejoins_wrapped_lines_but_keeps_numbered_paragraphs_and_compounds() {
        let cleaned = clean_pages(vec![page(&[
            "relied on P. S. Sadasivaswamy v. State of Tamil", "Nadu, (1975) 1 SCC 152, for self-", "employment.",
            "10. Learned counsel contends that", "(ii) the appeal is barred.",
        ])]);
        assert_eq!(
            cleaned[0],
            "relied on P. S. Sadasivaswamy v. State of Tamil Nadu, (1975) 1 SCC 152, for self-employment.\n10. Learned counsel contends that\n(ii) the appeal is barred."
        );
    }

    #[test]
    fn normalizes_word_dashes_and_ligatures_but_keeps_spaced_dashes() {
        let cleaned = clean_pages(vec!["predecessors\u{2013}in\u{2013}interest \u{fb01}led; Laxmi Works \u{2013} (1995) 3 SCC 583".to_owned()]);
        assert_eq!(cleaned[0], "predecessors-in-interest filed; Laxmi Works \u{2013} (1995) 3 SCC 583");
    }

    #[test]
    fn removes_digital_scr_volume_headers_with_page_numbers() {
        let pages: Vec<String> = (1070..1078)
            .map(|number| {
                let header = if number % 2 == 0 { format!("{number} [2025] 3 S.C.R.") } else { format!("[2025] 3 S.C.R. {number}") };
                let mut lines = vec![header];
                lines.extend(body(number, 8));
                lines.join("\n")
            })
            .collect();
        let cleaned = clean_pages(pages);
        assert!(cleaned[1..].iter().all(|page| !page.contains("S.C.R.")), "{cleaned:#?}");
    }

    #[test]
    fn short_documents_keep_repeated_lines() {
        let pages = vec!["Section 7 applies.".to_owned(), "Section 7 applies.".to_owned()];
        assert_eq!(clean_pages(pages.clone()), pages);
    }

    #[test]
    fn preserves_repeated_legal_text_and_dates_outside_digital_signatures() {
        let page = page(&["Date: 2025.03.12", "Reason:", "The appeal is dismissed.",
            "The operative directions follow.", "(2017) 8 SCC 746"]);
        let cleaned = clean_pages(vec![page; 5]);
        assert!(cleaned.iter().all(|page| {
            page.contains("Date: 2025.03.12") && page.contains("Reason:")
                && page.contains("The appeal is dismissed.") && page.contains("(2017) 8 SCC 746")
        }));
    }
}
