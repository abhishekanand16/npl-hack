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
    /// An Act cited by name and year without a section.
    Act,
    Article,
    CourtRule,
    CaseNumber,
    Other,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Occurrence {
    pub page: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub context: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Citation {
    pub id: usize,
    pub kind: CitationKind,
    pub raw: String,
    pub pages: Vec<usize>,
    pub occurrences: Vec<Occurrence>,
    pub kanoon_url: String,
    /// The source text around the first occurrence, as evidence.
    pub context: String,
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
/// A named Act: starts with a capital, may omit the year ("the Evidence Act").
/// Lowercase joining words are allowed inside ("Insolvency and Bankruptcy Code").
const OTHER_ACT: &str = r"(?-i:\p{Lu})[\p{L}\p{M}'’.&/–-]*\s+(?:[\p{L}\p{M}(][\p{L}\p{M}'’.&/()–-]*\s+){0,14}(?-i:Act|Code)(?:\s*,?\s*[0-9]{4})?";
/// Heads that make "X Act" a back-reference rather than a name ("the said Act").
const GENERIC_ACT_HEADS: &[&str] = &[
    "this", "that", "said", "same", "principal", "parent", "present", "amending", "amended", "above", "former",
    "latter", "relevant", "new", "old", "central", "state", "repealed", "original", "earlier", "later", "special",
];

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
    // "Section 28 and Section 29", "ss. 21 and 23": the label may repeat between numbers.
    let repeat = r"(?:(?:sub-)?sections?\s+|ss?\.\s*|articles?\s+)?";
    format!(r"{label}(?P<numbers>{NUMBER}(?:\s*(?:,|and\b|or\b|to\b|&|[-–])\s*{repeat}{NUMBER}){{0,9}})")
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
        // Supplementary SCC volumes: (1991) Supp. 1 SCC 600, 1992 Supp (3) SCC 217
        (Reporter, r"(?i)(?:\(\s*[0-9]{4}\s*\)|\b[0-9]{4})\s*Supp(?:l)?\.?\s*\(?\s*[0-9]+\s*\)?\s*SCC\s+[0-9]+\b"),
        // [2019] 5 SCR 391, [1964] SCR 203, [1994] 5 Suppl. SCR 465, [1966] Suppl. SCR 230, [2023] 10 S.C.R. 1049,
        // [2012] (13) SCR 402, and the Digital SCR order [1963] Supp. 1 SCR 242, [2000] Supp. (4) SCR 248
        (Reporter, r"(?i)\[\s*(?P<scr_year>[0-9]{4})\s*\]\s*(?P<scr_suppl_first>Supp(?:l)?\.?\s*)?(?:\(?\s*(?P<scr_vol>[0-9]+)\s*\)?\s*)?(?P<scr_suppl>Supp(?:l)?\.?\s*)?S\.?\s?C\.?\s?R\.?\s+(?P<scr_page>[0-9]+)\b"),
        (Reporter, r"(?i)\b(?P<scr_year>[0-9]{4})\s+SCR\s*\(\s*(?P<scr_vol>[0-9]+)\s*\)\s*(?P<scr_page>[0-9]+)\b"),
        // 2003 (6) Suppl. SCR 541
        (Reporter, r"(?i)\b(?P<scr_year>[0-9]{4})\s*\(\s*(?P<scr_vol>[0-9]+)\s*\)\s*(?P<scr_suppl>Supp(?:l)?\.?\s*)?S\.?\s?C\.?\s?R\.?\s+(?P<scr_page>[0-9]+)\b"),
        (Reporter, r"(?i)\b[0-9]{4}\s+SCC\s+OnLine\s+[A-Z]{2,12}(?:[-\s]+[A-Z]{2,12}){0,2}\s+[0-9]+\b"),
        (Reporter, r"(?i)\bJT\s+[0-9]{4}\s*\(\s*[0-9]+\s*\)\s*[A-Z]{2,12}\s+[0-9]+\b"),
        // (2004) SCC OnLine Pat 1189
        (Reporter, r"(?i)\(\s*[0-9]{4}\s*\)\s*SCC\s+OnLine\s+[A-Z]{2,12}(?:[-\s]+[A-Z]{2,12}){0,2}\s+[0-9]+\b"),
        // Foreign and High Court reports. Case-sensitive, so "AC" or "US" never match ordinary words.
        // UK and Commonwealth neutral citations: [1999] UKHL 1, [2007] EWCA Civ 1148, [2020] UKSC 48
        (Reporter, r"\[(?:18|19|20)[0-9]{2}\]\s+(?:UKHL|UKSC|UKPC|EWCA\s+(?:Civ|Crim)|EWCA|EWHC|HCA|NZSC|SGCA)\s+[0-9]+\b"),
        // Law reports: [2002] 2 AC 357, (1960) 2 Q.B. 187, [2001] 1 WLR 700, [1968] 1 All ER 20, (1852) 3 HLC 759, (1994) 181 CLR 41
        (Reporter, r"(?:\[(?:18|19|20)[0-9]{2}\]|\((?:18|19|20)[0-9]{2}\))\s+(?:[0-9]{1,3}\s+)?(?:A\.?\s?C\.?|Q\.?\s?B\.?(?:\s?D\.?)?|K\.?\s?B\.?|Ch\.?(?:\s?D\.?)?|W\.?\s?L\.?\s?R\.?|All\s+E\.?\s?R\.?|Fam\.?|App\.?\s?Cas\.?|H\.?\s?L\.?\s?C(?:as)?\.?|HL\s+Cas\.?|C\.?\s?L\.?\s?R\.?|E\.?\s?R\.?|Lloyd['’]s\s+Rep\.?|I\.?\s?A\.?|Cr\.?\s?App\.?\s?R\.?)\s+[0-9]+\b"),
        // US reports: 482 US 483, 410 U.S. 113, 123 S. Ct. 456, 690 F.3d 12
        (Reporter, r"\b[0-9]{1,3}\s+(?:U\.\s?S\.|US|S\.\s?Ct\.|L\.\s?Ed\.(?:\s?2d)?|F\.\s?(?:2d|3d|4th)|F\.\s?Supp\.(?:\s?2d|\s?3d)?)\s+[0-9]+\b"),
        // Indian Law Reports and older High Court reports: ILR 37 Bom 415, I.L.R. (1990) 2 Del 1, (1901) 25 Bom 287
        (Reporter, r"\bI\.?\s?L\.?\s?R\.?\s+(?:\(\s*[0-9]{4}\s*\)\s+)?[0-9]{1,3}\s+(?:Bom|Cal|Mad|All|Pat|Del|Kar|Ker|Lah|Ran|Nag|Raj|MP|Ori|Cut|Gau|Punj|HP|AP)\.?\s+[0-9]+\b"),
        (Reporter, r"\((?:18|19|20)[0-9]{2}\)\s+[0-9]{1,3}\s+(?:Bom|Cal|Mad|All|Pat|Lah)\.?\s+[0-9]+\b"),
        // Indian journals: (1996) 2 ALT 526, (2009) 3 ALD 385, (1987) 1 APLJ 171, 1990 Cri LJ 1234
        (Reporter, r"\(\s*(?:19|20)[0-9]{2}\s*\)\s+[0-9]{1,3}\s+(?:ALT|ALD|APLJ|ALJ|AWC|BLJR|Bom\s?LR|Bom\s?CR|CTC|DLT|KLT|Kar\s?LJ|KLJ|MLJ|MPLJ|PLR|RLW|LLJ|LW|Gau\s?LT|GLT|OLR|PLJR|CLT|GLR|GLH|Mah\s?LJ|Cri\s?LJ)\.?\s+[0-9]+\b"),
        (Reporter, r"\b(?:19|20)[0-9]{2}\s+(?:Cri\.?\s?L\.?\s?J\.?|Cr\.?\s?L\.?\s?J\.?|L\.?\s?L\.?\s?J\.?|Lab\.?\s?I\.?\s?C\.?)\s+[0-9]+\b"),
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
    let abbreviation = r"(?i:(?:Ltd|Pvt|Co|Anr|Ors|Inc|Dr|Mr|Ms|Smt|Md|Mohd|Shri|Sri|Govt|Corpn|Bros|Assn|Nos?|Jt|Addl|Spl|St)\.|M/s)";
    // Initials may be spaced: "R. K. Zalpuri", "P. S. Sadasivaswamy".
    let token = format!(r"(?:{abbreviation}|(?:\p{{Lu}}\.\s?){{1,5}}(?:\s*{name})?|{name})");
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

/// A named Act or Code: "Consumer Protection Act", "The Consumer Protection (Amendment) Act",
/// "Insolvency and Bankruptcy Code". Case-sensitive so that every main word is capitalised.
const ACT_NAME: &str = r"(?P<act>\p{Lu}[\p{L}\p{M}'’.&-]*(?:\s+(?:(?:of|and|for|the|in|on|to|&)\s+)*\(?\p{Lu}[\p{L}\p{M}'’.&-]*\)?){0,9}\s+(?:Act|Code|Sanhita|Adhiniyam))";
const ACT_YEAR: &str = r"(?P<act_year>(?:18|19|20)[0-9]{2})\b";

/// An Act named with its year, cited on its own: "the Chit Funds Act 1982".
static NAMED_ACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"\b{ACT_NAME}\s*,?\s*{ACT_YEAR}")).unwrap());

