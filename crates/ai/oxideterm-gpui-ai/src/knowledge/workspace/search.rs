use super::*;
use crate::bridge::knowledge::AiKnowledgeHost;
use oxideterm_ai::RagDocumentResponse as Document;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Weak,
        atomic::{AtomicBool, Ordering},
    },
};

const BODY_BUDGET: usize = 64 * 1024 * 1024;

struct Row {
    doc: Arc<Document>,
    title: String,
    body: Mutex<Option<String>>,
}

#[derive(Default)]
struct BodyCache {
    bytes: usize,
    entries: VecDeque<(Weak<Row>, usize)>,
}

impl Row {
    fn cached_match(&self, terms: &[String]) -> Option<bool> {
        if terms.iter().all(|term| self.title.contains(term)) {
            return Some(true);
        }
        self.body
            .lock()
            .as_ref()
            .map(|body| matches_terms(&self.title, body, terms))
    }

    fn match_content(
        self: &Arc<Self>,
        body: String,
        terms: &[String],
        cache: &Mutex<BodyCache>,
    ) -> bool {
        let body = if body.is_ascii() {
            let mut body = body;
            body.make_ascii_lowercase();
            body
        } else {
            body.to_lowercase()
        };
        let found = matches_terms(&self.title, &body, terms);
        let len = body.capacity().max(1);
        if len > BODY_BUDGET {
            return found;
        }
        let mut cache = cache.lock();
        if self.body.lock().is_some() {
            return found;
        }
        // A broad scan must not evict the previous working set for every miss.
        // Matching rows get priority because narrower queries revisit them.
        while cache.bytes + len > BODY_BUDGET {
            let Some((old, size)) = cache.entries.front() else {
                break;
            };
            let size = *size;
            if let Some(row) = old.upgrade() {
                if !found {
                    return false;
                }
                row.body.lock().take();
            }
            cache.bytes -= size;
            cache.entries.pop_front();
        }
        cache.bytes += len;
        cache.entries.push_back((Arc::downgrade(self), len));
        *self.body.lock() = Some(body);
        found
    }
}

fn matches_terms(title: &str, body: &str, terms: &[String]) -> bool {
    terms
        .iter()
        .all(|term| title.contains(term) || body.contains(term))
}

#[derive(Clone, Default)]
pub(super) struct Index {
    rows: Vec<Arc<Row>>,
    positions: HashMap<String, usize>,
    cache: Arc<Mutex<BodyCache>>,
}

impl Index {
    fn upsert(&mut self, doc: Arc<Document>) -> usize {
        let pos = *self
            .positions
            .entry(doc.id.clone())
            .or_insert(self.rows.len());
        let row = Arc::new(Row {
            title: doc.title.to_lowercase(),
            doc,
            body: Mutex::default(),
        });
        if pos == self.rows.len() {
            self.rows.push(row);
        } else {
            self.rows[pos] = row;
        }
        pos
    }
}

impl KnowledgeNavigatorSnapshot {
    pub(super) fn replace_row(&mut self, doc: Arc<Document>, visible: bool) {
        let index = Arc::make_mut(&mut self.index);
        let pos = index.upsert(doc.clone());
        let rows = Arc::make_mut(&mut self.documents);
        match rows.binary_search_by_key(&pos, |row| index.positions[&row.id]) {
            Ok(i) if visible => rows[i] = doc,
            Ok(i) => {
                rows.remove(i);
            }
            Err(i) if visible => rows.insert(i, doc),
            Err(_) => {}
        }
    }

    pub(super) fn filter(
        &mut self,
        store: &dyn AiKnowledgeHost,
        query: &str,
        cancel: &AtomicBool,
        single: Option<Arc<Document>>,
    ) -> Result<(), String> {
        let terms: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        if let Some(doc) = single {
            let row = &self.index.rows[self.index.positions[&doc.id]];
            let matches = match row.cached_match(&terms) {
                Some(matches) => matches,
                None => row.match_content(
                    store.get_document_content(&doc.id)?,
                    &terms,
                    &self.index.cache,
                ),
            };
            if !matches {
                let index = &self.index;
                let pos = index.positions[&doc.id];
                if let Ok(i) = self
                    .documents
                    .binary_search_by_key(&pos, |item| index.positions[&item.id])
                {
                    Arc::make_mut(&mut self.documents).remove(i);
                }
            }
        } else {
            let mut visible = Vec::new();
            // A stricter substring query cannot bring back an excluded row.
            let narrowed = !self.terms.is_empty()
                && self
                    .terms
                    .iter()
                    .all(|old| terms.iter().any(|term| term.contains(old)));
            let candidates = if narrowed {
                self.documents.len()
            } else {
                self.index.rows.len()
            };
            for start in (0..candidates).step_by(64) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(String::new());
                }
                let mut batch = Vec::new();
                let mut pending = Vec::new();
                let mut ids = Vec::new();
                for i in start..(start + 64).min(candidates) {
                    let pos = if narrowed {
                        self.index.positions[&self.documents[i].id]
                    } else {
                        i
                    };
                    let row = &self.index.rows[pos];
                    match row.cached_match(&terms) {
                        Some(false) => continue,
                        Some(true) => batch.push((row, true)),
                        None => {
                            pending.push(batch.len());
                            ids.push(row.doc.id.as_str());
                            batch.push((row, false));
                        }
                    }
                }
                if !ids.is_empty() {
                    store.visit_contents(&ids, &mut |i, body| {
                        if cancel.load(Ordering::Relaxed) {
                            return false;
                        }
                        let (row, found) = &mut batch[pending[i]];
                        *found = row.match_content(body, &terms, &self.index.cache);
                        true
                    })?;
                    if cancel.load(Ordering::Relaxed) {
                        return Err(String::new());
                    }
                }
                visible.extend(
                    batch
                        .into_iter()
                        .filter(|(_, found)| *found)
                        .map(|(row, _)| row.doc.clone()),
                );
            }
            self.documents = Arc::new(visible);
        }
        self.terms = terms.into();

        Ok(())
    }

    fn reload(
        &mut self,
        store: &dyn AiKnowledgeHost,
        preferred: Option<String>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let collections = store.list_collections(None)?;
        let selected = collections
            .iter()
            .find(|c| Some(&c.id) == preferred.as_ref())
            .or_else(|| collections.first())
            .cloned();
        let mut index = Index::default();
        if let Some(collection) = &selected {
            if cancel.load(Ordering::Relaxed) {
                return Err(String::new());
            }
            let docs = store.list_documents(&collection.id, None, None)?.documents;
            index.cache = self.index.cache.clone();
            for doc in docs {
                if cancel.load(Ordering::Relaxed) {
                    return Err(String::new());
                }
                if let Some(&pos) = self.index.positions.get(&doc.id)
                    && *self.index.rows[pos].doc == doc
                {
                    index.positions.insert(doc.id, index.rows.len());
                    index.rows.push(self.index.rows[pos].clone());
                } else {
                    index.upsert(Arc::new(doc));
                }
            }
        }
        self.collection_positions = Arc::new(
            collections
                .iter()
                .enumerate()
                .map(|(i, c)| (c.id.clone(), i))
                .collect(),
        );
        self.collections = Arc::new(collections);
        self.selected_collection_id = selected.as_ref().map(|c| c.id.clone());
        self.selected_collection = selected;
        self.index = Arc::new(index);
        self.terms = Default::default();
        self.error = None;
        self.loaded = true;
        Ok(())
    }
}

