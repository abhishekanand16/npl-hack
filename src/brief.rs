use crate::{
    citations::CitationKind,
    retrieve::{Passage, STRONG_SCORE},
    session::Judgment,
    verify::CitationSpan,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::{HashMap, HashSet}, ops::Range, sync::LazyLock, time::Instant};

/// Ledger ids the model sometimes copies into bullet text ("… Section 23 [7]") although the
/// prompt forbids it. One to three digits only, so a bracketed year such as "[2019]" is kept.
static ID_PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Zs}\t]*\[[0-9]{1,3}(?:\s*,\s*[0-9]{1,3})*\]").unwrap());

static TRANSLATION_REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"⟦REF_([0-9]+)⟧").unwrap());

/// Party role labels copied into a case title: "AMIT NEHRA & ANR. …APPELLANT(S) VERSUS …".
static ROLE_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*(?:[.…·_]{2,}|…)\s*(?:appellants?|petitioners?|respondents?|applicants?|plaintiffs?|defendants?|complainants?|accused)(?:\s*\(\s*s\s*\))?\.?").unwrap()
});

fn strip_placeholders(text: &str) -> String {
    ID_PLACEHOLDER.replace_all(text, "").trim().to_owned()
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    #[default]
    En,
    Hi,
}

#[derive(Clone, Deserialize, Serialize)]
struct Metadata {
    case_title: String,
    court: String,
    date: String,
    bench: String,
}

#[derive(Deserialize, Serialize)]
struct DraftBullet {
    text: String,
    #[serde(rename = "citation_ids", skip_serializing)]
    _citation_ids: Vec<usize>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Petitioner,
    Respondent,
}

