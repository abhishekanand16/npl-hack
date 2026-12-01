use crate::citations::{
    Aliases, Citation, CitationKind, Hit, LegalReference, Occurrence, WORDS, contains_normalized,
    context, hits, kanoon_url, law_pattern, matches_law, normalize, numbered_references,
};
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, ops::Range};

#[derive(Clone, Debug, Serialize)]
pub(crate) struct CitationSpan {
    pub raw: String,
    pub kind: CitationKind,
    pub byte_start: usize,
    pub byte_end: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Occurrence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kanoon_url: Option<String>,
    /// For a citation that needs review: the closest citation in the judgment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closest: Option<Closest>,
    #[serde(skip)]
    pub key: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Closest {
    pub source_id: usize,
    pub raw: String,
    pub pages: Vec<usize>,
}

#[derive(Default, Serialize)]
pub(crate) struct CheckedCitations {
    pub verified: Vec<CitationSpan>,
    /// Not in the judgment as written, but nearly identical to a citation that is:
    /// a misspelt or truncated case name, or a reporter citation with a typo.
    pub review: Vec<CitationSpan>,
    pub invented: Vec<CitationSpan>,
}

/// Similarity above which an unmatched citation is shown for review instead of as invented.
const REVIEW_SIMILARITY: f64 = 0.85;

/// Similarity between two short strings, from 0 to 1: one minus the edit distance over
/// the longer length. Swapping two adjacent characters ("573" -> "537") is one edit.
fn similarity(left: &str, right: &str) -> f64 {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    if left.is_empty() && right.is_empty() {
        return 1.0;
    }
    let mut distance = vec![vec![0usize; right.len() + 1]; left.len() + 1];
    for (row, cells) in distance.iter_mut().enumerate() {
        cells[0] = row;
    }
    for (column, cell) in distance[0].iter_mut().enumerate() {
        *cell = column;
    }
    for row in 1..=left.len() {
        for column in 1..=right.len() {
            let cost = usize::from(left[row - 1] != right[column - 1]);
            let mut best = (distance[row - 1][column - 1] + cost).min(distance[row - 1][column] + 1).min(distance[row][column - 1] + 1);
            if row > 1 && column > 1 && left[row - 1] == right[column - 2] && left[row - 2] == right[column - 1] {
                best = best.min(distance[row - 2][column - 2] + 1);
            }
            distance[row][column] = best;
        }
    }
    1.0 - distance[left.len()][right.len()] as f64 / left.len().max(right.len()) as f64
}

struct LedgerEntry {
    kind: CitationKind,
    key: String,
    closest: Closest,
}

struct NumberedMention {
    kind: CitationKind,
    range: Range<usize>,
    numbers: Vec<String>,
    explicit_law: Option<String>,
}

struct PageIndex {
    normalized: String,
    numbered: Vec<NumberedMention>,
}

pub(crate) struct Verifier {
    ledger_ids: HashMap<CitationKind, HashMap<String, usize>>,
    page_index: Vec<PageIndex>,
    aliases: Aliases,
    entries: Vec<LedgerEntry>,
}

impl Verifier {
    #[cfg(test)]
    pub(crate) fn new(pages: &[String], ledger: &[Citation]) -> Self {
        let texts: Vec<_> = pages.iter().map(String::as_str).collect();
        Self::with_aliases(pages, ledger, Aliases::from_pages(&texts))
    }

    /// Builds a verifier that resolves short forms ("the Act 1986") with `aliases`,
    /// which may come from a larger document than `pages`.
    pub(crate) fn with_aliases(pages: &[String], ledger: &[Citation], aliases: Aliases) -> Self {
        let mut ledger_ids: HashMap<_, HashMap<_, _>> = HashMap::new();
        let mut explicit_laws = HashMap::new();
        for citation in ledger {
            ledger_ids.entry(citation.kind).or_default().insert(citation.key.clone(), citation.id);
            if let Some(legal) = &citation.legal {
                for occurrence in &citation.occurrences {
                    let location = (occurrence.page, occurrence.byte_start, citation.kind);
                    explicit_laws.insert(location, legal.law.as_str());
                }
            }
        }
        let page_index = pages.iter().enumerate().map(|(index, text)| PageIndex {
            normalized: normalize(text),
            numbered: numbered_references(text).map(|(kind, range, numbers)| {
                let explicit_law = explicit_laws.get(&(index + 1, range.start, kind));
                NumberedMention { kind, range, numbers, explicit_law: explicit_law.map(|law| (*law).to_owned()) }
            }).collect(),
        }).collect();
        let entries = ledger
            .iter()
            .map(|citation| LedgerEntry {
                kind: citation.kind,
                key: citation.key.clone(),
                closest: Closest { source_id: citation.id, raw: citation.raw.split_whitespace().collect::<Vec<_>>().join(" "), pages: citation.pages.clone() },
            })
            .collect();
        Self { ledger_ids, page_index, aliases, entries }
    }