/// A short form defined for an Act: "Consumer Protection Act, 1986 (for short, ‘the Act 1986’)",
/// "Negotiable Instruments Act, 1881 (hereinafter “the Act”)", "(‘Partnership Act’ for short)".
static DEFINITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"\b{ACT_NAME}(?:\s*,?\s*{ACT_YEAR})?\s*\(\s*(?i:(?:for\s+short|in\s+short|hereinafter(?:\s+referred\s+to)?(?:\s+as)?|referred\s+to\s+as)\s*[,:]?\s*)?["“'‘](?P<alias>[^"”'’\n]{{1,40}})["”'’]"#
    ))
    .unwrap()
});

/// Words that open a sentence before a case name rather than belong to it:
/// "Relying on Ibrat Faizan v. …", "In State of Punjab v. …", "See, Abdulla Kabir v. …".
static LEADING_CUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:In|See|Also|Cf|Vide|Relying|Reliance|Placing|Following|Referring|Citing|Thus|Hence|Therefore|And|But|Further|Similarly|Likewise|Recently|Again|Earlier|Then|While|Where|When|As|Moreover|However|Learned|Counsel)\b[,\p{Zs}\t]*(?:(?:on|upon|to|in|of|reliance|placed|also)\b[\p{Zs}\t]*)*)+|^(?:\p{Lu}[\p{L}.’']*[\p{Zs}\t]+){1,3}in[\p{Zs}\t]+").unwrap()
});
/// Text just before a case name that marks it as a cited precedent.
static CITING_CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\bin|\bsee|relied\s+(?:up)?on|reliance\s+(?:up)?on|following|followed|referred\s+to|decision\s+(?:of|in)|judgment\s+(?:of|in)|case\s+of|cited|vide|cf\.?)\s*,?\s*(?:the\s+(?:case|decision|judgment)\s+(?:of|in)\s+)?$").unwrap()
});
static SUPRA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*,?\s*\(\s*supra\s*\)").unwrap());
/// Junk that ends the second party: a reporter abbreviation ("… Badri Das AIR"), a
/// footnote number fused to the last word and anything after it ("… Others34 It"),
/// or a possessive ("… Govt. of Karnataka’s").
static TRAILING_JUNK: LazyLock<Regex> = LazyLock::new(|| {
    // The footnote alternative needs a lowercase letter before the digits, so "3M India" is kept.
    Regex::new(r"(?:[\p{Zs}\t]+(?P<reporter>(?:AIR|SCC|SCR|JT|SCALE|MANU|INSC|I\.?L\.?R\.?))|\p{Ll}(?P<footnote>[0-9]{1,3}(?:[\p{Zs}\t\p{L}].*)?)|(?P<possessive>[’']s))$").unwrap()
});
/// Text before an Act's name that is not part of it: "XVI. ", "Chapter XI of the ",
/// "In the ", "Court. The ", "List of Acts ", "Partnership Act and the ".
static ACT_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    // ")" is not a sentence break: "Scheduled Tribes (Prevention of Atrocities) Act" keeps its name.
    Regex::new(r"^(?:.*[.;:]\s+|.*\b(?:Act|Code|CPC|IPC|Cr\.?\s?P\.?\s?C\.?|BNSS|BNS|BSA|IBC|Constitution)\s+(?:and|or|&)\s+)?(?:the\s+)?(?:(?:(?:PART|Part|CHAPTER|Chapter|SCHEDULE|Schedule)\s+[0-9IVXLCDM]+[A-Z]?\.?\s+(?:of\s+)?|[IVXLCDM]+\.\s+|(?:Under|In|To|Of|By|As|Both|Either|Neither|Since|While|Whereas|Further|Thus|Hence|Also|And|But|Unlike|Like|List\s+of\s+Acts|Ordinance\s+to)\s+)(?:the\s+)?)*").unwrap()
});
static YEAR_REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:act\s*(?:of\s*)?,?\s*(?P<y1>(?:18|19|20)[0-9]{2})|(?P<y2>(?:18|19|20)[0-9]{2})\s+act)$").unwrap());

