//! Offline evaluation: `nyayabrief eval <folder of judgment PDFs> [report.json]`.
//!
//! Runs the same extraction and verification code the server uses, with no model calls:
//!
//! 1. **Reference tables.** Supreme Court Reports (SCR) judgments end their headnote with a
//!    "Case Law Reference" table listing every precedent the editors found. We measure
//!    *format coverage* (how many table rows the ledger parses) and *body recall* (how many
//!    table precedents the ledger also finds in the rest of the judgment, with the table
//!    blanked out so it cannot count).
//! 2. **Precision sample.** A deterministic sample of ledger entries with their context, for
//!    labelling by hand.
//! 3. **Planted citations.** Real citations from each judgment must verify; fabricated
//!    reporters, landmark cases the judgment never cites, wrong section numbers and wrong
//!    Act years must be flagged as invented; one-digit typos of real reporters should need
//!    review. A planted citation the patterns do not recognise at all is "missed".

use crate::{
    citations::{Aliases, CitationKind, contains_normalized, extract_ledger, hits, normalize},
    extract::extract_pages,
    session::Judgment,
};
use regex::Regex;
use serde::Serialize;
use std::{collections::{BTreeMap, HashSet}, error::Error, fs, ops::Range, path::Path, sync::LazyLock};

/// "Case Law Reference" in older SCR volumes, "Case Law Cited" in the Digital SCR format.
static TABLE_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bcase\s+law\s+(?:reference|cited)\b").unwrap());
/// The table ends where the jurisdiction line ("CIVIL APPELLATE JURISDICTION", "INHERENT
/// JURISDICTION") or the Digital SCR "List of Acts" begins.
static TABLE_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:[A-Z]{4,}\s+){1,2}JURISDICTION\b|(?i:list\s+of\s+acts)").unwrap());
/// Anything that starts like a reporter or neutral citation, independent of the ledger's
/// patterns, to measure how many the patterns parse.
static CITATION_LIKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\[(]\s*(?:18|19|20)[0-9]{2}\s*[\])]|\b(?:18|19|20)[0-9]{2}\s+(?:INSC|SCC\s+OnLine|Supp)\b|\bAIR\s+(?:18|19|20)[0-9]{2}\b").unwrap()
});
static FIRST_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+").unwrap());
static ACT_YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(1[89][0-9]{2}|20[0-9]{2})\s*$").unwrap());

/// Landmark judgments with their reporter citation, planted only into judgments that never mention them.
const LANDMARKS: &[(&str, &str)] = &[
    ("Kesavananda Bharati v. State of Kerala", "(1973) 4 SCC 225"),
    ("Maneka Gandhi v. Union of India", "(1978) 1 SCC 248"),
    ("Vishaka v. State of Rajasthan", "(1997) 6 SCC 241"),
    ("Indra Sawhney v. Union of India", "1992 Supp (3) SCC 217"),
    ("S.R. Bommai v. Union of India", "(1994) 3 SCC 1"),
    ("Minerva Mills Ltd. v. Union of India", "(1980) 3 SCC 625"),
    ("Navtej Singh Johar v. Union of India", "(2018) 10 SCC 1"),
    ("Shreya Singhal v. Union of India", "(2015) 5 SCC 1"),
];

#[derive(Default, Serialize)]
struct TableScore {
    /// Citation-like strings in the table (independent count).
    citation_like: usize,
    /// Of those, citations the ledger patterns parse.
    parsed: usize,
    /// Precedents (one or more parallel citations joined by ":") in the table.
    cases: usize,
    /// Precedents whose citation also appears outside the table, so a string can be found.
    findable: usize,
    /// Of those, precedents the ledger finds outside the table under any of their citations.
    found_in_body: usize,
    missed_in_body: Vec<String>,
    /// Precedents cited only in the table (the body names them without a citation).
    table_only: Vec<String>,
}

#[derive(Default, Serialize, Clone, Copy)]
struct Outcome {
    verified: usize,
    review: usize,
    invented: usize,
    missed: usize,
}

impl Outcome {
    fn total(self) -> usize {
        self.verified + self.review + self.invented + self.missed
    }
    fn add(&mut self, other: Outcome) {
        self.verified += other.verified;
        self.review += other.review;
        self.invented += other.invented;
        self.missed += other.missed;
    }
}

#[derive(Serialize)]
struct SampleEntry {
    judgment: String,
    kind: CitationKind,
    raw: String,
    context: String,
}