    pub(crate) fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    pub(crate) fn metadata_page(&self, value: &str, allow_closing: bool) -> Option<usize> {
        let value = normalize(value);
        self.page_index.iter().enumerate().find_map(|(index, page)| {
            let eligible = index < 3 || (allow_closing && index >= self.page_index.len().saturating_sub(2));
            (eligible && contains_normalized(&page.normalized, &value)).then_some(index + 1)
        })
    }

    pub(crate) fn check(&self, pages: &[String], text: &str) -> CheckedCitations {
        let mut checked = CheckedCitations::default();
        for hit in hits(text, None, &self.aliases) {
            let source_id = self.ledger_ids.get(&hit.kind).and_then(|ids| ids.get(&hit.key)).copied();
            let source = source_id.is_none().then(|| self.find_in_source(pages, &hit)).flatten();
            let verified = source_id.is_some() || source.is_some();
            let closest = if verified { None } else { self.closest(&hit) };
            let span = CitationSpan {
                raw: hit.raw.to_owned(),
                kind: hit.kind,
                byte_start: hit.range.start,
                byte_end: hit.range.end,
                source_id,
                source,
                kanoon_url: verified.then(|| kanoon_url(hit.raw)),
                closest: closest.clone(),
                key: hit.key,
            };
            if verified {
                checked.verified.push(span);
            } else if closest.is_some() {
                checked.review.push(span);
            } else {
                checked.invented.push(span);
            }
        }
        checked
    }

    /// A near-identical citation of the same kind in the ledger. Statutes, Acts and
    /// articles never qualify: a different section number or year is a different law.
    fn closest(&self, hit: &Hit<'_>) -> Option<Closest> {
        if !matches!(hit.kind, CitationKind::Party | CitationKind::Reporter | CitationKind::Neutral | CitationKind::Manu) {
            return None;
        }
        self.entries
            .iter()
            .filter(|entry| entry.kind == hit.kind)
            .map(|entry| (similarity(&entry.key, &hit.key), entry))
            .filter(|(score, _)| *score >= REVIEW_SIMILARITY)
            .max_by(|left, right| left.0.total_cmp(&right.0))
            .map(|(_, entry)| entry.closest.clone())
    }

    fn find_in_source(&self, pages: &[String], hit: &Hit<'_>) -> Option<Occurrence> {
        if let Some(legal) = &hit.legal {
            return self.legal_reference_matches(pages, hit.kind, legal);
        }
        // Named Acts are extracted on every page. Use the exact ledger key checked
        // by the caller so a longer Act title cannot verify a shorter one.
        if hit.kind == CitationKind::Act {
            return None;
        }
        let normalized = normalize(hit.raw);
        let (index, page) = self.page_index.iter().enumerate()
            .find(|(_, page)| contains_normalized(&page.normalized, &normalized))?;
        let (start, _) = page.normalized.match_indices(&normalized).find(|(start, _)| {
            let end = start + normalized.len();
            (*start == 0 || page.normalized.as_bytes()[start - 1] == b' ')
                && (end == page.normalized.len() || page.normalized.as_bytes()[end] == b' ')
        })?;
        let skip = page.normalized.as_bytes()[..start].iter().filter(|byte| **byte == b' ').count();
        let text = &pages[index];
        let mut words = WORDS.find_iter(text).skip(skip);
        let first = words.next()?;
        let last = words.take(normalized.split_whitespace().count().saturating_sub(1)).last().unwrap_or(first);
        Some(source_occurrence(index + 1, text, first.start()..last.end()))
    }