#[derive(Deserialize, Serialize)]
struct DraftArgument {
    side: Side,
    #[serde(flatten)]
    bullet: DraftBullet,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct DraftBrief {
    #[serde(flatten)]
    metadata: Metadata,
    facts: Vec<DraftBullet>,
    issues: Vec<DraftBullet>,
    arguments: Vec<DraftArgument>,
    decision: Vec<DraftBullet>,
    reasoning: Vec<DraftBullet>,
}

impl DraftBrief {
    pub(crate) fn bullet_texts(&self) -> impl Iterator<Item = &str> {
        self.facts.iter().chain(&self.issues).chain(&self.decision).chain(&self.reasoning)
            .chain(self.arguments.iter().map(|argument| &argument.bullet))
            .map(|bullet| bullet.text.as_str())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "lowercase")]
enum Grounding {
    Strong,
    Weak,
}

#[derive(Clone, Serialize)]
struct CheckedBullet {
    text: String,
    citation_ids: Vec<usize>,
    verified: Vec<CitationSpan>,
    review: Vec<CitationSpan>,
    invented: Vec<CitationSpan>,
    evidence: Option<Passage>,
    grounding: Grounding,
}

#[derive(Clone, Serialize)]
struct CheckedArgument {
    side: Side,
    #[serde(flatten)]
    bullet: CheckedBullet,
}

#[derive(Clone, Serialize)]
struct Stats {
    source_citations: usize,
    used_in_brief: usize,
    review: usize,
    invented: usize,
}

#[derive(Clone, Serialize)]
pub(crate) struct BriefResponse {
    #[serde(flatten)]
    metadata: Metadata,
    metadata_pages: MetadataPages,
    facts: Vec<CheckedBullet>,
    issues: Vec<CheckedBullet>,
    arguments: Vec<CheckedArgument>,
    decision: Vec<CheckedBullet>,
    reasoning: Vec<CheckedBullet>,
    stats: Stats,
}

#[derive(Clone, Serialize)]
struct MetadataPages {
    case_title: Option<usize>,
    court: Option<usize>,
    date: Option<usize>,
    bench: Option<usize>,
}

#[derive(Deserialize)]
pub(crate) struct Translation {
    translations: Vec<TranslatedBullet>,
}

#[derive(Deserialize)]
struct TranslatedBullet {
    id: usize,
    text: String,
}

impl BriefResponse {
    pub(crate) fn check(judgment: &Judgment, draft: DraftBrief) -> Self {
        let started = Instant::now();
        let mut metadata = draft.metadata;
        let check_field = |field: &mut String, allow_closing| {
            let page = judgment.verifier.metadata_page(field, allow_closing);
            *field = if page.is_some() { field.split_whitespace().collect::<Vec<_>>().join(" ") } else { String::new() };
            page
        };
        let metadata_pages = MetadataPages {
            case_title: check_field(&mut metadata.case_title, false),
            court: check_field(&mut metadata.court, false),
            date: check_field(&mut metadata.date, true),
            bench: check_field(&mut metadata.bench, true),
        };
        metadata.case_title = ROLE_LABEL.replace_all(&metadata.case_title, "")
            .split_whitespace().collect::<Vec<_>>().join(" ");

        let mut used = HashSet::<(CitationKind, String)>::new();
        let mut invented = HashSet::<(CitationKind, String)>::new();
        let mut review = HashSet::<(CitationKind, String)>::new();
        let mut check = |bullet: DraftBullet| -> Option<CheckedBullet> {
            let text = strip_placeholders(&bullet.text);
            if text.is_empty() {
                return None;
            }
            let checked = judgment.verifier.check(&judgment.pages, &text);
            used.extend(checked.verified.iter().map(|span| (span.kind, span.key.clone())));
            review.extend(checked.review.iter().map(|span| (span.kind, span.key.clone())));
            invented.extend(checked.invented.iter().map(|span| (span.kind, span.key.clone())));
            let mut citation_ids: Vec<_> = checked.verified.iter().filter_map(|span| span.source_id).collect();
            citation_ids.sort_unstable();
            citation_ids.dedup();
            let evidence = judgment.evidence.rank(&text, 1).into_iter().next();
            let grounding = if evidence.as_ref().is_some_and(|passage| passage.score >= STRONG_SCORE) {
                Grounding::Strong
            } else {
                Grounding::Weak
            };
            Some(CheckedBullet {
                text, citation_ids, verified: checked.verified, review: checked.review, invented: checked.invented, evidence, grounding,
            })
        };

        let brief = Self {
            metadata,
            metadata_pages,
            facts: draft.facts.into_iter().filter_map(&mut check).collect(),
            issues: draft.issues.into_iter().filter_map(&mut check).collect(),
            arguments: draft.arguments.into_iter().filter_map(|argument| {
                check(argument.bullet).map(|bullet| CheckedArgument { side: argument.side, bullet })
            }).collect(),
            decision: draft.decision.into_iter().filter_map(&mut check).collect(),
            reasoning: draft.reasoning.into_iter().filter_map(&mut check).collect(),
            stats: Stats {
                source_citations: judgment.citations.len(),
                used_in_brief: used.len(),
                review: review.len(),
                invented: invented.len(),
            },
        };
        crate::benchmark::profile("verification", &json!({"language": "en", "elapsed_ms": started.elapsed().as_secs_f64() * 1000.0}));
        brief
    }

    fn bullets(&self) -> impl Iterator<Item = &CheckedBullet> {
        self.facts.iter().chain(&self.issues).chain(&self.decision).chain(&self.reasoning)
            .chain(self.arguments.iter().map(|argument| &argument.bullet))
    }

    pub(crate) fn translation_input(&self) -> Value {
        let bullets: Vec<_> = self.bullets().enumerate().map(|(index, bullet)| {
            let mut text = bullet.text.clone();
            let mut references = Vec::new();
            for (number, range) in bullet.reference_ranges().into_iter().enumerate().rev() {
                let marker = format!("⟦REF_{number}⟧");
                references.push(json!({"marker": marker, "citation": &bullet.text[range.clone()]}));
                text.replace_range(range, &marker);
            }
            references.reverse();
            json!({"id": index + 1, "text": text, "references": references})
        }).collect();
        json!({"case_heading": self.metadata.case_title, "bullets": bullets})
    }

