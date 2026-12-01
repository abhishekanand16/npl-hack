//! Admits citations a model suggests only when they are found in the judgment's text.
//!
//! The model is used as a recall aid: it may spot citation formats the patterns in
//! `citations.rs` miss. Nothing it says is trusted. Each suggestion must be found in the
//! uploaded text, word for word, allowing only spacing and punctuation between words.
//! Found suggestions carry the page and surrounding text as evidence; the rest are
//! reported as rejected.

use crate::{
    citations::{Citation, WORDS, contains_normalized, context, kanoon_url, normalize},
    models::SuggestedCitation,
};
use regex::Regex;
use serde::Serialize;
use std::ops::Range;

/// Longest suggestion considered, in characters; a citation is short.
const MAX_SUGGESTION_CHARS: usize = 300;

#[derive(Debug, Serialize)]
pub(crate) struct FoundCitation {
    /// The text as it appears in the judgment (whitespace collapsed).
    pub raw: String,
    pub page: usize,
    pub context: String,
    pub kanoon_url: String,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct SuggestionReport {
    /// Suggestions found in the judgment and not already in the ledger.
    pub found: Vec<FoundCitation>,
    /// Suggestions found in the judgment that the ledger already lists.
    pub duplicates: usize,
    /// Suggestions not found in the judgment's text.
    pub rejected: Vec<String>,
}

/// Finds `text` in the pages, trying the suggested page first. Words must appear in
/// order; only non-word characters (spaces, punctuation, line breaks) may differ.
pub(crate) fn locate(pages: &[String], text: &str, page_hint: usize) -> Option<(usize, Range<usize>)> {
    if text.chars().count() > MAX_SUGGESTION_CHARS {
        return None;
    }
    let words: Vec<&str> = WORDS.find_iter(text).map(|word| word.as_str()).collect();
    if words.len() < 2 || !words.iter().any(|word| word.chars().any(char::is_alphabetic)) {
        return None;
    }
    let pattern = words.iter().map(|word| regex::escape(word)).collect::<Vec<_>>().join(r"[^\p{L}\p{M}\p{N}]{1,8}");
    let pattern = Regex::new(&format!(r"(?i)\b{pattern}\b")).ok()?;
    let hinted = page_hint.checked_sub(1).filter(|index| *index < pages.len());
    // Closing brackets after the last word ("Section 2(7)") are kept when the page has them too.
    let closing: String = text.trim_end().chars().rev().take_while(|character| matches!(character, ')' | ']')).collect();
    hinted
        .into_iter()
        .chain((0..pages.len()).filter(|index| Some(*index) != hinted))
        .find_map(|index| {
            let found = pattern.find(&pages[index])?;
            let after = &pages[index][found.end()..];
            let extra: usize = closing.chars().rev().zip(after.chars()).take_while(|(wanted, actual)| wanted == actual).map(|(_, actual)| actual.len_utf8()).sum();
            Some((index + 1, found.start()..found.end() + extra))
        })
}

/// Checks each suggestion against the judgment and the existing ledger.
pub(crate) fn admit(pages: &[String], ledger: &[Citation], suggestions: Vec<SuggestedCitation>) -> SuggestionReport {
    let ledger_texts: Vec<String> = ledger.iter().map(|citation| normalize(&citation.raw)).collect();
    let mut report = SuggestionReport::default();
    let mut seen: Vec<String> = Vec::new();
    for suggestion in suggestions {
        let text = suggestion.text.trim();
        if text.is_empty() {
            continue;
        }
        let Some((page, range)) = locate(pages, text, suggestion.page) else {
            report.rejected.push(text.chars().take(120).collect());
            continue;
        };
        let raw = pages[page - 1][range.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
        let normalized = normalize(&raw);
        let overlaps = |other: &String| contains_normalized(other, &normalized) || contains_normalized(&normalized, other);
        if ledger_texts.iter().any(overlaps) {
            report.duplicates += 1;
            continue;
        }
        if seen.iter().any(overlaps) {
            continue;
        }
        seen.push(normalized);
        report.found.push(FoundCitation { kanoon_url: kanoon_url(&raw), context: context(&pages[page - 1], &range), raw, page });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citations::extract_ledger;

    fn suggestion(text: &str, page: usize) -> SuggestedCitation {
        SuggestedCitation { text: text.to_owned(), page }
    }

    #[test]
    fn locates_text_across_line_breaks_and_punctuation_differences() {
        let pages = vec!["Nothing here.".to_owned(), "The Board relied on\nRule 14(3) of the Motor\nVehicle Permit Rules, 1989; it failed.".to_owned()];
        let (page, range) = locate(&pages, "Rule 14 (3) of the Motor Vehicle Permit Rules 1989", 1).unwrap();
        assert_eq!(page, 2);
        assert_eq!(&pages[1][range], "Rule 14(3) of the Motor\nVehicle Permit Rules, 1989");
        assert!(locate(&pages, "Rule 15(3) of the Motor Vehicle Permit Rules 1989", 2).is_none());
        assert!(locate(&pages, "Rules", 2).is_none(), "single words are too weak to admit");
        let pages = vec!["Section 2(7)(ii) of the Act defines it.".to_owned()];
        let (_, range) = locate(&pages, "Section 2(7)(ii)", 1).unwrap();
        assert_eq!(&pages[0][range], "Section 2(7)(ii)");
    }

    #[test]
    fn admits_only_text_found_in_the_judgment_and_not_already_in_the_ledger() {
        let pages = vec![
            "The petitioner relied on Tara Sen v. Town Board, (2017) 8 SCC 746. The Board cited Notification No. S.O. 1234(E) dated 5 May 2020.".to_owned(),
        ];
        let texts: Vec<_> = pages.iter().map(String::as_str).collect();
        let ledger = extract_ledger(&texts);
        let report = admit(&pages, &ledger, vec![
            suggestion("Notification No. S.O. 1234(E) dated 5 May 2020", 1),
            suggestion("Notification No. S.O. 1234 (E) dated 5 May 2020", 1),
            suggestion("Tara Sen v. Town Board", 1),
            suggestion("Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225", 1),
        ]);
        assert_eq!(report.found.len(), 1);
        assert_eq!(report.found[0].raw, "Notification No. S.O. 1234(E) dated 5 May 2020");
        assert_eq!(report.found[0].page, 1);
        assert!(report.found[0].context.contains("The Board cited Notification"));
        assert_eq!(report.duplicates, 1);
        assert_eq!(report.rejected, ["Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225"]);
    }
}
