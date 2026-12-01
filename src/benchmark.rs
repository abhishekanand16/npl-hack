use crate::{
    brief::{AnswerResponse, BriefResponse},
    citations::{contains_normalized, normalize},
    extract::Format,
    models::{ContextMode, ModelChoice, ModelMetrics, ModelError, Models},
    session::{LocalTiming, Sessions, millis},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{fs, path::{Path, PathBuf}, sync::OnceLock, time::Instant};

pub(crate) fn profile(stage: &str, value: &impl Serialize) {
    static PROFILE: OnceLock<bool> = OnceLock::new();
    if *PROFILE.get_or_init(|| std::env::var("NYAYABRIEF_PROFILE").as_deref() == Ok("1")) {
        eprintln!("{}", json!({"stage": stage, "timing": value}));
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn pdfs() -> Result<Vec<PathBuf>, std::io::Error> {
    let mut paths: Vec<_> = fs::read_dir(fixtures().join("test-pdfs"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pdf"))
        .collect();
    paths.sort();
    Ok(paths)
}

fn percentiles(values: impl Iterator<Item = f64>) -> [f64; 2] {
    let mut values: Vec<_> = values.collect();
    values.sort_unstable_by(f64::total_cmp);
    if values.is_empty() {
        return [0.0, 0.0];
    }
    [0.5, 0.95].map(|quantile| values[(quantile * values.len() as f64).ceil() as usize - 1])
}

fn local(repetitions: usize) -> Result<(), Box<dyn std::error::Error>> {
    for path in pdfs()? {
        let data = fs::read(&path)?;
        let mut cold = Vec::new();
        let mut hot = Vec::new();
        let mut pages = 0;
        let mut citations = 0;
        for _ in 0..repetitions {
            let store = Sessions::default();
            let (_, session, timing) = store.open(Format::Pdf, &data).map_err(|e| e.message())?;
            pages = session.judgment().pages.len();
            citations = session.judgment().citations.len();
            cold.push(timing);
            let (_, second, timing) = store.open(Format::Pdf, &data).map_err(|e| e.message())?;
            assert!(std::sync::Arc::ptr_eq(&session.document, &second.document));
            hot.push(timing.total_ms);
        }
        let stages = |select: fn(&LocalTiming) -> f64| percentiles(cold.iter().map(select));
        println!("{}", json!({
            "file": path.file_name().unwrap().to_string_lossy(), "pages": pages, "citations": citations,
            "runs": repetitions, "ms_p50_p95": {
                "hash": stages(|t| t.hash_ms), "parse": stages(|t| t.parse_ms), "clean": stages(|t| t.clean_ms),
                "aliases": stages(|t| t.aliases_ms), "citations": stages(|t| t.citation_ms),
                "indexes": stages(|t| t.index_ms), "cold_ledger": stages(|t| t.total_ms),
                "repeat_upload": percentiles(hot.into_iter()),
            },
        }));
    }
    Ok(())
}

#[derive(Deserialize)]
struct Question {
    document: String,
    question: String,
    evidence: Vec<String>,
}

async fn questions(live: bool) -> Result<(), Box<dyn std::error::Error>> {
    let entries: Vec<Question> = serde_json::from_str(include_str!("../fixtures/evaluation/questions.json"))?;
    let models = if live { Some(Models::from_env()?) } else { None };
    let store = Sessions::default();
    let mut docs = std::collections::HashMap::new();
    let mut hits = 0;
    let mut answerable = 0;
    let mut negatives = 0;
    let mut live_negatives = 0;
    let mut live_withheld = 0;
    for entry in entries {
        let session = match docs.entry(entry.document.clone()) {
            std::collections::hash_map::Entry::Occupied(found) => found.into_mut(),
            std::collections::hash_map::Entry::Vacant(found) => {
                let format = Format::from_name(&entry.document).map_err(|e| e.message())?;
                let root = if entry.document.ends_with(".pdf") { fixtures().join("test-pdfs") } else { fixtures() };
                let bytes = fs::read(root.join(&entry.document))?;
                let (_, session, _) = store.open(format, &bytes).map_err(|e| e.message())?;
                found.insert(session)
            }
        };
        let judgment = session.judgment();
        let started = Instant::now();
        let passages = judgment.evidence.for_question(&entry.question);
        let retrieval_ms = millis(started.elapsed());
        let candidates: Vec<_> = passages.iter().take(6).map(|p| normalize(&p.text)).collect();
        let missing: Vec<_> = entry.evidence.iter().filter(|part| {
            let part = normalize(part);
            !candidates.iter().any(|p| contains_normalized(p, &part))
        }).collect();
        if !missing.is_empty() && std::env::var("NYAYABRIEF_PROFILE").as_deref() == Ok("1") {
            let matching: Vec<_> = judgment.evidence.passages().filter(|passage| {
                let text = normalize(&passage.text);
                missing.iter().any(|part| contains_normalized(&text, &normalize(part)))
            }).collect();
            let matching_pages: Vec<_> = judgment.pages.iter().enumerate().filter_map(|(index, page)| {
                let text = normalize(page);
                missing.iter().any(|part| contains_normalized(&text, &normalize(part))).then_some(index + 1)
            }).collect();
            profile("retrieval_miss", &json!({
                "question": entry.question,
                "missing": missing,
                "retrieved": passages,
                "other_matching_passages": matching,
                "matching_pages": matching_pages,
            }));
        }
        let supported = !entry.evidence.is_empty();
        if supported {
            answerable += 1;
            hits += usize::from(missing.is_empty());
        } else {
            negatives += 1;
        }

        let mut evaluated = None;
        if !supported && let Some(models) = &models {
            let result = if passages.first().is_none_or(|p| p.score == 0.0) {
                Some(AnswerResponse::withhold(passages.clone()))
            } else {
                match models.run(ModelChoice::Auto, |p| models.ask(&entry.question, &passages, p)).await {
                    Ok(draft) => Some(AnswerResponse::check(judgment, draft.result, passages.clone())),
                    Err(error) => {
                        eprintln!("Question provider unavailable: {error:?}");
                        None
                    }
                }
            };
            if let Some(answer) = result {
                evaluated = Some(answer.is_withheld());
                live_negatives += 1;
                live_withheld += usize::from(answer.is_withheld());
            }
        }
        println!("{}", json!({
            "file": entry.document, "question": entry.question, "answerable": supported,
            "missing_evidence": missing, "retrieved_pages": passages.iter().map(|p| p.page).collect::<Vec<_>>(),
            "retrieval_ms": retrieval_ms, "live_withheld": evaluated,
        }));
    }
    println!("{}", json!({
        "top_6_hits": hits, "answerable": answerable, "negative_cases": negatives,
        "negatives_evaluated_live": live_negatives, "negatives_withheld": live_withheld,
    }));
    if live && live_negatives != negatives {
        return Err("The live evaluation could not score every unsupported question.".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Decision {
    document: String,
    required: Vec<Vec<String>>,
}

async fn models(repetitions: usize) -> Result<(), Box<dyn std::error::Error>> {
    let models = Models::from_env()?;
    let decisions: Vec<Decision> = serde_json::from_str(include_str!("../fixtures/evaluation/decisions.json"))?;
    let store = Sessions::default();
    let mut evaluated = 0;
    for provider in [ModelChoice::Gemini, ModelChoice::OpenAi] {
        let Ok(model) = models.identity(provider) else {
            eprintln!("{provider:?} is unavailable. Configure its API key to include it in the comparison.");
            continue;
        };
        'provider: for fixture in &decisions {
            let bytes = fs::read(fixtures().join("test-pdfs").join(&fixture.document))?;
            let (_, session, _) = store.open(Format::Pdf, &bytes).map_err(|e| e.message())?;
            let judgment = session.judgment();
            for mode in [ContextMode::Full, ContextMode::Compact] {
                let mut times = Vec::new();
                let mut verification = Vec::new();
                let mut tokens = Vec::new();
                for run in 0..repetitions {
                    let mut metrics = ModelMetrics::default();
                    let draft = match models.summarise(judgment, provider, mode, &mut metrics).await {
                        Ok(draft) => draft,
                        Err(error) => {
                            println!("{}", json!({"model": model, "file": fixture.document, "mode": mode, "error": format!("{error:?}"), "calls": metrics.calls}));
                            if matches!(error, ModelError::Unavailable | ModelError::RateLimited | ModelError::Rejected) {
                                break 'provider;
                            }
                            continue;
                        }
                    };
                    let started = Instant::now();
                    let brief = BriefResponse::check(judgment, draft);
                    verification.push(millis(started.elapsed()));
                    let decision = brief.decision_text();
                    let normalized = normalize(&decision);
                    let matched = fixture.required.iter().filter(|group| group.iter().any(|part| {
                        contains_normalized(&normalized, &normalize(part))
                    })).count();
                    let time: f64 = metrics.calls.iter().map(|c| c.elapsed_ms).sum();
                    let input: Option<u64> = metrics.calls.iter().map(|c| c.usage.input_tokens).sum();
                    let output: Option<u64> = metrics.calls.iter().map(|c| c.usage.output_tokens).sum();
                    times.push(time);
                    tokens.extend(input.map(|n| n as f64));
                    let (verified, review, absent) = brief.citation_counts();
                    println!("{}", json!({
                        "model": model, "file": fixture.document, "mode": mode, "run": run + 1,
                        "input_tokens": input, "output_tokens": output,
                        "decision_markers": matched, "required_markers": fixture.required.len(), "decision": decision,
                        "citation_counts": {"verified": verified, "review": review, "absent": absent},
                        "calls": metrics.calls,
                    }));
                    evaluated += 1;
                }
                println!("{}", json!({
                    "model": model, "file": fixture.document, "mode": mode, "completed": times.len(),
                    "provider_ms_p50_p95": percentiles(times.into_iter()), "verification_ms_p50_p95": percentiles(verification.into_iter()),
                    "input_tokens_p50_p95": (!tokens.is_empty()).then(|| percentiles(tokens.into_iter())),
                }));
            }
        }
    }
    if evaluated != decisions.len() * 4 * repetitions {
        return Err("The live comparison could not complete both modes for every fixture and provider.".into());
    }
    Ok(())
}

pub(crate) async fn run(args: Vec<String>) -> Result<bool, Box<dyn std::error::Error>> {
    let Some(mode) = args.first() else { return Ok(false) };
    let repetitions = |default| -> Result<usize, Box<dyn std::error::Error>> {
        let runs = args.get(1).map(|value| value.parse::<usize>()).transpose()?.unwrap_or(default);
        if (1..=100).contains(&runs) { Ok(runs) } else { Err("Use between 1 and 100 runs.".into()) }
    };
    match mode.as_str() {
        "--benchmark" => local(repetitions(12)?)?,
        "--benchmark-retrieval" => questions(false).await?,
        "--benchmark-negatives" => questions(true).await?,
        "--benchmark-models" => models(repetitions(3)?).await?,
        _ => return Err("Use --benchmark, --benchmark-retrieval, --benchmark-negatives, or --benchmark-models.".into()),
    }
    Ok(true)
}