fn strip_the(text: &str) -> &str {
    let trimmed = text.trim();
    ["the ", "The ", "THE "].iter().find_map(|prefix| trimmed.strip_prefix(prefix)).unwrap_or(trimmed).trim()
}

fn act_key(name: &str) -> String {
    law_key(strip_the(name))
}

/// Short forms and dated Acts a judgment defines, used to resolve
/// "Section 23 of the Act 1986" or "Section 58 of the 2019 Act" to the full Act.
#[derive(Clone, Debug, Default)]
pub(crate) struct Aliases {
    /// Normalised short form (without a leading "the") -> unambiguous law key.
    names: HashMap<String, Option<String>>,
    /// Year -> the only Act named with that year, or None when two Acts share it.
    years: HashMap<String, Option<String>>,
    /// Matches a numbered section followed by one of this document's short forms.
    pattern: Option<Regex>,
}

fn record_alias(aliases: &mut HashMap<String, Option<String>>, label: String, law: String) {
    aliases.entry(label)
        .and_modify(|existing| {
            if existing.as_deref() != Some(law.as_str()) {
                *existing = None;
            }
        })
        .or_insert(Some(law));
}

impl Aliases {
    pub(crate) fn from_pages(pages: &[&str]) -> Self {
        let mut aliases = Self::default();
        for text in pages {
            for capture in NAMED_ACT.captures_iter(text) {
                let key = act_key(capture.get(0).unwrap().as_str());
                record_alias(&mut aliases.years, capture["act_year"].to_owned(), key);
            }
            for capture in DEFINITION.captures_iter(text) {
                let act = match capture.name("act_year") {
                    Some(year) => format!("{} {}", &capture["act"], year.as_str()),
                    None => capture["act"].to_owned(),
                };
                let alias = normalize(strip_the(&capture["alias"]));
                if !alias.is_empty() {
                    record_alias(&mut aliases.names, alias, act_key(&act));
                }
            }
        }
        let mut names: Vec<_> = aliases.names.keys().cloned().collect();
        // Longest first, so "act 1986" wins over "act".
        names.sort_unstable_by_key(|name| std::cmp::Reverse(name.len()));
        let mut alternatives: Vec<String> = names
            .iter()
            .map(|name| name.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"[\s,.'’]+"))
            .collect();
        alternatives.push(r"act\s*(?:of\s*)?,?\s*(?:18|19|20)[0-9]{2}|(?:18|19|20)[0-9]{2}\s+act".to_owned());
        let sections = numbered_pattern(SECTION);
        aliases.pattern = Regex::new(&format!(
            r"(?i){sections}\s+(?:of\s+)?(?:the\s+)?(?:said\s+)?(?P<alias>{})\b",
            alternatives.join("|")
        ))
        .ok();
        aliases
    }

    /// The full law key for a short form or a dated back-reference, if this document defines one.
    pub(crate) fn resolve(&self, reference: &str) -> Option<String> {
        let reference = strip_the(reference);
        let reference = reference.strip_prefix("said ").unwrap_or(reference);
        if let Some(key) = self.names.get(&normalize(reference)) {
            return key.clone();
        }
        let capture = YEAR_REFERENCE.captures(reference.trim())?;
        let year = capture.name("y1").or_else(|| capture.name("y2"))?.as_str();
        self.years.get(year).cloned().flatten()
    }
}

