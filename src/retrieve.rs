use crate::citations::{Citation, CitationKind, Occurrence, WORDS};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

const K1: f64 = 1.2;
const B: f64 = 0.75;
const PASSAGE_CHARS: usize = 1_200;
const QUESTION_PASSAGES: usize = 6;
pub(crate) const STRONG_SCORE: f64 = 0.15;

static STOPWORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "a an and are as at be been being but by can could did do does for from had has have he her here him his \
     how i if in into is it its may might more most of on or our she should so than that the their them then \
     there these they this those through to too under up upon us v vs was we were what when where which who \
     why will with would you your honble learned counsel hon ble"
        .split_whitespace().collect()
});
static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?P<punct>[.!?।॥])[\p{Pe}”’"']*\s+"#).unwrap()
});
static NUMBERED_PARAGRAPH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\d{1,4}(?:\.\d{1,2})*\.|\([a-z0-9ivx]{1,5}\))(?:\s|$)").unwrap()
});
static OUTCOME_QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:order(?:s|ed)?|operativ\w*|held|holding|outcome|decid\w*|dispos\w*|allow\w*|dismiss\w*|costs?|relief|direct(?:ed|ions?)|permitted|set aside|remand\w*|final(?:ly)?|disposition)\b").unwrap()
});
static PRECEDENT_QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:precedents?|rel(?:y|ied|iance)|follow(?:ed|ing)?|authorit(?:y|ies)|case law|cases? (?:did|was|were|cited)|cited cases?)\b").unwrap()
});
static OPERATIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:(?:appeals?|petitions?|applications?) (?:is |are |stands? |hereby |shall be |accordingly |merits? )*(?:allow(?:ed|ance)|dismissed|disposed|partly allowed|acceptance)|(?:hereby |(?:is|are) )set aside|appeals? (?:succeed|fail)|we (?:accordingly |therefore )?(?:direct|allow|dismiss)|stands? (?:disposed|allowed|dismissed)|shall (?:execute|hand over|pay|be remanded)|permission is (?:hereby )?granted|rule is made absolute)\b").unwrap()
});
static ORDER_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:conclusions? and directions|operative (?:part|order)|final (?:order|directions))\s*[:.]?$").unwrap()
});
static COSTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:order as to costs|costs? of (?:the|this) (?:appeal|petition)|with(?:out)? costs|costs? quantified)\b").unwrap()
});
static JUDICIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:following|rightly (?:placed reliance|relied|submitted)|we (?:are of the view|hold|find|agree|disagree|reiterate|draw support|rely|refer|may refer|have considered|are unable)|(?:this|the) court (?:held|relied|followed|observed|explained)|(?:in|decision|held) in .{0,85}(?:supra|lays down)|law (?:laid down|declared)|not res integra)\b").unwrap()
});
static COUNSEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:(?:learned |senior )?(?:counsel|advocate) .{0,100}(?:submit\w*|argu\w*|contend\w*|relie[ds]|referred)|(?:appellants?|petitioners?|respondents?|defendants?|plaintiffs?) .{0,60}(?:argued|contended|submitted|relied) (?:that |on )|(?:submissions?|contentions?|arguments?) (?:of|on behalf of)|it (?:was|is) (?:submitted|contended))\b").unwrap()
});

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    Judicial,
    Submission,
    Unspecified,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Passage {
    pub id: usize,
    pub page: usize,
    pub paragraph: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub text: String,
    pub score: f64,
    pub role: Role,
}

struct IndexedPassage {
    passage: Passage,
    length: usize,
    outcome: f64,
    case_references: usize,
}

pub(crate) struct Bm25 {
    passages: Vec<IndexedPassage>,
    postings: HashMap<String, Vec<(usize, usize)>>,
    continuations: Vec<(usize, usize)>,
    mean_length: f64,
    page_count: usize,
}

fn terms(lower_text: &str) -> impl Iterator<Item = &str> {
    WORDS
        .find_iter(lower_text)
        .map(|word| word.as_str())
        .filter(|word| !STOPWORDS.contains(word))
        .map(verb_stem)
}

fn verb_stem(word: &str) -> &str {
    let Some(stem) = word.strip_suffix("ing").or_else(|| word.strip_suffix("ed")) else {
        return word;
    };
    if stem.len() < 4 || !stem.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return word;
    }
    // A doubled final consonant marks some inflections, as in admit/admitted.
    match stem.as_bytes() {
        [.., previous, last] if previous == last && b"bdgmnprt".contains(last) => {
            &stem[..stem.len() - 1]
        }
        _ => stem,
    }
}

