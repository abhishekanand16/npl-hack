use regex::Regex;
use serde::Serialize;
use std::{collections::HashMap, ops::Range, sync::LazyLock};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CitationKind {
    Reporter,
    Neutral,
    Manu,
    Party,
    Statute,
    Article,
    CourtRule,
    CaseNumber,
}

#[derive(Debug, Serialize)]
pub(crate) struct Occurrence {
    pub page: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct Citation {
    pub id: usize,
    pub kind: CitationKind,
    pub raw: String,
    pub pages: Vec<usize>,
    pub occurrences: Vec<Occurrence>,
    pub kanoon_url: String,
    #[serde(skip)]
    pub key: String,
    #[serde(skip)]
    pub legal: Option<LegalReference>,
}

#[derive(Debug)]
pub(crate) struct Hit<'a> {
    pub kind: CitationKind,
    pub raw: &'a str,
    pub range: Range<usize>,
    pub key: String,
    pub legal: Option<LegalReference>,
}

#[derive(Debug)]
pub(crate) struct LegalReference {
    pub numbers: Vec<String>,
    pub law: String,
}

pub(crate) static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}]+").unwrap());

const SECTION: &str = r"\b(?:sections?|secs?\.?|s\.)\s+";
const ARTICLE: &str = r"\b(?:articles?|arts?\.?)\s+";
const NUMBER: &str = r"[0-9]+(?:[-‑]?[A-Z])?\b(?:\s*\(\s*[0-9A-Z]{1,6}\s*\))*";
const YEAR: &str = r"(?:\s*,?\s*[0-9]{4})?";
const OTHER_ACT: &str = r"(?:[\p{L}\p{M}][\p{L}\p{M}'’.&/–-]*\s+){1,15}(?:Act|Code)\s*,?\s*[0-9]{4}";

struct Law {
    key: &'static str,
    name: &'static str,
    year: &'static str,
    abbreviation: &'static str,
    title: &'static str,
}

const LAWS: &[Law] = &[
    Law {
        key: "ipc",
        name: "indian penal code",
        year: "1860",
        abbreviation: r"I\.?\s*P\.?\s*C\.?",
        title: r"Indian\s+Penal\s+Code",
    },
    Law {
        key: "crpc",
        name: "code of criminal procedure",
        year: "1973",
        abbreviation: r"Cr\.?\s*P\.?\s*C\.?",
        title: r"Code\s+of\s+Criminal\s+Procedure",
    },
    Law {
        key: "cpc",
        name: "code of civil procedure",
        year: "1908",
        abbreviation: r"C\.?\s*P\.?\s*C\.?",
        title: r"(?:Code\s+of\s+Civil\s+Procedure|Civil\s+Procedure\s+Code)",
    },
    Law {
        key: "bns",
        name: "bharatiya nyaya sanhita",
        year: "2023",
        abbreviation: r"B\.?\s*N\.?\s*S\.?",
        title: r"Bharatiya\s+Nyaya\s+Sanhita",
    },
    Law {
        key: "bnss",
        name: "bharatiya nagarik suraksha sanhita",
        year: "2023",
        abbreviation: r"B\.?\s*N\.?\s*S\.?\s*S\.?",
        title: r"Bharatiya\s+Nagarik\s+Suraksha\s+Sanhita",
    },
    Law {
        key: "bsa",
        name: "bharatiya sakshya adhiniyam",
        year: "2023",
        abbreviation: r"B\.?\s*S\.?\s*A\.?",
        title: r"Bharatiya\s+Sakshya\s+Adhiniyam",
    },
    Law {
        key: "ibc",
        name: "insolvency and bankruptcy code",
        year: "2016",
        abbreviation: r"I\.?\s*B\.?\s*C\.?",
        title: r"Insolvency\s+and\s+Bankruptcy\s+Code",
    },
    Law {
        key: "constitution",
        name: "constitution of india",
        year: "",
        abbreviation: "Constitution",
        title: r"Constitution\s+of\s+India",
    },
];

