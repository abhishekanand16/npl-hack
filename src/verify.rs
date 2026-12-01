use crate::citations::{
    Aliases, Citation, CitationKind, Hit, LegalReference, contains_normalized, hits, kanoon_url,
    law_pattern, matches_law, normalize, numbered_references,
};
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, ops::Range};

#[derive(Debug, Serialize)]
pub(crate) struct CitationSpan {
    pub raw: String,
    pub kind: CitationKind,
    pub byte_start: usize,
    pub byte_end: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kanoon_url: Option<String>,
    #[serde(skip)]
    pub key: String,
}

#[derive(Default)]
pub(crate) struct CheckedCitations {
    pub verified: Vec<CitationSpan>,
    pub invented: Vec<CitationSpan>,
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
}

impl Verifier {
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
        Self { ledger_ids, page_index, aliases }
    }

    pub(crate) fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    pub(crate) fn appears_in_preamble(&self, value: &str) -> bool {
        let value = normalize(value);
        self.page_index.iter().take(3).any(|page| contains_normalized(&page.normalized, &value))
    }

    pub(crate) fn check(&self, pages: &[String], text: &str) -> CheckedCitations {
        let mut checked = CheckedCitations::default();
        for hit in hits(text, None, &self.aliases) {
            let source_id = self.ledger_ids.get(&hit.kind).and_then(|ids| ids.get(&hit.key)).copied();
            let verified = source_id.is_some() || self.appears_in_source(pages, &hit);
            let span = CitationSpan {
                raw: hit.raw.to_owned(),
                kind: hit.kind,
                byte_start: hit.range.start,
                byte_end: hit.range.end,
                source_id,
                kanoon_url: verified.then(|| kanoon_url(hit.raw)),
                key: hit.key,
            };
            if verified {
                checked.verified.push(span);
            } else {
                checked.invented.push(span);
            }
        }
        checked
    }

    fn appears_in_source(&self, pages: &[String], hit: &Hit<'_>) -> bool {
        if let Some(legal) = &hit.legal {
            return self.legal_reference_matches(pages, hit.kind, legal);
        }
        let normalized = normalize(hit.raw);
        self.page_index.iter().any(|page| contains_normalized(&page.normalized, &normalized))
    }

    fn legal_reference_matches(&self, pages: &[String], kind: CitationKind, legal: &LegalReference) -> bool {
        let law = law_pattern(&legal.law);
        let mut found = HashSet::new();
        for (text, page) in pages.iter().zip(&self.page_index) {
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
                }
            }
            if legal.numbers.iter().all(|number| found.contains(number.as_str())) {
                return true;
            }
        }
        false
    }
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
        assert_eq!(invented, ["Section 4 IPC", "Section 4 of Bharatiya Nyaya Sanhita, 2022", "Bharatiya Nyaya Sanhita, 2022", "AIR 1999 SC 9999"]);
        assert_eq!(checked.verified[0].raw, "2023 INSC 123");
    }
}
