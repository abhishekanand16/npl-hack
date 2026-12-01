use crate::citations::{WORDS, contains_normalized, normalize};
use regex::Regex;
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, sync::LazyLock};

const K1: f64 = 1.2;
const B: f64 = 0.75;
const PASSAGE_CHARS: usize = 1_200;
pub(crate) const STRONG_SCORE: f64 = 0.15;
/// Floor score for a passage chosen because of what the question asks, not its words.
const INTENT_SCORE: f64 = 0.01;

static OUTCOME_QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:order(?:ed|s)?|decid\w*|decision|held|hold|outcome|result|verdict|dispos\w*|allow\w*|dismiss\w*|relief|conclu\w*|final(?:ly)?|set\s+aside|direct\w*|ruling|ruled)\b").unwrap()
});
static OPERATIVE_ORDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:set\s+aside|no\s+order\s+as\s+to\s+costs|we\s+(?:allow|dismiss|direct|order)|(?:is|are|stands?|shall\s+be)\s+(?:hereby\s+)?(?:allowed|dismissed|disposed\s+of|quashed|remanded)|(?:it\s+is\s+)?ordered\s+accordingly)\b").unwrap()
});
static PRECEDENT_QUESTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:precedents?|relied|rel(?:y|ies|ying)|cit(?:e|ed|es|ing|ations?)|case\s+laws?|authorit\w*|judgments?\s+(?:referred|cited|relied)|referred|followed|distinguished|overruled)\b").unwrap()
});

static STOPWORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "a an and are as at be been being but by can could did do does for from had has have he her here him his \
     how i if in into is it its may might more most of on or our she should so than that the their them then \
     there these they this those through to too under up upon us v vs was we were what when where which who \
     why will with would you your honble learned counsel hon ble"
        .split_whitespace().collect()
});
static BOUNDARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?P<punct>[.!?।॥])[\p{Pe}”’"']*\s+"#).unwrap()
});

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Passage {
    pub id: usize,
    pub page: usize,
    pub text: String,
    pub score: f64,
}

struct Sentence {
    text: String,
    page: usize,
    length: usize,
}

pub(crate) struct Bm25 {
    sentences: Vec<Sentence>,
    postings: HashMap<String, Vec<(usize, usize)>>,
    mean_length: f64,
}

fn terms(lower_text: &str) -> impl Iterator<Item = &str> {
    WORDS.find_iter(lower_text).map(|word| word.as_str()).filter(|word| !STOPWORDS.contains(word))
}

fn abbreviation(sentence: &str) -> bool {
    let last = sentence.split_whitespace().next_back().unwrap_or("");
    let bare = last.trim_start_matches(|character: char| !character.is_alphanumeric());
    let lowercase = bare.to_ascii_lowercase();
    matches!(lowercase.as_str(), "no" | "nos" | "v" | "vs" | "dr" | "mr" | "ms" | "mrs" | "smt" | "st" | "pvt" | "ltd" | "co" | "para" | "sec" | "art" | "ors" | "anr" | "fig" | "pp")
        || (bare.len() == 1 && bare.as_bytes()[0].is_ascii_alphabetic())
        || (bare.contains('.') && bare.split('.').all(|part| part.len() == 1 && part.as_bytes()[0].is_ascii_alphabetic()))
        || (sentence.trim() == bare && !bare.is_empty() && bare.bytes().all(|byte| byte.is_ascii_digit()))
}

fn append_sentences(output: &mut Vec<String>, mut text: &str) {
    text = text.trim();
    while !text.is_empty() {
        let end = text.char_indices().nth(PASSAGE_CHARS).map_or(text.len(), |(end, _)| {
            text[..end].rfind(char::is_whitespace).filter(|start| *start > end / 2).unwrap_or(end)
        });
        output.push(text[..end].split_whitespace().collect::<Vec<_>>().join(" "));
        text = text[end..].trim_start();
    }
}

