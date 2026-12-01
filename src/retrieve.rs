use crate::citations::WORDS;
use regex::Regex;
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, sync::LazyLock};

const K1: f64 = 1.2;
const B: f64 = 0.75;
const PASSAGE_CHARS: usize = 1_200;
pub(crate) const STRONG_SCORE: f64 = 0.15;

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
        let mut ranked: Vec<_> = (0..count).collect();
        let compare = |a: &usize, b: &usize| scores[*b].total_cmp(&scores[*a]).then_with(|| a.cmp(b));
        if limit < ranked.len() {
            ranked.select_nth_unstable_by(limit, compare);
            ranked.truncate(limit);
        }
        ranked.sort_unstable_by(compare);
        ranked.into_iter().map(|id| {
            let sentence = &self.sentences[id];
            Passage { id: id + 1, page: sentence.page, text: sentence.text.clone(), score: scores[id] }
        }).collect()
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
    fn citations_stay_in_the_same_passage() {
        let text = "1. In Tara Sen v. Town Board, the court read Section 4 of the Act. The appeal is allowed.";
        let passages = sentences(text);
        assert_eq!(passages.len(), 2);
        assert!(passages[0].contains("v. Town Board"));
        assert!(Bm25::new(&[text.to_owned()]).rank("section act", 1)[0].score > 0.0);
    }
}