/// A statute name the patterns captured is usable as a law only if it reads like a title.
fn plausible_act(raw_law: &str) -> bool {
    let words: Vec<&str> = raw_law.split_whitespace().collect();
    let Some(first) = words.first() else { return false };
    let head = first.trim_matches(|character: char| !character.is_alphanumeric()).to_lowercase();
    let dated = words.last().is_some_and(|word| word.trim_matches(',').bytes().all(|byte| byte.is_ascii_digit()));
    if GENERIC_ACT_HEADS.contains(&head.as_str()) && !dated {
        return false;
    }
    words.iter().all(|word| {
        let bare = word.trim_matches(|character: char| matches!(character, ',' | '(' | ')'));
        bare.is_empty()
            || bare.starts_with(char::is_uppercase)
            || bare.bytes().all(|byte| byte.is_ascii_digit())
            || matches!(bare, "of" | "and" | "for" | "the" | "in" | "on" | "to" | "&")
    })
}

fn legal_key(legal: &LegalReference) -> String {
    format!("{} {}", legal.numbers.join(" / "), legal.law)
}

// `source_page` applies the source-only precision rule for party names. Every
// party-shaped hit in generated prose is checked, regardless of its position.
pub(crate) fn hits<'a>(text: &'a str, source_page: Option<usize>, aliases: &Aliases) -> Vec<Hit<'a>> {
    let mut hits = Vec::new();
    for (kind, pattern) in PATTERNS.iter() {
        for capture in pattern.captures_iter(text) {
            let span = capture.get(0).unwrap();
            let raw = span.as_str();
            let legal = match capture.name("law") {
                Some(law) if capture.name("numbers").is_some() => {
                    let known = LAWS.iter().any(|candidate| candidate.matches(&normalize(law.as_str())));
                    let resolved = aliases.resolve(law.as_str());
                    if resolved.is_none() && !known && !plausible_act(law.as_str()) {
                        continue;
                    }
                    Some(LegalReference {
                        numbers: numbers(&capture["numbers"]),
                        law: resolved.unwrap_or_else(|| act_key(law.as_str())),
                    })
                }
                _ => None,
            };
            if source_page.is_some() && legal.is_some() && raw.chars().take(501).count() > 500 {
                continue;
            }
            let key = if let Some(legal) = &legal {
                legal_key(legal)
            } else if capture.name("year").is_some() {
                format!("{} insc {}", &capture["year"], &capture["identifier"])
            } else if capture.name("scr_year").is_some() {
                let mut parts = vec![&capture["scr_year"]];
                parts.extend(capture.name("scr_vol").map(|volume| volume.as_str()));
                // One key for both orders, so "[1963] Supp. 1 SCR 242" equals "[1963] 1 Suppl. SCR 242".
                parts.extend(capture.name("scr_suppl").or_else(|| capture.name("scr_suppl_first")).map(|_| "suppl"));
                parts.extend(["scr", &capture["scr_page"]]);
                parts.join(" ")
            } else if *kind == CitationKind::CourtRule {
                format!("order {} rule {} {}", normalize(&capture["order"]), normalize(&capture["rule"]), law_key(&capture["law"]))
            } else {
                normalize(raw)
            };
            hits.push(Hit { kind: *kind, raw, key, range: span.range(), legal });
        }
    }

    // Sections cited through a defined short form or a dated back-reference.
    if let Some(pattern) = &aliases.pattern {
        for capture in pattern.captures_iter(text) {
            let span = capture.get(0).unwrap();
            if hits.iter().any(|hit| hit.legal.is_some() && hit.range.start == span.start()) {
                continue;
            }
            let Some(law) = aliases.resolve(&capture["alias"]) else { continue };
            let legal = LegalReference { numbers: numbers(&capture["numbers"]), law };
            hits.push(Hit { kind: CitationKind::Statute, raw: span.as_str(), key: legal_key(&legal), range: span.range(), legal: Some(legal) });
        }
    }

    // Acts cited by name and year without a section.
    for capture in NAMED_ACT.captures_iter(text) {
        let span = capture.get(0).unwrap();
        let prefix = ACT_PREFIX.find(span.as_str()).map_or(0, |prefix| prefix.end());
        let act = &capture["act"][prefix.min(capture["act"].len())..];
        let balanced = act.matches('(').count() == act.matches(')').count();
        let named = act.split_whitespace().count() >= 2;
        if prefix >= capture["act"].len() || !balanced || !named || !act.starts_with(char::is_uppercase) || !plausible_act(act) {
            continue;
        }
        let range = span.start() + prefix..span.end();
        let raw = &text[range.clone()];
        hits.push(Hit { kind: CitationKind::Act, raw, key: act_key(raw), range, legal: None });
    }

    let mut reported_cases: Vec<_> = hits
        .iter()
        .filter(|hit| matches!(hit.kind, CitationKind::Reporter | CitationKind::Neutral | CitationKind::Manu))
        .map(|hit| hit.range.clone())
        .collect();
    reported_cases.sort_unstable_by_key(|span| span.start);
    for capture in PARTY.captures_iter(text) {
        let span = capture.get(0).unwrap();
        let left = capture.name("left").unwrap();
        let right = capture.name("right").unwrap();
        // Drop sentence openers absorbed into the first party, and a reporter
        // abbreviation absorbed into the second.
        let cue = LEADING_CUE.find(left.as_str()).map_or(0, |cue| cue.end());
        if cue >= left.as_str().len() {
            continue;
        }
        let trailing = TRAILING_JUNK.captures(right.as_str()).map_or(0, |junk| {
            let reporter = junk.name("reporter").map(|_| junk.get(0).unwrap().len());
            reporter.or_else(|| junk.name("footnote").or_else(|| junk.name("possessive")).map(|found| found.len())).unwrap_or(0)
        });
        if trailing >= right.as_str().len() {
            continue;
        }
        let range = span.start() + cue..span.end() - trailing;
        let (left_name, right_name) = (&left.as_str()[cue..], &right.as_str()[..right.as_str().len() - trailing]);
        // "B. V. NAGARATHNA": a "V." after a bare initial is a middle initial, not "versus".
        let last_left = left_name.split_whitespace().next_back().unwrap_or("");
        if last_left.len() == 2 && last_left.ends_with('.') && last_left.starts_with(char::is_uppercase) {
            continue;
        }
        let mut before = span.start().saturating_sub(40);
        while !text.is_char_boundary(before) {
            before += 1;
        }
        let cited = cue > 0 || CITING_CONTEXT.is_match(&text[before..span.start()]) || SUPRA.is_match(&text[range.end..]);
        if source_page.is_none_or(|page| page <= 2) || cited || close_to_reported_case(text, &range, &reported_cases) {
            hits.push(Hit {
                kind: CitationKind::Party,
                raw: &text[range.clone()],
                key: format!("{} v {}", normalize(left_name), normalize(right_name)),
                range,
                legal: None,
            });
        }
    }
    hits.sort_unstable_by_key(|hit| (hit.range.start, hit.range.end));
    hits
}