impl Law {
    fn pattern(&self) -> String {
        let year = if self.year.is_empty() { "" } else { YEAR };
        format!("(?:{}{year}|{}{year})", self.title, self.abbreviation)
    }

    fn matches(&self, name: &str) -> bool {
        let (name, year) = name
            .rsplit_once(' ')
            .filter(|(_, end)| end.len() == 4 && end.bytes().all(|byte| byte.is_ascii_digit()))
            .map_or((name, None), |(base, year)| (base, Some(year)));
        (year.is_none() || year == Some(self.year))
            && (name == self.name
                || (self.key == "cpc" && name == "civil procedure code")
                || name.replace(' ', "") == self.key)
    }
}

fn law_key(raw: &str) -> String {
    let name = normalize(raw);
    match LAWS.iter().find(|law| law.matches(&name)) {
        Some(law) => law.key.to_owned(),
        None => name,
    }
}

pub(crate) fn law_pattern(key: &str) -> Regex {
    let pattern = LAWS.iter().find(|law| law.key == key).map_or_else(
        || {
            key.split_whitespace()
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join(r"[\s,./–-]+")
        },
        Law::pattern,
    );
    Regex::new(&format!(r"(?i)\b(?:{pattern})\b")).unwrap()
}

pub(crate) fn matches_law(raw: &str, key: &str) -> bool {
    law_key(raw) == key
}

fn numbered_pattern(label: &str) -> String {
    format!(r"{label}(?P<numbers>{NUMBER}(?:\s*(?:,|and\b|or\b|to\b|&|[-–])\s*{NUMBER}){{0,9}})")
}

static NUMBER_TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i){NUMBER}")).unwrap());

fn numbers(raw: &str) -> Vec<String> {
    NUMBER_TOKEN
        .find_iter(raw)
        .map(|number| normalize(number.as_str()))
        .collect()
}

static NUMBERED: LazyLock<[(CitationKind, Regex); 2]> = LazyLock::new(|| {
    [
        (CitationKind::Statute, SECTION),
        (CitationKind::Article, ARTICLE),
    ]
    .map(|(kind, label)| {
        let pattern = numbered_pattern(label);
        (kind, Regex::new(&format!("(?i){pattern}")).unwrap())
    })
});

pub(crate) fn numbered_references(text: &str) -> impl Iterator<Item = (CitationKind, Range<usize>, Vec<String>)> + '_ {
    NUMBERED.iter().flat_map(|(kind, pattern)| {
        pattern.captures_iter(text).map(|captures| {
            (
                *kind,
                captures.get(0).unwrap().range(),
                numbers(&captures["numbers"]),
            )
        })
    })
}