#[derive(Default, Serialize)]
struct Report {
    judgments: usize,
    pages: usize,
    ledger_entries: usize,
    tables: BTreeMap<String, TableScore>,
    planted: BTreeMap<&'static str, Outcome>,
    planted_examples: Vec<(String, &'static str, String)>,
    unexpected: Vec<(String, &'static str, String)>,
    precision_sample: Vec<SampleEntry>,
}

/// Finds the "Case Law Reference" table: its byte range on each page it spans.
fn table_ranges(pages: &[String]) -> Vec<(usize, Range<usize>)> {
    let Some((first, start)) = pages.iter().enumerate().find_map(|(index, text)| TABLE_START.find(text).map(|found| (index, found.start()))) else {
        return Vec::new();
    };
    let mut ranges = Vec::new();
    for (index, text) in pages.iter().enumerate().skip(first).take(4) {
        let from = if index == first { start } else { 0 };
        match TABLE_END.find(&text[from..]) {
            Some(end) => {
                ranges.push((index, from..from + end.start()));
                return ranges;
            }
            None => ranges.push((index, from..text.len())),
        }
    }
    // A prose mention of "case law cited" is not a reference table. Never
    // remove pages from the body unless a closing heading confirms the table.
    Vec::new()
}

fn blank(text: &str, range: &Range<usize>) -> String {
    let mut output = text[..range.start].to_owned();
    output.extend(text[range.clone()].chars().map(|character| if character == '\n' { '\n' } else { ' ' }));
    output.push_str(&text[range.end..]);
    output
}

/// The judgment's own SCR citation from a file name such as `2024_11_2173_2328_EN`
/// (year, volume, first page, last page). Table entries citing pages of this same
/// judgment are cross-references, not precedents.
fn own_pages(name: &str) -> Option<(String, String, u32, u32)> {
    let parts: Vec<&str> = name.split('_').collect();
    let [year, volume, first, last, ..] = parts.as_slice() else { return None };
    Some((year.to_string(), volume.to_string(), first.parse().ok()?, last.parse().ok()?))
}

fn score_table(name: &str, pages: &[String]) -> Option<TableScore> {
    let ranges = table_ranges(pages);
    if ranges.is_empty() {
        return None;
    }
    let aliases = Aliases::default();
    let mut score = TableScore::default();
    // Each precedent is a group of parallel citations joined by ":".
    let mut truth: Vec<(Vec<String>, String)> = Vec::new();
    for (page, range) in &ranges {
        let table = &pages[*page][range.clone()];
        let candidates: Vec<_> = CITATION_LIKE.find_iter(table).map(|candidate| candidate.range()).collect();
        let mut parsed = HashSet::new();
        score.citation_like += candidates.len();
        let mut previous_end: Option<usize> = None;
        for hit in hits(table, None, &aliases) {
            if !matches!(hit.kind, CitationKind::Reporter | CitationKind::Neutral) {
                continue;
            }
            let first = candidates.partition_point(|candidate| candidate.end <= hit.range.start);
            parsed.extend(candidates[first..].iter().take_while(|candidate| candidate.start < hit.range.end).map(|candidate| candidate.start));
            let raw = hit.raw.split_whitespace().collect::<Vec<_>>().join(" ");
            let parallel = previous_end.is_some_and(|end| table[end..hit.range.start].trim() == ":");
            match truth.last_mut() {
                Some((keys, label)) if parallel => {
                    keys.push(hit.key.clone());
                    label.push_str(" : ");
                    label.push_str(&raw);
                }
                _ => truth.push((vec![hit.key.clone()], raw)),
            }
            previous_end = Some(hit.range.end);
        }
        score.parsed += parsed.len();
    }
    let mut groups = HashSet::new();
    truth.retain(|(keys, _)| {
        let mut group = keys.clone();
        group.sort_unstable();
        group.dedup();
        groups.insert(group)
    });
    if let Some((year, volume, first, last)) = own_pages(name) {
        let prefix = format!("{year} {volume} scr ");
        truth.retain(|(keys, _)| {
            !keys.iter().any(|key| {
                key.strip_prefix(&prefix).and_then(|page| page.parse::<u32>().ok()).is_some_and(|page| (first..=last).contains(&page))
            })
        });
    }
    score.cases = truth.len();
    let mut body = pages.to_vec();
    for (page, range) in &ranges {
        body[*page] = blank(&body[*page], range);
    }
    let texts: Vec<&str> = body.iter().map(String::as_str).collect();
    let ledger = extract_ledger(&texts);
    let body_text = normalize(&texts.join(" "));
    for (keys, raw) in truth {
        let findable = raw.split(" : ").any(|citation| contains_normalized(&body_text, &normalize(citation)));
        if !findable {
            score.table_only.push(raw);
            continue;
        }
        score.findable += 1;
        if ledger.iter().any(|citation| keys.contains(&citation.key)) {
            score.found_in_body += 1;
        } else {
            score.missed_in_body.push(raw);
        }
    }
    Some(score)
}

/// A small deterministic generator so runs are repeatable.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound.max(1)
    }
}

