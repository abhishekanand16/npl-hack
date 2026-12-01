//! Admits citations a model suggests only when they are found in the judgment's text.
//!
//! The model is used as a recall aid: it may spot citation formats the patterns in
//! `citations.rs` miss. Nothing it says is trusted. Each suggestion must be found in the
//! uploaded text, preserving words and punctuation while allowing spacing differences.
//! Found suggestions carry the page and surrounding text as evidence; the rest are
//! reported as rejected.

use crate::{
    citations::{Aliases, Citation, CitationKind, Occurrence, WORDS, context, hits, kanoon_url},
    models::SuggestedCitation,
    verify::CitationSpan,
};
use regex::Regex;
use serde::Serialize;
use std::{collections::HashSet, ops::Range, sync::LazyLock};

/// Longest suggestion considered, in characters; a citation is short.
const MAX_SUGGESTION_CHARS: usize = 200;

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{L}\p{M}\p{N}]+|[^\p{L}\p{M}\p{N}\s]").unwrap()
});
static LEGAL_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:sub-)?sections?|rules?|articles?|orders?|regulations?|notifications?|civil appeals?|writ petitions?|disputes?|complaints?|W\.?\s*P\.?|SLP)\b").unwrap()
});
static SUBSECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*\(\s*(?:[0-9]+|[a-z]|[ivxlcdm]{1,6})\s*\)").unwrap()
});

fn citation_shaped(text: &str) -> bool {
    if LEGAL_LABEL.is_match(text) && text.chars().any(|character| character.is_ascii_digit()) {
        return true;
    }
    if hits(text, None, &Aliases::default()).iter().any(|hit| hit.raw == text) {
        return true;
    }
    // Short case names may lack a reporter or "v.". Require a title rather
    // than admitting arbitrary matching prose.
    let mut name_words = 0;
    for word in WORDS.find_iter(text).map(|word| word.as_str()) {
        if word.starts_with(char::is_uppercase) {
            name_words += 1;
        } else if !matches!(word, "of" | "the" | "and" | "for" | "in" | "v" | "vs" | "versus") {
            return false;
        }
    }
    name_words >= 2
}

fn citation_key(text: &str) -> String {
    TOKENS.find_iter(text).map(|token| token.as_str().to_lowercase()).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct FoundCitation {
    pub id: usize,
    pub kind: CitationKind,
    pub occurrences: Vec<Occurrence>,
    #[serde(skip)]
    pub key: String,
    #[serde(skip)]
    phrase: Phrase,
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
    /// Suggestions that lack a citation form or an exact source match.
    pub rejected: Vec<String>,
}

#[derive(Clone, Debug)]
struct Phrase {
    pattern: Regex,
    numbered: bool,
}

impl Phrase {
    fn new(text: &str) -> Option<Self> {
        if text.chars().count() > MAX_SUGGESTION_CHARS {
            return None;
        }
        let words: Vec<&str> = WORDS.find_iter(text).map(|word| word.as_str()).collect();
        if words.len() < 2 || !words.iter().any(|word| word.chars().any(char::is_alphabetic)) {
            return None;
        }
        let mut pattern = r"(?i)".to_owned();
        let mut word_before = None;
        for token in TOKENS.find_iter(text).map(|token| token.as_str()) {
            let word = WORDS.is_match(token);
            pattern.push_str(match word_before {
                None if word => r"\b",
                None => "",
                Some(true) if word => r"\s+",
                Some(_) => r"\s*",
            });
            pattern.push_str(&regex::escape(token));
            word_before = Some(word);
        }
        if word_before == Some(true) {
            pattern.push_str(r"\b");
        }
        let pattern = Regex::new(&pattern).ok()?;
        let numbered = LEGAL_LABEL.is_match(text)
            && text.trim_end().ends_with(|character: char| character.is_ascii_digit() || character == ')');
        Some(Self { pattern, numbered })
    }

    fn ranges<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.pattern.find_iter(text).filter(|found| {
            !self.numbered || !SUBSECTION.is_match(&text[found.end()..])
        }).map(|found| found.range())
    }

    fn locate(&self, pages: &[String], page_hint: usize) -> Option<(usize, Range<usize>)> {
        let hinted = page_hint.checked_sub(1).filter(|index| *index < pages.len());
        hinted.into_iter().chain((0..pages.len()).filter(|index| Some(*index) != hinted))
            .find_map(|index| self.ranges(&pages[index]).next().map(|range| (index + 1, range)))
    }
}

