use crate::{
    brief::{BriefResponse, Language},
    citations::{Aliases, Citation, extract_ledger_with, normalize},
    extract::{ExtractError, Format},
    models::{ContextMode, ModelError, ModelId, ModelMetrics, Models, PROMPT_VERSION},
    retrieve::{Bm25, Passage},
    suggest::{FoundCitation, SuggestionReport},
    verify::{CheckedCitations, Verifier},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::{sync::watch, time::timeout};
use uuid::Uuid;

const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_PARSED_DOCUMENTS: usize = 8;
const MAX_CACHED_BYTES: usize = 32 * 1024 * 1024;
const MAX_SESSIONS: usize = 24;
const MAX_SUPPLEMENTAL_CITATIONS: usize = 150;
const BRIEF_BUDGET: Duration = Duration::from_secs(95);
const VERIFIER_VERSION: u8 = 2;

pub(crate) struct Judgment {
    pub pages: Vec<String>,
    pub char_count: usize,
    pub citations: Vec<Citation>,
    pub verifier: Verifier,
    pub evidence: Bm25,
}

#[derive(Default, Serialize)]
pub(crate) struct LocalTiming {
    pub hash_ms: f64,
    pub parse_ms: f64,
    pub clean_ms: f64,
    pub aliases_ms: f64,
    pub citation_ms: f64,
    pub index_ms: f64,
    pub total_ms: f64,
    pub cache_hit: bool,
}

pub(crate) fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

impl Judgment {
    pub(crate) fn new(pages: Vec<String>) -> Self {
        Self::build(pages, &mut LocalTiming::default())
    }

    fn build(pages: Vec<String>, timing: &mut LocalTiming) -> Self {
        let char_count = pages.iter().map(|page| page.chars().count()).sum();
        let page_texts: Vec<_> = pages.iter().map(String::as_str).collect();
        let started = Instant::now();
        let aliases = Aliases::from_pages(&page_texts);
        timing.aliases_ms = millis(started.elapsed());
        let started = Instant::now();
        let citations = extract_ledger_with(&page_texts, &aliases);
        timing.citation_ms = millis(started.elapsed());
        let started = Instant::now();
        let verifier = Verifier::with_aliases(&pages, &citations, aliases);
        let evidence = Bm25::new(&pages, &citations);
        timing.index_ms = millis(started.elapsed());
        Self { pages, char_count, citations, verifier, evidence }
    }
}

#[derive(Eq, Hash, PartialEq)]
struct BriefKey {
    model: ModelId,
    language: Language,
    prompt: u8,
    verifier: u8,
}

impl BriefKey {
    fn new(model: ModelId, language: Language) -> Self {
        Self { model, language, prompt: PROMPT_VERSION, verifier: VERIFIER_VERSION }
    }
}

type CheckedBrief = Result<Arc<BriefResponse>, ModelError>;
type BriefJob = watch::Receiver<Option<CheckedBrief>>;

pub(crate) struct Document {
    pub judgment: Judgment,
    bytes: usize,
    // This cache belongs to the SHA-256-keyed document, shared by its upload sessions.
    briefs: Mutex<HashMap<BriefKey, BriefJob>>,
}

impl Document {
    pub(crate) fn cached_brief(&self, model: ModelId, language: Language) -> Option<Arc<BriefResponse>> {
        let jobs = self.briefs.lock().unwrap();
        jobs.get(&BriefKey::new(model, language))?.borrow().as_ref()?.as_ref().ok().cloned()
    }

    async fn run_brief(
        &self,
        key: BriefKey,
        build: impl Future<Output = CheckedBrief> + Send + 'static,
    ) -> CheckedBrief {
        let mut receiver = {
            let mut jobs = self.briefs.lock().unwrap();
            let running = jobs.get(&key).and_then(|job| {
                let is_open = job.has_changed().is_ok();
                match job.borrow().as_ref() {
                    Some(Ok(_)) => Some(job.clone()),
                    None if is_open => Some(job.clone()),
                    _ => None,
                }
            });
            match running {
                Some(job) => job,
                None => {
                    let (send, receiver) = watch::channel(None);
                    jobs.insert(key, receiver.clone());
                    tokio::spawn(async move {
                        let result = timeout(BRIEF_BUDGET, build).await.unwrap_or(Err(ModelError::Unavailable));
                        send.send_replace(Some(result));
                    });
                    receiver
                }
            }
        };
        receiver.wait_for(Option::is_some).await
            .map_err(|_| ModelError::Unavailable)?.clone().unwrap()
    }

    async fn english(self: &Arc<Self>, models: Models, model: ModelId) -> CheckedBrief {
        let document = Arc::clone(self);
        self.run_brief(BriefKey::new(model, Language::En), async move {
            let draft = models.summarise(&document.judgment, ContextMode::Full, &mut ModelMetrics::default()).await?;
            tokio::task::spawn_blocking(move || Arc::new(BriefResponse::check(&document.judgment, draft)))
                .await.map_err(|_| ModelError::InvalidResponse)
        }).await
    }

    pub(crate) async fn brief(self: &Arc<Self>, models: Models, model: ModelId, language: Language) -> CheckedBrief {
        if language == Language::En {
            return self.english(models, model).await;
        }
        let document = Arc::clone(self);
        let key = BriefKey::new(model.clone(), language);
        let english = self.english(models.clone(), model).await?;
        self.run_brief(key, async move {
            for _ in 0..2 {
                let translation = match models.translate(&english).await {
                    Ok(translation) => translation,
                    Err(ModelError::InvalidResponse) => continue,
                    Err(error) => return Err(error),
                };
                let document = Arc::clone(&document);
                let english = Arc::clone(&english);
                let translated = tokio::task::spawn_blocking(move || {
                    english.translate(&document.judgment, translation)
                }).await.map_err(|_| ModelError::InvalidResponse)?;
                if let Some(brief) = translated {
                    return Ok(Arc::new(brief));
                }
            }
            Err(ModelError::InvalidResponse)
        }).await
    }
}

pub(crate) struct Session {
    pub document: Arc<Document>,
    supplemental: Mutex<Vec<FoundCitation>>,
}

impl Session {
    pub(crate) fn judgment(&self) -> &Judgment {
        &self.document.judgment
    }

    pub(crate) fn add_suggestions(&self, report: &mut SuggestionReport) {
        let mut supplemental = self.supplemental.lock().unwrap();
        let base_count = self.judgment().citations.len();
        report.found.retain_mut(|citation| {
            if supplemental.iter().any(|entry| entry.key == citation.key) {
                report.duplicates += 1;
                return false;
            }
            if supplemental.len() >= MAX_SUPPLEMENTAL_CITATIONS {
                report.rejected.push(citation.raw.clone());
                return false;
            }
            citation.id = base_count + supplemental.len() + 1;
            supplemental.push(citation.clone());
            true
        });
    }

    pub(crate) fn check(&self, text: &str) -> CheckedCitations {
        let judgment = self.judgment();
        let mut checked = judgment.verifier.check(&judgment.pages, text);
        let supplemental = self.supplemental.lock().unwrap();
        for span in supplemental.iter().flat_map(|citation| citation.spans(text)) {
            let overlaps = checked.verified.iter().chain(&checked.review).chain(&checked.invented)
                .any(|checked| span.byte_start < checked.byte_end && checked.byte_start < span.byte_end);
            if !overlaps {
                checked.verified.push(span);
            }
        }
        checked.verified.sort_by_key(|span| span.byte_start);
        checked
    }

    pub(crate) fn citation_passage(&self, question: &str) -> Option<Passage> {
        let prefixes = [
            "show me the source for ", "show the source for ", "where is the citation ",
            "where is ", "look up ", "find ", "show ",
        ];
        let question = normalize(question);
        let key = prefixes.iter().find_map(|prefix| question.strip_prefix(prefix)).unwrap_or(&question);
        if key.is_empty() {
            return None;
        }
        let judgment = self.judgment();
        for citation in &judgment.citations {
            if citation.key == key || normalize(&citation.raw) == key {
                return citation.occurrences.first().and_then(|source| judgment.evidence.for_occurrence(source));
            }
        }
        let supplemental = self.supplemental.lock().unwrap();
        supplemental.iter().find(|citation| normalize(&citation.raw) == key)?.occurrences.first()
            .and_then(|source| judgment.evidence.for_occurrence(source))
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct FileKey(Format, [u8; 32]);
type Parsed = Result<Arc<Document>, ExtractError>;
type Entry = Arc<OnceLock<Parsed>>;

struct Timed<T> {
    touched: Instant,
    value: T,
}

#[derive(Default)]
struct Store {
    parsed: HashMap<FileKey, Timed<Entry>>,
    sessions: HashMap<Uuid, Timed<Arc<Session>>>,
}

impl Store {
    fn prune(&mut self) {
        self.parsed.retain(|_, entry| entry.value.get().is_none() || entry.touched.elapsed() < CACHE_TTL);
        self.sessions.retain(|_, session| session.touched.elapsed() < CACHE_TTL);
    }

    fn bound_parsed(&mut self) {
        let mut bytes = 0;
        let mut ready = Vec::new();
        for (key, entry) in &self.parsed {
            if let Some(Ok(document)) = entry.value.get() {
                bytes += document.bytes;
                ready.push((*key, entry.touched, document.bytes));
            }
        }
        let mut count = ready.len();
        ready.sort_unstable_by_key(|entry| entry.1);
        for (key, _, size) in ready {
            if count <= MAX_PARSED_DOCUMENTS && bytes <= MAX_CACHED_BYTES {
                break;
            }
            self.parsed.remove(&key);
            count -= 1;
            bytes -= size;
        }
    }
}

#[derive(Default)]
pub(crate) struct Sessions {
    store: Mutex<Store>,
}

impl Sessions {
    pub(crate) fn open(&self, format: Format, content: &[u8]) -> Result<(Uuid, Arc<Session>, LocalTiming), ExtractError> {
        let started = Instant::now();
        let key = FileKey(format, Sha256::digest(content).into());
        let mut timing = LocalTiming { hash_ms: millis(started.elapsed()), cache_hit: true, ..LocalTiming::default() };
        let entry = {
            let mut store = self.store.lock().unwrap();
            store.prune();
            let entry = store.parsed.entry(key).or_insert_with(|| Timed {
                value: Arc::new(OnceLock::new()), touched: Instant::now(),
            });
            entry.touched = Instant::now();
            Arc::clone(&entry.value)
        };
        let parsed = entry.get_or_init(|| {
            timing.cache_hit = false;
            let (pages, parse, clean) = format.extract(content)?;
            timing.parse_ms = millis(parse);
            timing.clean_ms = millis(clean);
            let bytes = content.len() + pages.iter().map(String::len).sum::<usize>();
            let judgment = Judgment::build(pages, &mut timing);
            Ok(Arc::new(Document { judgment, bytes, briefs: Mutex::default() }))
        });
        let mut store = self.store.lock().unwrap();
        let document = match parsed {
            Ok(document) => Arc::clone(document),
            Err(error) => {
                if store.parsed.get(&key).is_some_and(|value| Arc::ptr_eq(&entry, &value.value)) {
                    store.parsed.remove(&key);
                }
                return Err(*error);
            }
        };
        store.bound_parsed();
        if store.sessions.len() >= MAX_SESSIONS
            && let Some(id) = store.sessions.iter().min_by_key(|(_, value)| value.touched).map(|(id, _)| *id)
        {
            store.sessions.remove(&id);
        }
        let id = Uuid::new_v4();
        let session = Arc::new(Session { document, supplemental: Mutex::default() });
        store.sessions.insert(id, Timed { value: Arc::clone(&session), touched: Instant::now() });
        timing.total_ms = millis(started.elapsed());
        Ok((id, session, timing))
    }

    pub(crate) fn get(&self, id: Uuid) -> Option<Arc<Session>> {
        let mut store = self.store.lock().unwrap();
        store.prune();
        let entry = store.sessions.get_mut(&id)?;
        entry.touched = Instant::now();
        Some(Arc::clone(&entry.value))
    }
}