/// Up to `CONTEXT_CHARS` characters either side of a citation, cut at word boundaries.
const CONTEXT_CHARS: usize = 160;

pub(crate) fn context(text: &str, range: &Range<usize>) -> String {
    let before = &text[..range.start];
    let start = before.char_indices().rev().nth(CONTEXT_CHARS).map_or(0, |(index, _)| {
        before[index..].find(char::is_whitespace).map_or(index, |space| index + space + 1)
    });
    let after = &text[range.end..];
    let end = after.char_indices().nth(CONTEXT_CHARS).map_or(text.len(), |(index, _)| {
        range.end + after[..index].rfind(char::is_whitespace).unwrap_or(index)
    });
    let mut snippet = text[start..end].split_whitespace().collect::<Vec<_>>().join(" ");
    if start > 0 {
        snippet.insert_str(0, "… ");
    }
    if end < text.len() {
        snippet.push_str(" …");
    }
    snippet
}

pub(crate) fn kanoon_url(citation: &str) -> String {
    let query = citation.split_whitespace().collect::<Vec<_>>().join(" ");
    let params = form_urlencoded::Serializer::new(String::new())
        .append_pair("formInput", &query)
        .finish();
    format!("https://indiankanoon.org/search/?{params}")
}

pub(crate) fn extract_ledger(pages: &[&str]) -> Vec<Citation> {
    extract_ledger_with(pages, &Aliases::from_pages(pages))
}