static PATTERNS: LazyLock<Vec<(CitationKind, Regex)>> = LazyLock::new(|| {
    use CitationKind::*;
    let patterns = [
        (Reporter, r"(?i)(?:\(\s*[0-9]{4}\s*\)\s*[0-9]+|\b[0-9]{4}\s*\(\s*[0-9]+\s*\))\s*SCC(?:\s*\(\s*(?:Cri|Civ|L\s*&\s*S)\s*\))?\s+[0-9]+\b"),
        (Reporter, r"(?i)\bAIR\s+[0-9]{4}\s+[A-Z]{2,12}\s+[0-9]+\b"),
        (Reporter, r"(?i)\[\s*(?P<scr_year>[0-9]{4})\s*\]\s*(?P<scr_vol>[0-9]+)\s*SCR\s+(?P<scr_page>[0-9]+)\b"),
        (Reporter, r"(?i)\b(?P<scr_year>[0-9]{4})\s+SCR\s*\(\s*(?P<scr_vol>[0-9]+)\s*\)\s*(?P<scr_page>[0-9]+)\b"),
        (Reporter, r"(?i)\b[0-9]{4}\s+SCC\s+OnLine\s+[A-Z]{2,12}(?:[-\s]+[A-Z]{2,12}){0,2}\s+[0-9]+\b"),
        (Reporter, r"(?i)\bJT\s+[0-9]{4}\s*\(\s*[0-9]+\s*\)\s*[A-Z]{2,12}\s+[0-9]+\b"),
        (Reporter, r"(?i)(?:\(\s*[0-9]{4}\s*\)\s*[0-9]+|\b[0-9]{4}\s*\(\s*[0-9]+\s*\))\s*SCALE\s+[0-9]+\b"),
        (Manu, r"(?i)\bMANU\s*/\s*[A-Z]{2,12}\s*/\s*[0-9]+\s*/\s*[0-9]{4}\b"),
        (Neutral, r"(?i)\b(?P<year>[0-9]{4})\s*INSC\s*(?P<identifier>[0-9]+)\b"),
        (Neutral, r"(?i)\b[0-9]{4}\s*:\s*[A-Z]{2,12}(?:-[A-Z]{1,8})?\s*:\s*[0-9]+(?:-[A-Z]{1,8})?\b"),
        (CaseNumber, r"(?i)\b(?:(?:criminal|civil)\s+appeals?|writ\s+petitions?|special\s+leave\s+petitions?|[CM]\.\s*A\.|SLP(?:\s*\(\s*(?:Crl\.?|C)\s*\))?)(?:\s*\(\s*(?:criminal|civil)\s*\))?\s*(?:No(?:s|\(s\))?\.?\s*)[0-9]+(?:\s*[-–]\s*[0-9]+)?\s*(?:of\s+|/\s*)[0-9]{4}\b"),
    ];
    let known_acts = LAWS[..LAWS.len() - 1]
        .iter()
        .map(Law::pattern)
        .collect::<Vec<_>>()
        .join("|");
    let constitution = LAWS.last().unwrap().pattern();
    let cpc = LAWS.iter().find(|law| law.key == "cpc").unwrap().pattern();
    let sections = numbered_pattern(SECTION);
    let articles = numbered_pattern(ARTICLE);
    let legal_patterns = [
        (Statute, format!(r"(?i){sections}\s+(?:of\s+)?(?:the\s+)?(?P<law>{known_acts}|{OTHER_ACT})\b")),
        (Article, format!(r"(?i){articles}\s+(?:of\s+)?(?:the\s+)?(?P<law>{constitution})\b")),
        (CourtRule, format!(r"(?i)\bOrder\s+(?P<order>[IVXLCDM]+|[0-9]+)\b\s*,?\s+Rule\s+(?P<rule>{NUMBER})\s+(?:of\s+)?(?:the\s+)?(?P<law>{cpc})\b")),
    ];
    patterns
        .into_iter()
        .map(|(kind, pattern)| (kind, Regex::new(pattern).unwrap()))
        .chain(legal_patterns.iter().map(|(kind, pattern)| (*kind, Regex::new(pattern).unwrap())))
        .collect()
});

static PARTY: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"\p{Lu}[\p{L}\p{M}\p{N}'’/-]*";
    let abbreviation = r"(?i:(?:Ltd|Pvt|Co|Anr|Ors|Inc|Dr|Mr|Ms|Smt)\.|M/s)";
    let token = format!(r"(?:{abbreviation}|(?:\p{{Lu}}\.){{1,5}}(?:\s*{name})?|{name})");
    let connectors = r"(?:of|the|and|for|in|on|at|de|&)";
    let space = r"[\p{Zs}\t]+";
    let party = format!(r"{token}(?:{space}(?:{connectors}{space}){{0,2}}{token}){{0,8}}");
    let role = r"(?:\s*(?:[.·_]{2,}|…+)\s*(?i:appellants?|petitioners?|plaintiffs?|complainants?)(?:\([sS]\))?)?";
    Regex::new(&format!(
        r"\b(?P<left>{party}){role}\s+(?i:vs\.?|v\.?|versus)\s+(?P<right>{party})\b"
    ))
    .unwrap()
});