fn abbreviation(sentence: &str) -> bool {
    let last = sentence.split_whitespace().next_back().unwrap_or("");
    let bare = last.trim_start_matches(|character: char| !character.is_alphanumeric());
    let lowercase = bare.to_ascii_lowercase();
    matches!(lowercase.as_str(), "no" | "nos" | "v" | "vs" | "dr" | "mr" | "ms" | "mrs" | "smt" | "st" | "pvt" | "ltd" | "co" | "para" | "sec" | "art" | "ors" | "anr" | "fig" | "pp" | "ia" | "ibid")
        || (bare.len() == 1 && bare.as_bytes()[0].is_ascii_alphabetic())
        || (bare.contains('.') && bare.split('.').all(|part| part.len() == 1 && part.as_bytes()[0].is_ascii_alphabetic()))
        || (sentence.trim() == bare && !bare.is_empty() && bare.bytes().all(|byte| byte.is_ascii_digit()))
}

fn continues_sentence(previous: &str, next: &str) -> bool {
    let previous = previous.trim_end_matches(|ch: char| ch.is_whitespace() || "”’\"')]}".contains(ch));
    if previous.is_empty() || previous.ends_with(['.', '?', '!', '।', '॥', ':', ';']) {
        return false;
    }
    let last = previous.split_whitespace().next_back().unwrap_or("").to_ascii_lowercase();
    next.starts_with(char::is_lowercase)
        || matches!(last.as_str(), "of" | "the" | "a" | "an" | "and" | "or" | "to" | "by" | "for" | "under")
}

fn paragraphs(text: &str) -> Vec<Range<usize>> {
    let mut result = Vec::new();
    let mut start = None;
    let mut offset = 0;
    let mut gap = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            match start {
                None => start = Some(offset),
                Some(begin) if NUMBERED_PARAGRAPH.is_match(trimmed)
                    || (gap && !continues_sentence(&text[begin..offset], trimmed)) =>
                {
                    result.push(begin..offset);
                    start = Some(offset);
                }
                _ => {}
            }
        }
        gap = trimmed.is_empty();
        offset += line.len();
    }
    if let Some(start) = start {
        result.push(start..offset);
    }
    result
}

fn chunks(text: &str) -> Vec<Range<usize>> {
    let ends: Vec<_> = SENTENCE_END.captures_iter(text).filter_map(|boundary| {
        let punct = boundary.name("punct").unwrap();
        let prefix = &text[..punct.start()];
        (punct.as_str() != "." || !abbreviation(prefix)).then(|| boundary.get(0).unwrap().end())
    }).collect();
    let mut result = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let remaining = &text[start..];
        let end = remaining.char_indices().nth(PASSAGE_CHARS).map_or(text.len(), |(limit, _)| {
            let cap = start + limit;
            let previous = ends.partition_point(|offset| *offset <= cap);
            ends.get(previous.wrapping_sub(1)).copied()
                .filter(|end| *end > start + limit / 3)
                .or_else(|| remaining[..limit].rfind(char::is_whitespace).filter(|end| *end > limit / 2).map(|end| start + end))
                .unwrap_or(cap)
        });
        let slice = &text[start..end];
        let trimmed = slice.trim();
        if !trimmed.is_empty() {
            let left = end - slice.trim_start().len();
            result.push(left..left + trimmed.len());
        }
        start = end;
    }
    result
}

fn case_kind(kind: CitationKind) -> bool {
    matches!(kind, CitationKind::Party | CitationKind::Reporter | CitationKind::Neutral | CitationKind::Manu)
}