fn sentences(text: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut start = 0;
    for boundary in BOUNDARY.captures_iter(text) {
        let punct = boundary.name("punct").unwrap();
        if punct.as_str() == "." && abbreviation(&text[start..punct.start()]) {
            continue;
        }
        let end = boundary.get(0).unwrap().end();
        append_sentences(&mut output, &text[start..end]);
        start = end;
    }
    append_sentences(&mut output, &text[start..]);
    output
}

impl Bm25 {
    pub(crate) fn new(pages: &[String]) -> Self {
        let mut index = Self { sentences: Vec::new(), postings: HashMap::new(), mean_length: 0.0 };
        let mut total_length = 0;
        for (page, text) in pages.iter().enumerate() {
            for text in sentences(text) {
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
                let id = index.sentences.len();
                for (term, frequency) in counts {
                    index.postings.entry(term.to_owned()).or_default().push((id, frequency));
                }
                index.sentences.push(Sentence { text, page: page + 1, length });
                total_length += length;
            }
        }
        index.mean_length = total_length as f64 / index.sentences.len().max(1) as f64;
        index
    }

    pub(crate) fn rank(&self, query: &str, limit: usize) -> Vec<Passage> {
        let scores = self.scores(query);
        self.passages(self.top(&scores, limit), &scores)
    }

    /// Ranks passages for a question. Word overlap alone misses two common questions:
    /// "what did the court order?" (the operative order rarely repeats the question's
    /// words) and "which precedents were relied on?" (case names share no words with it).
    /// For those, up to half of `limit` is reserved for the closing passages or for
    /// passages that contain a cited case, ranked among themselves by BM25.
    pub(crate) fn rank_question(&self, question: &str, limit: usize, cases: &[String]) -> Vec<Passage> {
        let mut scores = self.scores(question);
        let mut preferred: Vec<usize> = Vec::new();
        if OUTCOME_QUESTION.is_match(question) {
            let end = self.sentences.len();
            preferred.extend((end.saturating_sub(12)..end).rev()
                .filter(|id| OPERATIVE_ORDER.is_match(&self.sentences[*id].text)));
        }
        if PRECEDENT_QUESTION.is_match(question) && !cases.is_empty() {
            let mut citing: Vec<(usize, usize)> = self.sentences.iter().enumerate()
                .map(|(id, sentence)| {
                    let text = normalize(&sentence.text);
                    (id, cases.iter().filter(|case| contains_normalized(&text, case)).count())
                })
                .filter(|(_, count)| *count > 0)
                .collect();
            citing.sort_by(|left, right| right.1.cmp(&left.1).then(scores[right.0].total_cmp(&scores[left.0])));
            preferred.extend(citing.into_iter().map(|(id, _)| id));
        }
        let mut seen = HashSet::new();
        let reserved: Vec<_> = preferred.into_iter()
            .filter(|id| seen.insert(*id))
            .take(limit / 2)
            .collect();
        let mut ids = self.top(&scores, limit);
        ids.retain(|id| !reserved.contains(id));
        ids.truncate(limit - reserved.len());
        for id in reserved {
            // Only intent-selected passages can add support without word overlap.
            scores[id] = scores[id].max(INTENT_SCORE);
            ids.push(id);
        }
        ids.sort_by(|left, right| scores[*right].total_cmp(&scores[*left]).then(left.cmp(right)));
        self.passages(ids, &scores)
    }

    fn top(&self, scores: &[f64], limit: usize) -> Vec<usize> {
        let mut ranked: Vec<_> = (0..scores.len()).collect();
        let compare = |a: &usize, b: &usize| scores[*b].total_cmp(&scores[*a]).then_with(|| a.cmp(b));
        if limit < ranked.len() {
            ranked.select_nth_unstable_by(limit, compare);
            ranked.truncate(limit);
        }
        ranked.sort_unstable_by(compare);
        ranked
    }

    fn passages(&self, ids: Vec<usize>, scores: &[f64]) -> Vec<Passage> {
        ids.into_iter().map(|id| {
            let sentence = &self.sentences[id];
            Passage { id: id + 1, page: sentence.page, text: sentence.text.clone(), score: scores[id] }
        }).collect()
    }