/// Extracts a ledger using short forms defined elsewhere, e.g. the whole
/// judgment's aliases when only a few retrieved passages are scanned.
pub(crate) fn extract_ledger_with(pages: &[&str], aliases: &Aliases) -> Vec<Citation> {
    extract_ledger_segments(pages, aliases, true)
}

pub(crate) fn extract_passage_ledger(passages: &[&str], aliases: &Aliases) -> Vec<Citation> {
    extract_ledger_segments(passages, aliases, false)
}

fn extract_ledger_segments(pages: &[&str], aliases: &Aliases, join_pages: bool) -> Vec<Citation> {
    let mut ledger: Vec<Citation> = Vec::new();
    let mut indices = HashMap::new();
    let mut record = |hit: Hit<'_>, page: usize, occurrence: Range<usize>, snippet: String| {
        let index = *indices.entry((hit.kind, hit.key.clone())).or_insert_with(|| {
            let index = ledger.len();
            ledger.push(Citation {
                id: index + 1,
                kind: hit.kind,
                raw: hit.raw.to_owned(),
                pages: Vec::new(),
                occurrences: Vec::new(),
                kanoon_url: kanoon_url(hit.raw),
                context: snippet.clone(),
                key: hit.key,
                legal: hit.legal,
            });
            index
        });
        let citation = &mut ledger[index];
        if citation.pages.last() != Some(&page) {
            citation.pages.push(page);
        }
        citation.occurrences.push(Occurrence { page, byte_start: occurrence.start, byte_end: occurrence.end, context: snippet });
    };
    for (page_index, text) in pages.iter().enumerate() {
        let page = page_index + 1;
        for hit in hits(text, Some(page), aliases) {
            let snippet = context(text, &hit.range);
            let occurrence = hit.range.clone();
            record(hit, page, occurrence, snippet);
        }
        if !join_pages {
            continue;
        }
        // A citation split by the page break ("[2015]" ends one page, "15 SCR 287" starts the
        // next) is found by scanning the join; it is recorded on the page where it starts.
        let Some(next) = pages.get(page_index + 1) else { continue };
        let tail_start = text.char_indices().rev().nth(JUNCTION_CHARS - 1).map_or(0, |(index, _)| index);
        let head_end = next.char_indices().nth(JUNCTION_CHARS).map_or(next.len(), |(index, _)| index);
        let joined = format!("{} {}", &text[tail_start..], &next[..head_end]);
        let junction = text.len() - tail_start;
        for hit in hits(&joined, Some(page), aliases) {
            let clipped_start = hit.range.start == 0
                && text[..tail_start].ends_with(char::is_alphanumeric)
                && joined.starts_with(char::is_alphanumeric);
            let clipped_end = hit.range.end == joined.len()
                && next[head_end..].starts_with(char::is_alphanumeric)
                && joined.ends_with(char::is_alphanumeric);
            if matches!(hit.kind, CitationKind::Reporter | CitationKind::Neutral | CitationKind::Manu)
                && hit.range.start < junction && hit.range.end > junction + 1
                && !clipped_start && !clipped_end
            {
                let snippet = context(&joined, &hit.range);
                let occurrence = tail_start + hit.range.start..text.len();
                record(hit, page, occurrence, snippet);
            }
        }
    }
    ledger
}