pub(crate) fn normalize(text: &str) -> String {
    let lower = text.to_lowercase();
    WORDS
        .find_iter(&lower)
        .map(|word| match word.as_str() {
            "versus" | "vs" => "v",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn contains_normalized(text: &str, needle: &str) -> bool {
    !needle.is_empty()
        && text.match_indices(needle).any(|(start, found)| {
            let end = start + found.len();
            (start == 0 || text.as_bytes()[start - 1] == b' ')
                && (end == text.len() || text.as_bytes()[end] == b' ')
        })
}

fn close_to_reported_case(text: &str, party: &Range<usize>, cases: &[Range<usize>]) -> bool {
    let next = cases.partition_point(|case| case.start < party.end);
    let close = |case: &Range<usize>| {
        let gap = if case.start >= party.end {
            &text[party.end..case.start]
        } else if case.end <= party.start {
            &text[case.end..party.start]
        } else {
            ""
        };
        gap.chars().take(201).count() <= 200
    };
    cases.get(next).is_some_and(close)
        || next.checked_sub(1).is_some_and(|previous| close(&cases[previous]))
}

// `source_page` applies the source-only precision rule for party names. Every
// party-shaped hit in generated prose is checked, regardless of its position.
pub(crate) fn hits(text: &str, source_page: Option<usize>) -> Vec<Hit<'_>> {
    let mut hits = Vec::new();
    for (kind, pattern) in PATTERNS.iter() {
        for capture in pattern.captures_iter(text) {
            let span = capture.get(0).unwrap();
            let raw = span.as_str();
            let legal = capture.name("numbers").map(|matched| LegalReference {
                numbers: numbers(matched.as_str()),
                law: law_key(&capture["law"]),
            });
            if source_page.is_some() && legal.is_some() && raw.chars().take(501).count() > 500 {
                continue;
            }
            let key = if let Some(legal) = &legal {
                format!("{} {}", legal.numbers.join(" / "), legal.law)
            } else if capture.name("year").is_some() {
                format!("{} insc {}", &capture["year"], &capture["identifier"])
            } else if capture.name("scr_year").is_some() {
                format!("{} {} scr {}", &capture["scr_year"], &capture["scr_vol"], &capture["scr_page"])
            } else if *kind == CitationKind::CourtRule {
                format!("order {} rule {} {}", normalize(&capture["order"]), normalize(&capture["rule"]), law_key(&capture["law"]))
            } else {
                normalize(raw)
            };
            hits.push(Hit { kind: *kind, raw, key, range: span.range(), legal });
        }
    }

    let mut reported_cases: Vec<_> = hits
        .iter()
        .filter(|hit| matches!(hit.kind, CitationKind::Reporter | CitationKind::Neutral | CitationKind::Manu))
        .map(|hit| hit.range.clone())
        .collect();
    reported_cases.sort_unstable_by_key(|span| span.start);
    for capture in PARTY.captures_iter(text) {
        let span = capture.get(0).unwrap();
        if source_page.is_none_or(|page| page <= 2)
            || close_to_reported_case(text, &span.range(), &reported_cases)
        {
            hits.push(Hit {
                kind: CitationKind::Party,
                raw: span.as_str(),
                key: format!("{} v {}", normalize(&capture["left"]), normalize(&capture["right"])),
                range: span.range(),
                legal: None,
            });
        }
    }
    hits.sort_unstable_by_key(|hit| (hit.range.start, hit.range.end));
    hits
}

pub(crate) fn kanoon_url(citation: &str) -> String {
    let query = citation.split_whitespace().collect::<Vec<_>>().join(" ");
    let params = form_urlencoded::Serializer::new(String::new())
        .append_pair("formInput", &query)
        .finish();
    format!("https://indiankanoon.org/search/?{params}")
}

pub(crate) fn extract_ledger(pages: &[&str]) -> Vec<Citation> {
    let mut ledger: Vec<Citation> = Vec::new();
    let mut indices = HashMap::new();
    for (page_index, text) in pages.iter().enumerate() {
        let page = page_index + 1;
        for hit in hits(text, Some(page)) {
            let index = *indices.entry((hit.kind, hit.key.clone())).or_insert_with(|| {
                let index = ledger.len();
                ledger.push(Citation {
                    id: index + 1,
                    kind: hit.kind,
                    raw: hit.raw.to_owned(),
                    pages: Vec::new(),
                    occurrences: Vec::new(),
                    kanoon_url: kanoon_url(hit.raw),
                    key: hit.key,
                    legal: hit.legal,
                });
                index
            });
            let citation = &mut ledger[index];
            if citation.pages.last() != Some(&page) {
                citation.pages.push(page);
            }
            citation.occurrences.push(Occurrence {
                page,
                byte_start: hit.range.start,
                byte_end: hit.range.end,
            });
        }
    }
    ledger
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_has_expected_citations_and_page_offsets() {
        let pages = include_str!("../fixtures/mini_judgment.txt")
            .split("[[PAGE ")
            .skip(1)
            .map(|page| page.split_once("]]\n").unwrap().1)
            .collect::<Vec<_>>();
        let ledger = extract_ledger(&pages);
        for (raw, kind, expected_pages) in [
            ("AIR 2014 SC 2756", CitationKind::Reporter, &[2][..]),
            ("(2017) 8 SCC 746", CitationKind::Reporter, &[2, 3][..]),
            ("2025 INSC 741", CitationKind::Neutral, &[1][..]),
            ("Section 302 of the Indian Penal Code, 1860", CitationKind::Statute, &[2][..]),
            ("Article 21 of the Constitution", CitationKind::Article, &[2][..]),
            ("River School v. District Board", CitationKind::Party, &[1][..]),
        ] {
            let entry = ledger.iter().find(|entry| entry.raw == raw).unwrap_or_else(|| panic!("missing {raw}: {ledger:?}"));
            assert_eq!(entry.kind, kind);
            assert_eq!(entry.pages, expected_pages);
            let first = &entry.occurrences[0];
            assert_eq!(&pages[first.page - 1][first.byte_start..first.byte_end], raw);
        }
    }

    #[test]
    fn recognizes_reporter_and_statutory_variants() {
        let text = "AIR 1982 KARNATAKA 591; [2017] 10 SCR 1; 1978 SCR (2) 621; 2023 SCC OnLine US SC 123; \
                    JT 2018 (1) SC 1; 2018 (1) SCALE 12; MANU/SC/0123/2018; 2023INSC123; 2023 INSC 123; \
                    2024:DHC:123; 2024:CHC-AS:1; sections 4(2) and 5 of the Negotiable Instruments Act, 1881; \
                    Order XXXIX Rule 1 CPC; Writ Petition (Criminal) No. 76 of 2016";
        let ledger = extract_ledger(&[text]);
        assert_eq!(ledger.len(), 13, "{ledger:#?}");
        let neutral = ledger.iter().find(|citation| citation.raw == "2023INSC123").unwrap();
        assert_eq!(neutral.occurrences.len(), 2);
    }

    #[test]
    fn filters_later_party_names_unless_near_a_reporter() {
        let ledger = extract_ledger(&["", "", "Asha v. Neha. The court referred to Tara v. Hari, (2017) 8 SCC 746."]);
        assert!(ledger.iter().any(|citation| citation.raw == "Asha v. Neha"));
        let distant = format!("Asha v. Neha.{}. Tara v. Hari, (2017) 8 SCC 746.", " अ".repeat(101));
        let ledger = extract_ledger(&["", "", &distant]);
        assert_eq!(ledger.iter().filter(|citation| citation.kind == CitationKind::Party).count(), 1);
    }

    #[test]
    fn keeps_a_wrapped_party_with_initials_and_company_suffixes() {
        let ledger = extract_ledger(&["", "", "Counsel relied on Tara Sen v. A.B.\nRiver Works Pvt. Ltd. & Ors., (2017) 8 SCC 746."]);
        let party = ledger.iter().find(|citation| citation.kind == CitationKind::Party).unwrap();
        assert_eq!(party.key, "tara sen v a b river works pvt ltd ors");
    }
}