impl Bm25 {
    pub(crate) fn new(pages: &[String], ledger: &[Citation]) -> Self {
        let mut index = Self {
            passages: Vec::new(),
            postings: HashMap::new(),
            continuations: Vec::new(),
            mean_length: 0.0,
            page_count: pages.len(),
        };
        let mut cases_by_page = vec![Vec::new(); pages.len()];
        for occurrence in ledger.iter().filter(|citation| case_kind(citation.kind)).flat_map(|citation| &citation.occurrences) {
            cases_by_page[occurrence.page - 1].push(occurrence.byte_start);
        }
        for cases in &mut cases_by_page {
            cases.sort_unstable();
        }
        let mut total_length = 0;
        for (page_index, text) in pages.iter().enumerate() {
            let cases = &cases_by_page[page_index];
            for (paragraph_index, paragraph) in paragraphs(text).into_iter().enumerate() {
                let paragraph_text = &text[paragraph.clone()];
                let paragraph_role = if JUDICIAL.is_match(paragraph_text) {
                    Role::Judicial
                } else if COUNSEL.is_match(paragraph_text) {
                    Role::Submission
                } else {
                    Role::Unspecified
                };
                for piece in chunks(paragraph_text) {
                    let range = paragraph.start + piece.start..paragraph.start + piece.end;
                    let text = text[range.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
                    let mut counts = HashMap::new();
                    let lowercase = text.to_lowercase();
                    let mut length = 0;
                    for term in terms(&lowercase) {
                        *counts.entry(term).or_insert(0) += 1;
                        length += 1;
                    }
                    if length == 0 {
                        continue;
                    }
                    let id = index.passages.len();
                    for (term, frequency) in counts {
                        index.postings.entry(term.to_owned()).or_default().push((id, frequency));
                    }
                    let outcome = if OPERATIVE.is_match(&text) { 3.0 } else { 0.0 }
                        + if COSTS.is_match(&text) { 0.5 } else { 0.0 };
                    let case_references = cases.partition_point(|start| *start < range.end)
                        - cases.partition_point(|start| *start < range.start);
                    let role = if JUDICIAL.is_match(&text) || outcome >= 3.0 {
                        Role::Judicial
                    } else if COUNSEL.is_match(&text) {
                        Role::Submission
                    } else {
                        paragraph_role
                    };
                    let passage = Passage {
                        id: id + 1, page: page_index + 1, paragraph: paragraph_index + 1,
                        byte_start: range.start, byte_end: range.end, text, score: 0.0, role,
                    };
                    index.passages.push(IndexedPassage { passage, length, outcome, case_references });
                    total_length += length;
                }
            }
        }
        index.continuations = index.passages.windows(2).enumerate().filter_map(|(id, entries)| {
            let first = &entries[0].passage;
            let next = &entries[1].passage;
            (next.page == first.page + 1 && continues_sentence(&first.text, &next.text)).then_some((id, id + 1))
        }).collect();
        index.mean_length = total_length as f64 / index.passages.len().max(1) as f64;
        index
    }

    fn scores(&self, query: &str) -> Vec<f64> {
        let lowercase = query.to_lowercase();
        let mut query_terms: Vec<_> = terms(&lowercase).collect();
        query_terms.sort_unstable();
        query_terms.dedup();
        let count = self.passages.len();
        let mut scores = vec![0.0; count];
        for postings in query_terms.into_iter().filter_map(|term| self.postings.get(term)) {
            let document_frequency = postings.len() as f64;
            let idf = (1.0 + (count as f64 - document_frequency + 0.5) / (document_frequency + 0.5)).ln();
            for &(id, frequency) in postings {
                let frequency = frequency as f64;
                let length_norm = 1.0 - B + B * self.passages[id].length as f64 / self.mean_length;
                scores[id] += idf * frequency * (K1 + 1.0) / (frequency + K1 * length_norm);
            }
        }
        scores
    }

    fn ranked(&self, scores: &[f64], limit: usize) -> Vec<Passage> {
        let mut ranked: Vec<_> = (0..scores.len()).collect();
        let compare = |a: &usize, b: &usize| scores[*b].total_cmp(&scores[*a]).then_with(|| a.cmp(b));
        if limit < ranked.len() {
            ranked.select_nth_unstable_by(limit, compare);
            ranked.truncate(limit);
        }
        ranked.sort_unstable_by(compare);
        ranked.into_iter().map(|id| self.passage(id, scores[id])).collect()
    }

    fn passage(&self, id: usize, score: f64) -> Passage {
        let mut passage = self.passages[id].passage.clone();
        passage.score = score;
        passage
    }

    pub(crate) fn rank(&self, query: &str, limit: usize) -> Vec<Passage> {
        self.ranked(&self.scores(query), limit)
    }

    pub(crate) fn for_question(&self, query: &str) -> Vec<Passage> {
        let lexical = self.scores(query);
        let mut scores = lexical.clone();
        // Give both halves of a sentence split by PDF pagination a chance to rank.
        for &(first, next) in &self.continuations {
            scores[first] += lexical[next] * 0.6;
            scores[next] += lexical[first] * 0.6;
        }
        let precedent = PRECEDENT_QUESTION.is_match(query);
        let outcome = !precedent && OUTCOME_QUESTION.is_match(query);
        if !outcome && !precedent {
            return self.ranked(&scores, QUESTION_PASSAGES);
        }

        let closing_page = self.page_count.saturating_sub(1).max(1);
        // A short, explicitly headed disposition can include numbered directions
        // that repeat none of the question words. Return that block in source order.
        if outcome
            && let Some(start) = self.passages.iter().rposition(|entry| {
                entry.passage.page >= closing_page && ORDER_HEADER.is_match(&entry.passage.text)
            })
            && let Some(end) = self.passages.iter().rposition(|entry| entry.outcome > 0.0)
            && end > start
            && end - start <= QUESTION_PASSAGES
        {
            let mut passages: Vec<_> = (start + 1..=end).map(|id| {
                self.passage(id, scores[id].max(STRONG_SCORE))
            }).collect();
            for passage in self.ranked(&scores, QUESTION_PASSAGES) {
                if passages.len() == QUESTION_PASSAGES {
                    break;
                }
                if !(start + 2..=end + 1).contains(&passage.id) {
                    passages.push(passage);
                }
            }
            return passages;
        }
        let mut priority: Vec<_> = self.passages.iter().enumerate().filter_map(|(id, entry)| {
            let passage = &entry.passage;
            let score = if outcome {
                if passage.page < closing_page || entry.outcome == 0.0 {
                    return None;
                }
                entry.outcome + scores[id].min(1.0) * 0.15
            } else {
                if entry.case_references == 0 || (self.page_count > 3 && passage.page == 1) {
                    return None;
                }
                let role = match passage.role {
                    Role::Judicial => 3.0,
                    Role::Unspecified => 0.5,
                    Role::Submission => -1.0,
                };
                role + scores[id].min(2.0) * 0.4
                    + entry.case_references.min(2) as f64 * 0.15
                    + usize::from(passage.page > self.page_count / 2) as f64 * 0.35
            };
            (score > 0.0).then_some((id, score))
        }).collect();
        priority.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| {
            if outcome { a.0.cmp(&b.0) } else { b.0.cmp(&a.0) }
        }));