fn classify(judgment: &Judgment, planted: &str) -> Outcome {
    let sentence = format!("The court relied on {planted} in this context.");
    let start = "The court relied on ".len();
    let range = start..start + planted.len();
    let checked = judgment.verifier.check(&judgment.pages, &sentence);
    let overlaps = |spans: &[crate::verify::CitationSpan]| spans.iter().any(|span| span.byte_start < range.end && range.start < span.byte_end);
    let mut outcome = Outcome::default();
    if overlaps(&checked.invented) {
        outcome.invented = 1;
    } else if overlaps(&checked.review) {
        outcome.review = 1;
    } else if overlaps(&checked.verified) {
        outcome.verified = 1;
    } else {
        outcome.missed = 1;
    }
    outcome
}

fn plant(report: &mut Report, judgment: &Judgment, name: &str, random: &mut Lcg) {
    let full_text = normalize(&judgment.pages.join(" "));
    let record = |report: &mut Report, category: &'static str, citation: String| {
        let outcome = classify(judgment, &citation);
        report.planted.entry(category).or_default().add(outcome);
        let label = if outcome.verified == 1 { "verified" } else if outcome.review == 1 { "review" } else if outcome.invented == 1 { "invented" } else { "missed" };
        if report.planted_examples.iter().filter(|(_, kind, _)| *kind == category).count() < 6 {
            report.planted_examples.push((name.to_owned(), category, format!("{citation} -> {label}")));
        }
        if !category.contains(&format!("expect {label}")) {
            report.unexpected.push((name.to_owned(), category, format!("{citation} -> {label}")));
        }
    };
    let pick = |kind: CitationKind, count: usize| -> Vec<String> {
        let entries: Vec<_> = judgment.citations.iter().filter(|citation| citation.kind == kind).collect();
        let step = (entries.len() / count.max(1)).max(1);
        entries.iter().step_by(step).take(count).map(|citation| citation.raw.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    };

    for kind in [CitationKind::Reporter, CitationKind::Party, CitationKind::Statute, CitationKind::Act] {
        for raw in pick(kind, 2) {
            record(report, "real citation (expect verified)", raw);
        }
    }
    for raw in pick(CitationKind::Reporter, 2) {
        // A one-digit typo in the last number of a real reporter citation.
        let Some(last) = FIRST_NUMBER.find_iter(&raw).last() else { continue };
        let number: u64 = last.as_str().parse().unwrap_or(0);
        let typo = format!("{}{}{}", &raw[..last.start()], number + 1, &raw[last.end()..]);
        if !full_text.contains(&normalize(&typo)) {
            record(report, "one-digit typo of a real reporter (expect review)", typo);
        }
    }
    for _ in 0..2 {
        let fake = format!("({}) {} SCC {}", 1985 + random.next(35), 1 + random.next(12), 100 + random.next(900));
        if !full_text.contains(&normalize(&fake)) {
            record(report, "fabricated reporter citation (expect invented)", fake);
        }
    }
    for (case, reporter) in LANDMARKS.iter().skip(random.next(LANDMARKS.len() as u64) as usize).take(2) {
        let first_party = normalize(case.split(" v. ").next().unwrap_or(case));
        if !full_text.contains(&first_party) {
            record(report, "landmark case not cited (expect invented)", format!("{case}, {reporter}"));
        }
    }
    for raw in pick(CitationKind::Statute, 2) {
        let Some(number) = FIRST_NUMBER.find(&raw) else { continue };
        let value: u64 = number.as_str().parse().unwrap_or(0);
        let wrong = format!("{}{}{}", &raw[..number.start()], value + 13, &raw[number.end()..]);
        record(report, "wrong section number (expect invented)", wrong);
    }
    for raw in pick(CitationKind::Act, 2) {
        let Some(year) = ACT_YEAR.captures(&raw).and_then(|captures| captures.get(1)) else { continue };
        let value: u64 = year.as_str().parse().unwrap_or(0);
        let wrong = format!("{}{}", &raw[..year.start()], value + 1);
        if !full_text.contains(&normalize(&wrong)) {
            record(report, "wrong Act year (expect invented)", wrong);
        }
    }
}

