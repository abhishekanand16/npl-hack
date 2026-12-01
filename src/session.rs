use crate::{
    citations::{Citation, extract_ledger},
    retrieve::Bm25,
    verify::Verifier,
};
use std::{collections::HashMap, sync::{Arc, Mutex}};
use uuid::Uuid;

pub(crate) struct Judgment {
    pub pages: Vec<String>,
    pub char_count: usize,
    pub citations: Vec<Citation>,
    pub verifier: Verifier,
    pub evidence: Bm25,
}

impl Judgment {
    pub(crate) fn new(pages: Vec<String>) -> Self {
        let char_count = pages.iter().map(|page| page.chars().count()).sum();
        let page_texts: Vec<_> = pages.iter().map(String::as_str).collect();
        let citations = extract_ledger(&page_texts);
        let verifier = Verifier::new(&pages, &citations);
        let evidence = Bm25::new(&pages);
        Self { pages, char_count, citations, verifier, evidence }
    }
}

#[derive(Default)]
pub(crate) struct Sessions {
    // ponytail: this local demo keeps immutable documents in memory until restart.
    documents: Mutex<HashMap<Uuid, Arc<Judgment>>>,
}

impl Sessions {
    pub(crate) fn insert(&self, judgment: Judgment) -> (Uuid, Arc<Judgment>) {
        let id = Uuid::new_v4();
        let judgment = Arc::new(judgment);
        self.documents.lock().unwrap().insert(id, Arc::clone(&judgment));
        (id, judgment)
    }

    pub(crate) fn get(&self, id: Uuid) -> Option<Arc<Judgment>> {
        self.documents.lock().unwrap().get(&id).cloned()
    }
}