impl KnowledgeWorkspaceView {
    pub fn refresh_knowledge_navigator(&mut self, force: bool, cx: &mut Context<Self>) {
        self.search_navigator(force, true, None, cx);
    }

    pub(super) fn filter_navigator(&mut self, cx: &mut Context<Self>) {
        self.search_navigator(true, false, None, cx);
    }

    pub fn note_created(&mut self, doc: Document, cx: &mut Context<Self>) {
        let (refresh, filtering) = self.state.update(cx, |s, _| {
            let needs_reload = s.navigator_reload
                || !s.navigator_snapshot.loaded
                || s.navigator_snapshot.selected_collection_id.as_ref() != Some(&doc.collection_id);
            let filtering = s.navigator_refresh_running;
            s.insert_created_document(doc);
            (needs_reload, filtering)
        });
        if refresh {
            self.refresh_knowledge_navigator(true, cx);
        } else if filtering {
            self.filter_navigator(cx);
        }
        cx.notify();
    }

    pub(super) fn note_saved(&mut self, doc: Arc<Document>, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.navigator_snapshot.selected_collection_id.as_ref() != Some(&doc.collection_id) {
            return;
        }
        if !state.navigator_refresh_running && state.navigator_query.trim().is_empty() {
            self.state
                .update(cx, |s, _| s.navigator_snapshot.replace_row(doc, true));
            cx.notify();
        } else {
            self.search_navigator(true, false, Some(doc), cx);
        }
    }

    fn search_navigator(
        &mut self,
        force: bool,
        reload: bool,
        changed: Option<Arc<Document>>,
        cx: &mut Context<Self>,
    ) {
        let preferred = self.status(cx).collection;
        let Some((generation, mut snapshot, query, cancel, reload, single)) =
            self.state.update(cx, |s, _| {
                let single =
                    changed.is_some() && !s.navigator_refresh_running && s.search_task.is_none();
                let generation = s.begin_navigator_refresh(force)?;
                s.search_task = None;
                let reload = reload
                    || s.navigator_reload
                    || !s.navigator_snapshot.loaded
                    || s.navigator_snapshot.error.is_some()
                    || preferred.as_ref().is_some_and(|id| {
                        Some(id) != s.navigator_snapshot.selected_collection_id.as_ref()
                    });
                s.navigator_reload = reload;
                if let Some(doc) = &changed {
                    s.navigator_snapshot.replace_row(doc.clone(), true);
                    if !single {
                        s.navigator_snapshot.terms = Default::default();
                    }
                }
                Some((
                    generation,
                    s.navigator_snapshot.clone(),
                    s.navigator_query.clone(),
                    s.navigator_cancel.clone(),
                    reload,
                    single,
                ))
            })
        else {
            return;
        };
        let store = self.knowledge_host(cx);
        let task = cx.spawn(async move |workspace, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if reload {
                        snapshot.reload(store.as_ref(), preferred, &cancel)?;
                    }
                    snapshot.filter(
                        store.as_ref(),
                        &query,
                        &cancel,
                        changed.filter(|_| single && !reload),
                    )?;
                    Ok::<_, String>(snapshot)
                })
                .await;
            let _ = workspace.update(cx, |workspace, cx| {
                if generation != workspace.state.read(cx).navigator_refresh_generation {
                    return;
                }
                let snapshot = result.unwrap_or_else(|error| KnowledgeNavigatorSnapshot {
                    error: Some(error),
                    loaded: true,
                    ..Default::default()
                });
                let library = if snapshot.error.is_some() {
                    Err(())
                } else {
                    Ok(snapshot.collections.clone())
                };
                workspace.state.update(cx, |s, _| {
                    s.install_navigator_snapshot(generation, snapshot);
                });
                if reload {
                    cx.emit(KnowledgeLibrarySnapshot(library));
                }
                cx.notify();
            });
        });
        self.state.update(cx, |s, _| s.navigator_task = Some(task));
    }
}