#[cfg(test)]
pub(crate) fn locate(pages: &[String], text: &str, page_hint: usize) -> Option<(usize, Range<usize>)> {
    Phrase::new(text)?.locate(pages, page_hint)
}

impl FoundCitation {
    pub(crate) fn spans<'a>(&'a self, text: &'a str) -> impl Iterator<Item = CitationSpan> + 'a {
        self.phrase.ranges(text).filter(|range| {
            if !self.phrase.numbered {
                return true;
            }
            let tail = text[range.end..].trim_start().to_ascii_lowercase();
            !tail.starts_with("of ") && !tail.starts_with("under ")
                && !tail.strip_prefix(',').is_some_and(|suffix| suffix.trim_start().starts_with(|ch: char| ch.is_ascii_digit()))
        }).map(|range| CitationSpan {
            raw: text[range.clone()].to_owned(), kind: self.kind, byte_start: range.start,
            byte_end: range.end, source_id: Some(self.id),
            source: self.occurrences.first().cloned(), kanoon_url: Some(self.kanoon_url.clone()),
            closest: None, key: self.key.clone(),
        })
    }
}

/// Checks each suggestion against the judgment and the existing ledger.
pub(crate) fn admit(pages: &[String], ledger: &[Citation], suggestions: Vec<SuggestedCitation>) -> SuggestionReport {
    let ledger_texts: HashSet<_> = ledger.iter().map(|citation| citation_key(&citation.raw)).collect();
    let mut report = SuggestionReport::default();
    let mut seen = HashSet::new();
    for suggestion in suggestions {
        let text = suggestion.text.trim();
        if text.is_empty() {
            continue;
        }
        let phrase = (text.chars().count() <= MAX_SUGGESTION_CHARS && citation_shaped(text))
            .then(|| Phrase::new(text)).flatten();
        let located = phrase.and_then(|phrase| {
            let (page, range) = phrase.locate(pages, suggestion.page)?;
            Some((phrase, page, range))
        });
        let Some((phrase, page, range)) = located else {
            report.rejected.push(text.chars().take(120).collect());
            continue;
        };
        let raw = pages[page - 1][range.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
        let key = citation_key(&raw);
        if ledger_texts.contains(&key) {
            report.duplicates += 1;
            continue;
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        let excerpt = context(&pages[page - 1], &range);
        report.found.push(FoundCitation {
            id: 0, kind: CitationKind::Other, key, phrase, raw: raw.clone(), page,
            kanoon_url: kanoon_url(&raw), context: excerpt.clone(),
            occurrences: vec![Occurrence { page, byte_start: range.start, byte_end: range.end, context: excerpt }],
        });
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
    fn locates_text_across_line_breaks_and_preserves_legal_punctuation() {
        let pages = vec!["Nothing here.".to_owned(), "The Board relied on\nRule 14(3) of the Motor\nVehicle Permit Rules, 1989; it failed.".to_owned()];
        let (page, range) = locate(&pages, "Rule 14 (3) of the Motor Vehicle Permit Rules, 1989", 1).unwrap();
        assert_eq!(page, 2);
        assert_eq!(&pages[1][range], "Rule 14(3) of the Motor\nVehicle Permit Rules, 1989");
        assert!(locate(&pages, "Rule 15(3) of the Motor Vehicle Permit Rules, 1989", 2).is_none());
        assert!(locate(&pages, "Rules", 2).is_none(), "single words are too weak to admit");
        let pages = vec!["Section 2(7)(ii) of the Act defines it.".to_owned()];
        let (_, range) = locate(&pages, "Section 2(7)(ii)", 1).unwrap();
        assert_eq!(&pages[0][range], "Section 2(7)(ii)");
        assert!(locate(&pages, "Section 2, 7 (ii)", 1).is_none());
        assert!(locate(&pages, "Section 2(7)", 1).is_none());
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