/// Characters taken from each side of a page break when looking for a split citation.
const JUNCTION_CHARS: usize = 120;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_a_short_form_unresolved_when_multiple_acts_define_it() {
        let pages = [
            "Consumer Protection Act, 1986 (for short, ‘the Act’).",
            "Chit Funds Act, 1982 (for short, ‘the Act’).",
            "The appeal invokes Section 23 of the Act.",
        ];
        let aliases = Aliases::from_pages(&pages);
        assert_eq!(aliases.resolve("the Act"), None);
        assert_eq!(aliases.resolve("the Act 1986"), Some("consumer protection act 1986".to_owned()));
        assert!(extract_ledger(&pages).iter().all(|citation| citation.kind != CitationKind::Statute));
    }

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
        // 13 citations plus the Act itself, now listed as an Act citation.
        assert_eq!(ledger.len(), 14, "{ledger:#?}");
        assert!(ledger.iter().any(|citation| citation.kind == CitationKind::Act && citation.raw == "Negotiable Instruments Act, 1881"));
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

    fn raws(ledger: &[Citation], kind: CitationKind) -> Vec<&str> {
        ledger.iter().filter(|citation| citation.kind == kind).map(|citation| citation.raw.as_str()).collect()
    }

    #[test]
    fn recognizes_scr_citations_without_volume_or_in_supplementary_volumes() {
        let ledger = extract_ledger(&["AIR 1963 SC 1558 : [1964] SCR 203; [1994] 5 Suppl. SCR 465; [1966] Suppl. SCR 230; [2023] 10 S.C.R. 1049; [2012] (13) SCR 402; [1963] Supp. 1 SCR 242; [2000] Supp. (4) SCR 248; (1991) Supp. 1 SCC 600; 1992 Supp (3) SCC 217; 2003 (6) Suppl. SCR 541"]);
        let keys: Vec<_> = ledger.iter().filter(|citation| citation.kind == CitationKind::Reporter).map(|citation| citation.key.as_str()).collect();
        assert_eq!(keys, ["air 1963 sc 1558", "1964 scr 203", "1994 5 suppl scr 465", "1966 suppl scr 230", "2023 10 scr 1049", "2012 13 scr 402", "1963 1 suppl scr 242", "2000 4 suppl scr 248", "1991 supp 1 scc 600", "1992 supp 3 scc 217", "2003 6 suppl scr 541"]);
    }

    #[test]
    fn resolves_defined_short_forms_and_dated_back_references() {
        let pages = [
            "This appeal arises under the Consumer Protection Act, 1986 (for short, ‘the Act 1986’) and the Negotiable Instruments Act, 1881 (hereinafter “NI Act”).",
            "As per Section 23 of the Act 1986, an appeal lies. Section 2(1)(d) of the Act of 1986 defines a consumer. Section 138 of the NI Act applies. Section 9 of the Act is ambiguous.",
        ];
        let ledger = extract_ledger(&pages);
        let statutes: Vec<_> = ledger.iter().filter(|citation| citation.kind == CitationKind::Statute).map(|citation| citation.key.as_str()).collect();
        assert_eq!(statutes, ["23 consumer protection act 1986", "2 1 d consumer protection act 1986", "138 negotiable instruments act 1881"]);
        assert_eq!(raws(&ledger, CitationKind::Act), ["Consumer Protection Act, 1986", "Negotiable Instruments Act, 1881"]);
    }

    #[test]
    fn finds_acts_named_without_a_year_and_repeated_section_labels() {
        let ledger = extract_ledger(&["The foreman acts under Section 28 and Section 29 of the Chit Fund Act. Section 101 and 102 of the Evidence Act apply. Section 4 of the said Act does not."]);
        let statutes: Vec<_> = ledger.iter().filter(|citation| citation.kind == CitationKind::Statute).map(|citation| citation.key.as_str()).collect();
        assert_eq!(statutes, ["28 / 29 chit fund act", "101 / 102 evidence act"]);
    }

    #[test]
    fn trims_act_names_to_the_title() {
        let ledger = extract_ledger(&["XVI. Model Prisons Act, 2023 and Chapter XI of the Indian Contract Act, 1872. Partnership Act and the Limited Liability Partnership Act, 2008. In the Finance Act, 2017. Scheduled Castes and Scheduled Tribes (Prevention of Atrocities) Act, 1989. Section 15 CPC and the Provincial Small Cause Courts Act, 1887 apply."]);
        assert_eq!(raws(&ledger, CitationKind::Act), [
            "Model Prisons Act, 2023", "Indian Contract Act, 1872", "Limited Liability Partnership Act, 2008", "Finance Act, 2017",
            "Scheduled Castes and Scheduled Tribes (Prevention of Atrocities) Act, 1989", "Provincial Small Cause Courts Act, 1887",
        ]);
    }

    #[test]
    fn recognizes_foreign_high_court_and_journal_reports() {
        let text = "[1999] UKHL 1; [2007] EWCA Civ 1148; [2002] 2 AC 357; (1960) 2 Q.B. 187; [2001] 1 WLR 700; [1968] 1 All ER 20;                     (1852) 3 HLC 759; (1994) 181 CLR 41; 482 US 483; ILR 37 Bom 415; (1901) 25 Bom 287; (1996) 2 ALT 526;                     (1987) 1 APLJ 171; 1990 Cri LJ 1234; (2004) SCC OnLine Pat 1189";
        let ledger = extract_ledger(&[text]);
        assert_eq!(raws(&ledger, CitationKind::Reporter).len(), 15, "{:#?}", raws(&ledger, CitationKind::Reporter));
        let prose = extract_ledger(&["The AC 12 unit and US 3 team met in 2019 at All 5 venues."]);
        assert!(raws(&prose, CitationKind::Reporter).is_empty(), "{:#?}", raws(&prose, CitationKind::Reporter));
        let malformed = extract_ledger(&["[2002) 2 AC 357; (1994] 181 CLR 41"]);
        assert!(raws(&malformed, CitationKind::Reporter).is_empty());
    }

    #[test]
    fn finds_a_citation_split_across_a_page_break() {
        let first = format!("{} The Court relied on Chloro Controls v. Severn Trent Water, [2012]", "Filler text. ".repeat(20));
        let second = format!("9 SCR 573, on the point of joinder. {}", "More filler. ".repeat(20));
        let ledger = extract_ledger(&[first.as_str(), second.as_str()]);
        let split = ledger.iter().find(|citation| citation.kind == CitationKind::Reporter).expect("split citation");
        assert_eq!(split.key, "2012 9 scr 573");
        assert_eq!(split.pages, [1]);
        assert!(split.context.contains("joinder"));
        assert_eq!(ledger.iter().filter(|citation| citation.kind == CitationKind::Reporter).count(), 1);
        let separate = extract_passage_ledger(&[&first, &second], &Aliases::default());
        assert!(raws(&separate, CitationKind::Reporter).is_empty());
    }

    #[test]
    fn does_not_join_unrelated_statutes_or_clip_a_reporter_at_the_scan_limit() {
        let ledger = extract_ledger(&["The affidavit was filed under Section 23", "Consumer Protection Act, 1986"]);
        assert!(raws(&ledger, CitationKind::Statute).is_empty());

        let head = format!("{}9 SCR 287", " ".repeat(JUNCTION_CHARS - "9 SCR 28".len()));
        let ledger = extract_ledger(&["The court relied on [2012]", &head]);
        assert!(raws(&ledger, CitationKind::Reporter).is_empty());
    }

    #[test]
    fn middle_initial_v_is_not_versus() {
        let ledger = extract_ledger(&["[VIKRAM NATH AND B. V. NAGARATHNA, JJ.] The appeal arises from Tara Sen v. Town Board."]);
        assert_eq!(raws(&ledger, CitationKind::Party), ["Tara Sen v. Town Board"]);
    }

    #[test]
    fn trims_case_names_and_keeps_distant_cited_cases() {
        let far = "x ".repeat(150);
        let text = format!(
            "{far}Relying on Ibrat Faizan v. Omaxe Buildhome Private Limited, the Court ruled. {far}In State of Jammu & Kashmir vs. R. K. Zalpuri and others the point arose. \
             {far}The Constitution Bench in Rojer Mathew v. South Indian Bank Limited held so. {far}see Lilavathi v. Kiritlal (supra). \
             {far}In Hari Narain v. Badri Das AIR 1963 SC 1558 it was held. {far}State of Kerala v. N.M. Thomas30 was cited. {far}Appellant v. Respondent is a heading."
        );
        let ledger = extract_ledger(&["", "", &text]);
        assert_eq!(raws(&ledger, CitationKind::Party), [
            "Ibrat Faizan v. Omaxe Buildhome Private Limited",
            "State of Jammu & Kashmir vs. R. K. Zalpuri",
            "Rojer Mathew v. South Indian Bank Limited",
            "Lilavathi v. Kiritlal",
            "Hari Narain v. Badri Das",
        ]);
    }

    /// The Supreme Court Reports "Case Law Reference" table lists every precedent the editors
    /// found in the judgment; the ledger must contain all of them.
    #[test]
    fn finds_every_scr_case_law_reference_in_real_judgments() {
        for (file, expected) in [
            ("scr-2023-10-1049-1082.pdf", &[
                "[1989] 1 SCR 396", "[1975] 2 SCR 356", "[2007] 3 SCR 711", "[2013] 9 SCR 609", "[2014] 1 SCR 987", "[2015] 12 SCR 285",
                "[2018] 3 SCR 640", "[2019] 5 SCR 391", "[2020] 2 SCR 597", "(2022) 2 SCC 25", "(2021) 13 SCC 543", "[2011] 7 SCR 611",
                "[1964] SCR 203", "[1991] 2 SCR 563", "[2009] 16 SCR 111", "[2013] 6 SCR 496", "[2019] 15 SCR 1", "[1994] 5 Suppl. SCR 465",
                "[2008] 10 SCR 454", "[1995] 3 SCR 964",
            ][..]),
            ("scr-2023-10-1155-1173.pdf", &["[1965] SCR 366"][..]),
        ] {
            let bytes = std::fs::read(format!("{}/fixtures/test-pdfs/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let pages = crate::extract::extract_pages(file, &bytes).unwrap();
            let texts: Vec<_> = pages.iter().map(String::as_str).collect();
            let ledger = extract_ledger(&texts);
            let keys: Vec<_> = ledger.iter().map(|citation| normalize(&citation.raw)).collect();
            for citation in expected {
                assert!(keys.contains(&normalize(citation)), "{file}: missing {citation}");
            }
        }
    }
}