pub(crate) fn run(arguments: &[String]) -> Result<(), Box<dyn Error>> {
    let folder = arguments.first().ok_or("usage: nyayabrief eval <folder of PDFs> [report.json]")?;
    let mut files: Vec<_> = fs::read_dir(folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf")))
        .collect();
    files.sort();
    let mut report = Report::default();
    let mut random = Lcg(20_261_201);
    for path in files {
        let name = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("judgment").to_owned();
        let pages = match extract_pages(&path.to_string_lossy(), &fs::read(&path)?) {
            Ok(pages) => pages,
            Err(error) => {
                eprintln!("{name}: skipped ({})", error.message());
                continue;
            }
        };
        report.judgments += 1;
        report.pages += pages.len();
        if let Some(score) = score_table(&name, &pages) {
            report.tables.insert(name.clone(), score);
        }
        let judgment = Judgment::new(pages);
        report.ledger_entries += judgment.citations.len();
        let mut entries: Vec<_> = judgment.citations.iter().collect();
        for index in 0..3.min(entries.len()) {
            let selected = index + random.next((entries.len() - index) as u64) as usize;
            entries.swap(index, selected);
            let citation = entries[index];
            report.precision_sample.push(SampleEntry {
                judgment: name.clone(),
                kind: citation.kind,
                raw: citation.raw.split_whitespace().collect::<Vec<_>>().join(" "),
                context: citation.context.clone(),
            });
        }
        plant(&mut report, &judgment, &name, &mut random);
        eprintln!("{name}: {} pages, {} ledger entries", judgment.pages.len(), judgment.citations.len());
    }
    print_summary(&report);
    if let Some(output) = arguments.get(1) {
        fs::write(Path::new(output), serde_json::to_string_pretty(&report)?)?;
        eprintln!("wrote {output}");
    }
    Ok(())
}

fn percent(part: usize, whole: usize) -> String {
    if whole == 0 { "–".to_owned() } else { format!("{:.1}%", 100.0 * part as f64 / whole as f64) }
}

fn print_summary(report: &Report) {
    println!("Judgments: {} ({} pages), ledger entries: {}\n", report.judgments, report.pages, report.ledger_entries);
    println!("| Reference table | Citation-like | Parsed | Precedents | Cited in body | Found in body |\n| --- | --- | --- | --- | --- | --- |");
    let (mut like, mut parsed, mut cases, mut findable, mut body) = (0, 0, 0, 0, 0);
    for (name, score) in &report.tables {
        println!(
            "| {name} | {} | {} | {} | {} | {} |",
            score.citation_like, score.parsed, score.cases, score.findable, score.found_in_body
        );
        like += score.citation_like;
        parsed += score.parsed;
        cases += score.cases;
        findable += score.findable;
        body += score.found_in_body;
    }
    println!(
        "| **All ({} tables)** | {like} | {parsed} ({}) | {cases} | {findable} | {body} ({}) |\n",
        report.tables.len(), percent(parsed, like), percent(body, findable)
    );
    println!("| Planted citation | n | Verified | Needs review | Invented | Not recognised |\n| --- | --- | --- | --- | --- | --- |");
    for (category, outcome) in &report.planted {
        let n = outcome.total();
        println!(
            "| {category} | {n} | {} | {} | {} | {} |",
            percent(outcome.verified, n), percent(outcome.review, n), percent(outcome.invented, n), percent(outcome.missed, n)
        );
    }
    println!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_only_parsed_reference_candidates_and_deduplicates_precedents() {
        let pages = vec![
            "Case Law Reference: [2001] 1 SCR 25; 2002 SCR (2) 27; [1999] Unknown 42; [2001] 1 SCR 25. CIVIL APPELLATE JURISDICTION. The body cites [2001] 1 SCR 25.".to_owned(),
        ];
        let score = score_table("example", &pages).unwrap();
        assert_eq!((score.citation_like, score.parsed), (3, 2));
        assert_eq!(score.cases, 2);
        assert_eq!((score.findable, score.found_in_body), (1, 1));
    }

    #[test]
    fn leaves_unterminated_reference_mentions_in_the_body() {
        let pages = vec!["The court considered the case law cited by counsel.".to_owned()];
        assert!(score_table("example", &pages).is_none());
    }
}
