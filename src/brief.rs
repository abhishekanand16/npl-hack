use crate::{
    citations::CitationKind,
    retrieve::{Passage, STRONG_SCORE},
    session::Judgment,
    verify::CitationSpan,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Language {
    #[default]
    En,
    Hi,
}

impl Language {
    pub(crate) fn instruction(self) -> &'static str {
        match self {
            Self::En => "Write bullet prose in English.",
            Self::Hi => "Write bullet prose in Hindi using Devanagari. Copy citation strings, party names, section numbers and act names verbatim in their original script. Keep the metadata verbatim as well.",
        }
    }
}

#[derive(Deserialize, Serialize)]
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

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Grounding {
    Strong,
    Weak,
}

#[derive(Serialize)]
struct CheckedBullet {
    text: String,
    citation_ids: Vec<usize>,
    verified: Vec<CitationSpan>,
    invented: Vec<CitationSpan>,
    evidence: Option<Passage>,
    grounding: Grounding,
}

#[derive(Serialize)]
struct CheckedArgument {
    side: Side,
    #[serde(flatten)]
    bullet: CheckedBullet,
}

#[derive(Serialize)]
struct Stats {
    source_citations: usize,
    used_in_brief: usize,
    invented: usize,
}

#[derive(Serialize)]
pub(crate) struct BriefResponse {
    #[serde(flatten)]
    metadata: Metadata,
    facts: Vec<CheckedBullet>,
    issues: Vec<CheckedBullet>,
    arguments: Vec<CheckedArgument>,
    decision: Vec<CheckedBullet>,
    reasoning: Vec<CheckedBullet>,
    stats: Stats,
}

impl BriefResponse {
    pub(crate) fn check(judgment: &Judgment, draft: DraftBrief) -> Self {
        let mut metadata = draft.metadata;
        for field in [&mut metadata.case_title, &mut metadata.court, &mut metadata.date, &mut metadata.bench] {
            if judgment.verifier.appears_in_preamble(field) {
                *field = field.split_whitespace().collect::<Vec<_>>().join(" ");
            } else {
                field.clear();
            }
        }

        let mut used = HashSet::<(CitationKind, String)>::new();
        let mut invented = HashSet::<(CitationKind, String)>::new();
        let mut check = |bullet: DraftBullet| -> Option<CheckedBullet> {
            if bullet.text.trim().is_empty() {
                return None;
            }
            let checked = judgment.verifier.check(&judgment.pages, &bullet.text);
            used.extend(checked.verified.iter().map(|span| (span.kind, span.key.clone())));
            invented.extend(checked.invented.iter().map(|span| (span.kind, span.key.clone())));
            let mut citation_ids: Vec<_> = checked.verified.iter().filter_map(|span| span.source_id).collect();
            citation_ids.sort_unstable();
            citation_ids.dedup();
            let evidence = judgment.evidence.rank(&bullet.text, 1).into_iter().next();
            let grounding = if evidence.as_ref().is_some_and(|passage| passage.score >= STRONG_SCORE) {
                Grounding::Strong
            } else {
                Grounding::Weak
            };
            Some(CheckedBullet {
                text: bullet.text, citation_ids, verified: checked.verified, invented: checked.invented, evidence, grounding,
            })
        };

        Self {
            metadata,
            facts: draft.facts.into_iter().filter_map(&mut check).collect(),
            issues: draft.issues.into_iter().filter_map(&mut check).collect(),
            arguments: draft.arguments.into_iter().filter_map(|argument| {
                check(argument.bullet).map(|bullet| CheckedArgument { side: argument.side, bullet })
            }).collect(),
            decision: draft.decision.into_iter().filter_map(&mut check).collect(),
            reasoning: draft.reasoning.into_iter().filter_map(&mut check).collect(),
            stats: Stats { source_citations: judgment.citations.len(), used_in_brief: used.len(), invented: invented.len() },
        }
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
    invented: Vec<CitationSpan>,
}

impl AnswerResponse {
    pub(crate) fn withhold(passages: Vec<Passage>) -> Self {
        Self { answer: None, withheld: true, passage_ids: Vec::new(), passages, verified: Vec::new(), invented: Vec::new() }
    }

    pub(crate) fn check(judgment: &Judgment, draft: DraftAnswer, passages: Vec<Passage>) -> Self {
        let mut result = Self::withhold(passages);
        if !draft.answered || draft.answer.trim().is_empty() {
            return result;
        }
        let checked = judgment.verifier.check(&judgment.pages, &draft.answer);
        result.invented = checked.invented;
        let ids = draft.passage_ids;
        if !result.invented.is_empty() || ids.is_empty() || !ids.iter().all(|id| result.passages.iter().any(|passage| passage.id == *id && passage.score > 0.0)) {
            return result;
        }

        // An answer must use citations from its selected passages, even when an
        // out-of-passage citation happens to be mentioned elsewhere in the judgment.
        if !checked.verified.is_empty() {
            let texts: Vec<_> = result.passages.iter().filter(|passage| ids.contains(&passage.id))
                .map(|passage| passage.text.as_str()).collect();
            let aliases = judgment.verifier.aliases().clone();
            let source_ledger = crate::citations::extract_ledger_with(&texts, &aliases);
            let pages: Vec<_> = texts.into_iter().map(str::to_owned).collect();
            let passage_verifier = crate::verify::Verifier::with_aliases(&pages, &source_ledger, aliases);
            if !passage_verifier.check(&pages, &draft.answer).invented.is_empty() {
                return result;
            }
        }
        result.answer = Some(draft.answer);
        result.withheld = false;
        result.verified = checked.verified;
        result.passage_ids = result.passages.iter().filter(|passage| ids.contains(&passage.id)).map(|passage| passage.id).collect();
        result
    }
}