    pub(crate) fn translate(&self, judgment: &Judgment, translation: Translation) -> Option<Self> {
        let started = Instant::now();
        let mut translated = self.clone();
        let mut texts = HashMap::new();
        for bullet in translation.translations {
            if texts.insert(bullet.id, strip_placeholders(&bullet.text)).is_some() {
                return None;
            }
        }
        let bullets = translated.facts.iter_mut().chain(&mut translated.issues)
            .chain(&mut translated.decision).chain(&mut translated.reasoning)
            .chain(translated.arguments.iter_mut().map(|argument| &mut argument.bullet));
        for (index, bullet) in bullets.enumerate() {
            bullet.use_translation(judgment, texts.remove(&(index + 1))?)?;
        }
        crate::benchmark::profile("verification", &json!({"language": "hi", "elapsed_ms": started.elapsed().as_secs_f64() * 1000.0}));
        texts.is_empty().then_some(translated)
    }

    pub(crate) fn decision_text(&self) -> String {
        self.decision.iter().map(|bullet| bullet.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn citation_counts(&self) -> (usize, usize, usize) {
        (self.stats.used_in_brief, self.stats.review, self.stats.invented)
    }
}

impl CheckedBullet {
    fn spans(&self) -> impl Iterator<Item = &CitationSpan> {
        self.verified.iter().chain(&self.review).chain(&self.invented)
    }

    fn reference_ranges(&self) -> Vec<Range<usize>> {
        let mut spans: Vec<_> = self.spans().map(|span| span.byte_start..span.byte_end).collect();
        spans.sort_unstable_by_key(|span| span.start);
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for span in spans {
            // A citation can contain another checked span, such as an Act within a section reference.
            if let Some(previous) = ranges.last_mut().filter(|previous| span.start < previous.end) {
                previous.end = previous.end.max(span.end);
            } else {
                ranges.push(span);
            }
        }
        ranges
    }

    fn use_translation(&mut self, judgment: &Judgment, translation: String) -> Option<()> {
        if translation.is_empty() {
            return None;
        }
        let ranges = self.reference_ranges();
        let mut restored = vec![None; ranges.len()];
        let mut text = String::new();
        let mut end = 0;
        for capture in TRANSLATION_REFERENCE.captures_iter(&translation) {
            let marker = capture.get(0)?;
            let number: usize = capture[1].parse().ok()?;
            let range = ranges.get(number)?;
            text.push_str(&translation[end..marker.start()]);
            let start = text.len();
            text.push_str(&self.text[range.clone()]);
            if restored[number].replace(start..text.len()).is_some() {
                return None;
            }
            end = marker.end();
        }
        text.push_str(&translation[end..]);
        let restored: Vec<_> = restored.into_iter().collect::<Option<_>>()?;
        let checked = judgment.verifier.check(&judgment.pages, &text);
        for span in checked.verified.iter().chain(&checked.review).chain(&checked.invented) {
            if !restored.iter().any(|range| span.byte_start >= range.start && span.byte_end <= range.end) {
                return None;
            }
        }
        for span in self.verified.iter_mut().chain(&mut self.review).chain(&mut self.invented) {
            let (original, translated) = ranges.iter().zip(&restored)
                .find(|(range, _)| range.start <= span.byte_start && span.byte_end <= range.end)?;
            span.byte_start = translated.start + (span.byte_start - original.start);
            span.byte_end = translated.start + (span.byte_end - original.start);
        }
        self.text = text;
        Some(())
    }
}

#[derive(Deserialize)]
pub(crate) struct DraftAnswer {
    answered: bool,
    answer: String,
    passage_ids: Vec<usize>,
}

#[derive(Serialize)]
pub(crate) struct AnswerResponse {
    answer: Option<String>,
    withheld: bool,
    passage_ids: Vec<usize>,
    passages: Vec<Passage>,
    verified: Vec<CitationSpan>,
    review: Vec<CitationSpan>,
    invented: Vec<CitationSpan>,
}

impl AnswerResponse {
    pub(crate) fn is_withheld(&self) -> bool {
        self.withheld
    }

    pub(crate) fn withhold(passages: Vec<Passage>) -> Self {
        Self {
            answer: None, withheld: true, passage_ids: Vec::new(), passages,
            verified: Vec::new(), review: Vec::new(), invented: Vec::new(),
        }
    }

    pub(crate) fn quote(passage: Passage, verified: Vec<CitationSpan>) -> Self {
        Self {
            answer: Some(passage.text.clone()), withheld: false, passage_ids: vec![passage.id],
            passages: vec![passage], verified, review: Vec::new(), invented: Vec::new(),
        }
    }

    pub(crate) fn check(judgment: &Judgment, draft: DraftAnswer, passages: Vec<Passage>) -> Self {
        let mut result = Self::withhold(passages);
        if !draft.answered {
            return result;
        }
        let answer = strip_placeholders(&draft.answer);
        if answer.is_empty() {
            return result;
        }
        let checked = judgment.verifier.check(&judgment.pages, &answer);
        result.invented = checked.invented;
        // An answer is a claim about the judgment, so a near-miss citation withholds it too.
        result.review = checked.review;
        let ids = draft.passage_ids;
        if !result.invented.is_empty() || !result.review.is_empty() || ids.is_empty() || !ids.iter().all(|id| result.passages.iter().any(|passage| passage.id == *id && passage.score > 0.0)) {
            return result;
        }

        // An answer must use citations from its selected passages, even when an
        // out-of-passage citation happens to be mentioned elsewhere in the judgment.
        if !checked.verified.is_empty() {
            let texts: Vec<_> = result.passages.iter().filter(|passage| ids.contains(&passage.id))
                .map(|passage| passage.text.as_str()).collect();
            let aliases = judgment.verifier.aliases().clone();
            let source_ledger = crate::citations::extract_passage_ledger(&texts, &aliases);
            let pages: Vec<_> = texts.into_iter().map(str::to_owned).collect();
            let passage_verifier = crate::verify::Verifier::with_aliases(&pages, &source_ledger, aliases);
            let in_passages = passage_verifier.check(&pages, &answer);
            if !in_passages.invented.is_empty() || !in_passages.review.is_empty() {
                return result;
            }
        }
        result.answer = Some(answer);
        result.withheld = false;
        result.verified = checked.verified;
        result.passage_ids = result.passages.iter().filter(|passage| ids.contains(&passage.id)).map(|passage| passage.id).collect();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_party_role_labels_from_case_titles() {
        let title = "AMIT NEHRA & ANR. …APPELLANT(S) VERSUS PAWAN KUMAR GARG & ORS. …RESPONDENT(S)";
        assert_eq!(super::ROLE_LABEL.replace_all(title, ""), "AMIT NEHRA & ANR. VERSUS PAWAN KUMAR GARG & ORS.");
        assert_eq!(super::ROLE_LABEL.replace_all("X LTD ...Appellants versus Y", ""), "X LTD versus Y");
    }

    #[test]
    fn strips_ledger_id_placeholders_but_keeps_bracketed_years() {
        assert_eq!(
            strip_placeholders("Under Section 23 of the Act [7] and [2019] 5 SCR 391 [10, 11], the appeal lies [3]."),
            "Under Section 23 of the Act and [2019] 5 SCR 391, the appeal lies."
        );
    }

    #[test]
    fn withholds_an_answer_that_only_contains_placeholders() {
        let judgment = Judgment::new(vec!["The court dismissed the appeal.".to_owned()]);
        let passages = judgment.evidence.rank("appeal", 6);
        let draft = DraftAnswer {
            answered: true,
            answer: "[7] [8, 9]".to_owned(),
            passage_ids: vec![passages[0].id],
        };
        assert!(AnswerResponse::check(&judgment, draft, passages).withheld);
    }
}