    fn scores(&self, query: &str) -> Vec<f64> {
        let lowercase = query.to_lowercase();
        let mut query_terms: Vec<_> = terms(&lowercase).collect();
        query_terms.sort_unstable();
        query_terms.dedup();
        let count = self.sentences.len();
        let mut scores = vec![0.0_f64; count];
        for postings in query_terms.into_iter().filter_map(|term| self.postings.get(term)) {
            let document_frequency = postings.len() as f64;
            let idf = (1.0 + (count as f64 - document_frequency + 0.5) / (document_frequency + 0.5)).ln();
            for &(id, frequency) in postings {
                let frequency = frequency as f64;
                let length_norm = 1.0 - B + B * self.sentences[id].length as f64 / self.mean_length;
                scores[id] += idf * frequency * (K1 + 1.0) / (frequency + K1 * length_norm);
            }
        }
        scores
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_facts_beat_boilerplate() {
        let pages: Vec<_> = include_str!("../fixtures/mini_judgment.txt")
            .split("[[PAGE ").skip(1)
            .map(|part| part.split_once("]]\n").unwrap().1.to_owned()).collect();
        let ranked = Bm25::new(&pages).rank("What did the eastern pedestrian bridge inspection find about loose bolts?", 3);
        assert_eq!(ranked[0].page, 3);
        assert!(ranked[0].text.contains("loose bolts"));
        assert!(ranked[0].score > ranked[1].score);
    }

    #[test]
    fn outcome_and_precedent_questions_reach_the_order_and_the_cited_cases() {
        let mut text: Vec<String> = (0..40).map(|index| format!("Filler sentence number {index} about the tender process and the bid amounts.")).collect();
        text.insert(5, "The appellant relied on Tara Sen v. Town Board for the notice point.".to_owned());
        text.push("In the result, the appeal is allowed and the impugned judgment is set aside.".to_owned());
        text.push("There shall be no order as to costs.".to_owned());
        text.push("New Delhi.".to_owned());
        text.push("December 1, 2026.".to_owned());
        let index = Bm25::new(&[text.join(" ")]);
        let outcome = index.rank_question("What was the final outcome of the tender dispute?", 6, &[]);
        assert_eq!(outcome.len(), 6);
        assert!(outcome.iter().any(|passage| passage.text.contains("appeal is allowed") && passage.score > 0.0), "{outcome:#?}");
        let precedents = index.rank_question("Which precedents did the court rely on?", 6, &[normalize("Tara Sen v. Town Board")]);
        assert!(precedents.iter().any(|passage| passage.text.contains("Tara Sen")), "{precedents:#?}");
        let plain = index.rank_question("What were the bid amounts in the tender?", 6, &[normalize("Tara Sen v. Town Board")]);
        assert!(plain.iter().all(|passage| !passage.text.contains("Tara Sen")));
    }

    #[test]
    fn keeps_unrelated_passages_at_zero_and_finds_an_order_at_the_end() {
        let index = Bm25::new(&["The parties discussed the tender. The petition is allowed.".to_owned()]);
        let unrelated = index.rank_question("How many zebras?", 6, &[]);
        assert!(unrelated.iter().all(|passage| passage.score == 0.0));

        let outcome = index.rank_question("What was the final outcome?", 6, &[]);
        assert_eq!(outcome[0].text, "The petition is allowed.");
        assert!(outcome[0].score > 0.0);
        assert_eq!(outcome[1].score, 0.0);
    }

    #[test]
    fn citations_stay_in_the_same_passage() {
        let text = "1. In Tara Sen v. Town Board, the court read Section 4 of the Act. The appeal is allowed.";
        let passages = sentences(text);
        assert_eq!(passages.len(), 2);
        assert!(passages[0].contains("v. Town Board"));
        assert!(Bm25::new(&[text.to_owned()]).rank("section act", 1)[0].score > 0.0);
    }
}