        let mut selected = Vec::new();
        let mut seen = HashSet::new();
        for (id, score) in priority.into_iter().take(4) {
            selected.push(self.passage(id, score));
            seen.insert(id + 1);
        }
        // Keep a direction's continuation even when it has no lexical match.
        if outcome {
            for &(first, next) in &self.continuations {
                if selected.len() == QUESTION_PASSAGES {
                    break;
                }
                if seen.contains(&(first + 1)) && seen.insert(next + 1) {
                    selected.push(self.passage(next, scores[next].max(STRONG_SCORE)));
                } else if seen.contains(&(next + 1)) && seen.insert(first + 1) {
                    selected.push(self.passage(first, scores[first].max(STRONG_SCORE)));
                }
            }
        }
        for passage in self.ranked(&scores, QUESTION_PASSAGES) {
            if selected.len() == QUESTION_PASSAGES {
                break;
            }
            if seen.insert(passage.id) {
                selected.push(passage);
            }
        }
        selected
    }

    pub(crate) fn for_occurrence(&self, occurrence: &Occurrence) -> Option<Passage> {
        self.passages.iter().find(|entry| {
            let passage = &entry.passage;
            passage.page == occurrence.page && passage.byte_start <= occurrence.byte_start
                && occurrence.byte_start < passage.byte_end
        }).map(|entry| {
            let mut passage = entry.passage.clone();
            passage.score = STRONG_SCORE;
            passage
        })
    }

    pub(crate) fn passages(&self) -> impl Iterator<Item = &Passage> {
        self.passages.iter().map(|entry| &entry.passage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{extract::extract_pages, session::Judgment};

    #[test]
    fn rare_facts_beat_boilerplate() {
        let pages = extract_pages("mini.txt", include_bytes!("../fixtures/mini_judgment.txt")).unwrap();
        let ranked = Bm25::new(&pages, &[]).rank("What did the eastern pedestrian bridge inspection find about loose bolts?", 3);
        assert_eq!(ranked[0].page, 3);
        assert!(ranked[0].text.contains("loose bolts"));
        assert!(ranked[0].score > ranked[1].score);
    }

    #[test]
    fn outcome_and_precedent_use_source_paragraphs() {
        let pages = extract_pages("mini.txt", include_bytes!("../fixtures/mini_judgment.txt")).unwrap();
        let judgment = Judgment::new(pages);
        let order = judgment.evidence.for_question("What did the court finally order?");
        assert!(order[0].text.contains("The appeal is allowed."), "{order:?}");
        let precedents = judgment.evidence.for_question("Which precedent did the court follow?");
        assert!(precedents[0].text.contains("Following Tara Sen"), "{precedents:?}");
        assert_eq!(precedents[0].role, Role::Judicial);
        let passage = &precedents[0];
        let page = &judgment.pages[passage.page - 1];
        assert_eq!(page[passage.byte_start..passage.byte_end].split_whitespace().collect::<Vec<_>>().join(" "), passage.text);
    }
}