    fn legal_reference_matches(&self, pages: &[String], kind: CitationKind, legal: &LegalReference) -> Option<Occurrence> {
        let law = law_pattern(&legal.law);
        let mut found = HashSet::new();
        let mut location = None;
        for (index, (text, page)) in pages.iter().zip(&self.page_index).enumerate() {
            let mut mentions = page.numbered.iter().filter(|mention| {
                mention.kind == kind
                    && mention.explicit_law.as_ref().is_none_or(|name| name == &legal.law)
                    && mention.numbers.iter().any(|number| legal.numbers.contains(number))
            }).peekable();
            if mentions.peek().is_none() {
                continue;
            }
            let aliases: Vec<_> = law.find_iter(text)
                .filter(|alias| matches_law(alias.as_str(), &legal.law))
                .map(|alias| alias.range())
                .collect();
            for mention in mentions {
                // The ledger already tied this mention to the law, e.g. "Section 23 of the
                // Act 1986" resolved to the Consumer Protection Act, 1986.
                if mention.explicit_law.as_ref() == Some(&legal.law) {
                    found.extend(mention.numbers.iter().map(String::as_str));
                    location = Some((index, mention.range.clone()));
                    continue;
                }
                let next = aliases.partition_point(|alias| alias.start < mention.range.start);
                let close = |alias: &Range<usize>| {
                    let start = alias.start.min(mention.range.start);
                    let end = alias.end.max(mention.range.end);
                    text[start..end].chars().take(501).count() <= 500
                };
                if aliases.get(next).is_some_and(close)
                    || next.checked_sub(1).is_some_and(|previous| close(&aliases[previous]))
                {
                    found.extend(mention.numbers.iter().map(String::as_str));
                    location = Some((index, mention.range.clone()));
                }
            }
            if legal.numbers.iter().all(|number| found.contains(number.as_str())) {
                break;
            }
        }
        if !legal.numbers.iter().all(|number| found.contains(number.as_str())) {
            return None;
        }
        let (index, range) = location?;
        Some(source_occurrence(index + 1, &pages[index], range))
    }
}

fn source_occurrence(page: usize, text: &str, range: Range<usize>) -> Occurrence {
    Occurrence { page, byte_start: range.start, byte_end: range.end, context: context(text, &range) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citations::extract_ledger;

    fn verifier(pages: &[String]) -> Verifier {
        let refs: Vec<_> = pages.iter().map(String::as_str).collect();
        Verifier::new(pages, &extract_ledger(&refs))
    }

    #[test]
    fn metadata_uses_closing_pages_only_for_fields_that_allow_them() {
        let pages = [
            "SUPREME COURT OF INDIA",
            "Statement of facts",
            "Submissions",
            "The High Court order dated 17 July 2023",
            "Reasons",
            "The appeal is dismissed.",
            "Justice Mira Sen\n12 March 2025",
        ].map(str::to_owned);
        let verifier = verifier(&pages);
        assert_eq!(verifier.metadata_page("SUPREME COURT OF INDIA", false), Some(1));
        assert_eq!(verifier.metadata_page("Justice Mira Sen", true), Some(7));
        assert_eq!(verifier.metadata_page("12 March 2025", true), Some(7));
        assert_eq!(verifier.metadata_page("12 March 2025", false), None);
        assert_eq!(verifier.metadata_page("17 July 2023", true), None);
        assert_eq!(verifier.metadata_page("12 March 2026", true), None);
    }

    #[test]
    fn checks_a_repeated_cite_and_keeps_the_planted_fake() {
        let pages = vec![include_str!("../fixtures/mini_judgment.txt").to_owned()];
        let verifier = verifier(&pages);
        let sentence = "अदालत ने 2017 (8) SCC 746 का उल्लेख किया। AIR 1999 SC 99999 is fabricated.";
        let checked = verifier.check(&pages, sentence);
        assert_eq!(checked.verified.len(), 1);
        assert!(checked.verified[0].source_id.is_some());
        assert!(checked.verified[0].kanoon_url.is_some());
        assert_eq!(checked.invented.len(), 1);
        let fake = &checked.invented[0];
        assert_eq!(&sentence[fake.byte_start..fake.byte_end], "AIR 1999 SC 99999");
        assert!(fake.kanoon_url.is_none());
    }

    #[test]
    fn checks_statute_aliases_with_the_correct_number_within_500_characters() {
        let pages = vec![format!(
            "The Indian Penal Code, 1860 applies. {} Section 302 sets the punishment. {} Section 211 and Article 211 were discussed. The Constitution was cited.",
            "अ".repeat(160), "x".repeat(510),
        )];
        let verifier = verifier(&pages);
        let checked = verifier.check(&pages, "Section 302 IPC, Section 303 IPC, Section 211 IPC and Article 21 of the Constitution.");
        assert_eq!(checked.verified.len(), 1);
        assert_eq!(checked.verified[0].raw, "Section 302 IPC");
        assert_eq!(checked.invented.len(), 3);
    }

    #[test]
    fn rejects_wrong_year_wrong_law_and_prefix_matches() {
        let pages = vec!["Section 4 BNS applies. The IPC is discussed generally. AIR 1999 SC 99999. 2023INSC123.".to_owned()];
        let verifier = verifier(&pages);
        let checked = verifier.check(&pages, "Section 4 IPC; Section 4 of Bharatiya Nyaya Sanhita, 2022; AIR 1999 SC 9999; 2023 INSC 123");
        // The wrong-year Act is flagged both as a section reference and as an Act citation.
        let invented: Vec<_> = checked.invented.iter().map(|span| span.raw.as_str()).collect();
        assert_eq!(invented, ["Section 4 IPC", "Section 4 of Bharatiya Nyaya Sanhita, 2022", "Bharatiya Nyaya Sanhita, 2022"]);
        // One digit short of a reporter citation in the source: shown for review with the closest match.
        assert_eq!(checked.review[0].raw, "AIR 1999 SC 9999");
        assert_eq!(checked.review[0].closest.as_ref().unwrap().raw, "AIR 1999 SC 99999");
        assert_eq!(checked.verified[0].raw, "2023 INSC 123");
    }

    #[test]
    fn near_identical_case_names_and_reporters_need_review_but_statutes_do_not() {
        let pages = vec![
            "The court relied on Leelavathi Kirtilal Medical Trust v. Unique Shanti Developers, (2020) 2 SCC 265. Section 302 of the Indian Penal Code, 1860 was cited.".to_owned(),
        ];
        let verifier = verifier(&pages);
        let checked = verifier.check(
            &pages,
            "Lilavathi Kirtilal Medical Trust v. Unique Shanti Developers, (2020) 2 SCC 256; Section 303 of the Indian Penal Code, 1860; Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225.",
        );
        let review: Vec<_> = checked.review.iter().map(|span| (span.raw.as_str(), span.closest.as_ref().unwrap().raw.as_str())).collect();
        assert_eq!(review, [
            ("Lilavathi Kirtilal Medical Trust v. Unique Shanti Developers", "Leelavathi Kirtilal Medical Trust v. Unique Shanti Developers"),
            ("(2020) 2 SCC 256", "(2020) 2 SCC 265"),
        ]);
        let invented: Vec<_> = checked.invented.iter().map(|span| span.raw.as_str()).collect();
        assert_eq!(invented, ["Section 303 of the Indian Penal Code, 1860", "Kesavananda Bharati v. State of Kerala", "(1973) 4 SCC 225"]);
        assert!(checked.verified.iter().any(|span| span.raw == "Indian Penal Code, 1860"));
    }

    #[test]
    fn act_names_with_a_sentence_opener_still_verify() {
        let pages = vec!["The Consumer Protection Act, 1986 governs this appeal.".to_owned()];
        let verifier = verifier(&pages);
        for text in ["Both the Consumer Protection Act, 1986 and later law apply.", "Neither Consumer Protection Act, 1986 nor any rule bars it."] {
            let checked = verifier.check(&pages, text);
            assert!(checked.invented.is_empty() && checked.review.is_empty(), "{text}");
            assert_eq!(checked.verified.len(), 1, "{text}");
        }
        assert_eq!(verifier.check(&pages, "Both the Consumer Protection Act, 1987 applies.").invented.len(), 1);
    }

    #[test]
    fn similarity_is_normalised_edit_distance() {
        assert_eq!(similarity("abc", "abc"), 1.0);
        assert_eq!(similarity("2020 2 scc 265", "2020 2 scc 256"), 1.0 - 1.0 / 14.0);
        assert_eq!(similarity("2022 insc 573", "2022 insc 537"), 1.0 - 1.0 / 13.0);
        assert!(similarity("kesavananda bharati v state of kerala", "maneka gandhi v union of india") < 0.5);
    }

    #[test]
    fn never_verifies_an_act_using_only_a_suffix_of_its_title() {
        for (source, query) in [
            ("Consumer Protection Act, 1986", "Digital Consumer Protection Act, 1986"),
            ("Digital Consumer Protection Act, 1986", "Consumer Protection Act, 1986"),
        ] {
            let pages = vec![format!("The {source} governs this appeal.")];
            let checked = verifier(&pages).check(&pages, query);
            assert!(checked.verified.is_empty());
            assert_eq!(checked.invented[0].raw, query);
        }
    }
}
