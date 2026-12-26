// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

pub mod bm25;
pub(crate) use crate::rag_chunker as chunker;
pub mod embedding;
pub mod error;
pub mod hnsw;
pub mod search;
pub mod store;
pub mod types;

use std::sync::{Mutex, atomic::AtomicBool};

use sha2::{Digest, Sha256};

use crate::rag_model::*;
pub use error::RagError;
pub use store::{Bm25IndexStatus, RagStore};
pub use types::{DocCollection, DocFormat, DocMetadata, EmbeddingRecord, SearchSource};

const MAX_NAME_LENGTH: usize = 1000;
const MAX_CONTENT_SIZE: usize = 10 * 1024 * 1024;
use crate::rag_keyword::MAX_QUERY_LENGTH;

#[derive(Default)]
struct HnswRebuildState {
    running: bool,
    rerun_requested: bool,
}

#[derive(Default)]
struct HnswRebuildCoordinator {
    state: Mutex<HnswRebuildState>,
}

impl HnswRebuildCoordinator {
    fn request_or_queue(&self) -> bool {
        let mut state = self.state.lock().expect("hnsw rebuild lock poisoned");
        if state.running {
            state.rerun_requested = true;
            false
        } else {
            state.running = true;
            state.rerun_requested = false;
            true
        }
    }

    fn finish_cycle(&self) -> bool {
        let mut state = self.state.lock().expect("hnsw rebuild lock poisoned");
        if state.rerun_requested {
            state.rerun_requested = false;
            true
        } else {
            state.running = false;
            false
        }
    }

    fn abort(&self) {
        let mut state = self.state.lock().expect("hnsw rebuild lock poisoned");
        state.running = false;
        state.rerun_requested = false;
    }
}

fn queue_hnsw_rebuild(store: RagStore) {
    let coordinator = store.hnsw_coordinator.clone();
    if !coordinator.request_or_queue() {
        tracing::debug!("HNSW rebuild already running; queued another pass");
        return;
    }

    if let Err(error) = std::thread::Builder::new()
        .name("oxideterm-rag-hnsw-rebuild".to_string())
        .spawn(move || {
            loop {
                if let Err(error) = store.rebuild_hnsw_index() {
                    tracing::warn!("Async HNSW rebuild failed: {}", error);
                }

                if !store.hnsw_coordinator.finish_cycle() {
                    break;
                }
            }
        })
    {
        coordinator.abort();
        tracing::warn!("Failed to spawn HNSW rebuild thread: {}", error);
    }
}

fn content_hash(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    format!(
        "{:032x}",
        u128::from_be_bytes(hash[..16].try_into().unwrap())
    )
}

use crate::rag_keyword::{build_context_prefix, doc_format_from_wire};

fn doc_format_to_wire(format: &DocFormat) -> &'static str {
    match format {
        DocFormat::Markdown => "markdown",
        DocFormat::PlainText => "plaintext",
    }
}

fn document_response(meta: DocMetadata) -> DocumentResponse {
    DocumentResponse {
        id: meta.id,
        collection_id: meta.collection_id,
        title: meta.title,
        source_path: meta.source_path,
        format: doc_format_to_wire(&meta.format).to_string(),
        chunk_count: meta.chunk_count,
        indexed_at: meta.indexed_at,
        version: meta.version,
    }
}

pub fn rag_create_collection(
    store: &RagStore,
    request: CreateCollectionRequest,
) -> Result<CollectionResponse, String> {
    if request.name.len() > MAX_NAME_LENGTH {
        return Err("Collection name too long".to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp_millis();
    let scope = match request.scope {
        DocScopeRequest::Global => DocScope::Global,
        DocScopeRequest::Connection { connection_id } => DocScope::Connection(connection_id),
    };
    let collection = DocCollection {
        id: id.clone(),
        name: request.name,
        scope: scope.clone(),
        created_at: now,
        updated_at: now,
    };
    store
        .create_collection(&collection)
        .map_err(|e| e.to_string())?;
    Ok(CollectionResponse {
        id,
        name: collection.name,
        scope,
        created_at: now,
        updated_at: now,
    })
}

pub fn rag_list_collections(
    store: &RagStore,
    scope_filter: Option<&str>,
) -> Result<Vec<CollectionResponse>, String> {
    store
        .list_collections(scope_filter)
        .map_err(|e| e.to_string())
        .map(|collections| {
            collections
                .into_iter()
                .map(|c| CollectionResponse {
                    id: c.id,
                    name: c.name,
                    scope: c.scope,
                    created_at: c.created_at,
                    updated_at: c.updated_at,
                })
                .collect()
        })
}

pub fn rag_delete_collection(store: &RagStore, collection_id: &str) -> Result<(), String> {
    store
        .delete_collection(collection_id)
        .map_err(|e| e.to_string())?;
    if let Err(error) = store.queue_bm25_rebuild() {
        tracing::warn!("Keyword rebuild after deletion failed: {error}");
    }
    Ok(())
}

pub fn rag_get_collection_stats(
    store: &RagStore,
    collection_id: &str,
) -> Result<StatsResponse, String> {
    let stats = store
        .get_collection_stats(collection_id)
        .map_err(|e| e.to_string())?;
    Ok(StatsResponse {
        doc_count: stats.doc_count,
        chunk_count: stats.chunk_count,
        embedded_chunk_count: stats.embedded_chunk_count,
        last_updated: stats.last_updated,
    })
}

pub fn rag_add_document(
    store: &RagStore,
    request: AddDocumentRequest,
) -> Result<DocumentResponse, String> {
    if request.title.len() > MAX_NAME_LENGTH {
        return Err("Document title too long".to_string());
    }
    if request.content.len() > MAX_CONTENT_SIZE {
        return Err("Document content too large".to_string());
    }
    let doc_id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp_millis();
    let format = doc_format_from_wire(&request.format)?;
    let hash = content_hash(&request.content);
    if store
        .check_content_hash_exists(&request.collection_id, &hash)
        .map_err(|e| e.to_string())?
    {
        return Err(format!(
            "Duplicate document: identical content already exists in this collection (hash: {})",
            &hash[..8]
        ));
    }
    let mut chunks = chunker::chunk_document(&doc_id, &request.content, &format);
    for chunk in &mut chunks {
        chunk.context_prefix = Some(build_context_prefix(
            &request.title,
            chunk.section_path.as_deref(),
        ));
    }
    let metadata = DocMetadata {
        id: doc_id,
        collection_id: request.collection_id.clone(),
        title: request.title.clone(),
        source_path: request.source_path,
        format,
        content_hash: hash,
        indexed_at: now,
        chunk_count: chunks.len(),
        version: 0,
    };
    store
        .insert_document(&metadata, &chunks, Some(&request.content), true)
        .map_err(|e| e.to_string())?;
    if !chunks.is_empty()
        && let Err(error) = store.queue_bm25_rebuild()
    {
        // Persistence has already committed. Preserve the document result and expose the
        // indexing failure through the observable keyword-index state instead of lying that the
        // import itself failed.
        tracing::warn!(
            "Document imported but BM25 rebuild could not start: {}",
            error
        );
    }
    Ok(document_response(metadata))
}

pub fn rag_remove_document(store: &RagStore, doc_id: &str) -> Result<(), String> {
    store.remove_document(doc_id).map_err(|e| e.to_string())?;
    if let Err(error) = store.queue_bm25_rebuild() {
        tracing::warn!("Keyword rebuild after deletion failed: {error}");
    }
    Ok(())
}

pub fn rag_reindex_collection(store: &RagStore, _collection_id: &str) -> Result<usize, String> {
    let rebuild = bm25::reindex_all(store, None, None);
    store.record_manual_bm25_rebuild(&rebuild);
    rebuild.map_err(|e| e.to_string())
}

pub fn rag_reindex_collection_with_progress(
    store: &RagStore,
    _collection_id: &str,
    cancel: Option<&AtomicBool>,
    on_progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<usize, String> {
    let rebuild = bm25::reindex_all(store, cancel, on_progress);
    store.record_manual_bm25_rebuild(&rebuild);
    rebuild.map_err(|e| e.to_string())
}

pub fn rag_list_documents(
    store: &RagStore,
    collection_id: &str,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<PaginatedDocuments, String> {
    store
        .document_page(collection_id, offset.unwrap_or(0), limit)
        .map_err(|e| e.to_string())
}

pub fn rag_get_pending_embeddings(
    store: &RagStore,
    collection_id: &str,
    limit: Option<usize>,
) -> Result<Vec<PendingEmbeddingResponse>, String> {
    embedding::get_pending_embeddings(store, collection_id, limit.unwrap_or(50))
        .map_err(|e| e.to_string())
        .map(|pending| {
            pending
                .into_iter()
                .map(|(chunk_id, content)| PendingEmbeddingResponse { chunk_id, content })
                .collect()
        })
}

pub fn rag_store_embeddings(
    store: &RagStore,
    request: StoreEmbeddingsRequest,
) -> Result<usize, String> {
    let count = store_embedding_batch(store, request)?;
    queue_hnsw_rebuild(store.clone());
    Ok(count)
}

fn store_embedding_batch(
    store: &RagStore,
    request: StoreEmbeddingsRequest,
) -> Result<usize, String> {
    let records: Vec<EmbeddingRecord> = request
        .embeddings
        .into_iter()
        .map(|input| {
            let dimensions = input.vector.len();
            EmbeddingRecord {
                chunk_id: input.chunk_id,
                vector: input.vector,
                model_name: request.model_name.clone(),
                dimensions,
            }
        })
        .collect();
    if let Some(first) = records.first() {
        let expected_dim = first.dimensions;
        if expected_dim == 0 {
            return Err("Embedding vectors must not be empty".to_string());
        }
        if let Some(bad) = records
            .iter()
            .find(|record| record.dimensions != expected_dim)
        {
            return Err(format!(
                "Dimension mismatch: expected {} but chunk {} has {}",
                expected_dim, bad.chunk_id, bad.dimensions
            ));
        }
    }
    embedding::store_embeddings(store, records).map_err(|e| e.to_string())
}

// The last owner may be an in-flight database write after the page is closed.
pub struct EmbeddingWriter {
    store: RagStore,
    dirty: AtomicBool,
}
impl RagStore {
    pub fn embedding_writer(&self) -> EmbeddingWriter {
        EmbeddingWriter {
            store: self.clone(),
            dirty: AtomicBool::new(false),
        }
    }
}
impl EmbeddingWriter {
    pub fn write(&self, request: StoreEmbeddingsRequest) -> Result<usize, String> {
        let count = store_embedding_batch(&self.store, request)?;
        if count > 0 {
            self.dirty.store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(count)
    }
}
impl Drop for EmbeddingWriter {
    fn drop(&mut self) {
        if self.dirty.load(std::sync::atomic::Ordering::Acquire) {
            queue_hnsw_rebuild(self.store.clone());
        }
    }
}

pub fn rag_search(
    store: &RagStore,
    request: SearchRequest,
) -> Result<Vec<SearchResultResponse>, String> {
    if request.query.len() > MAX_QUERY_LENGTH {
        return Err("Search query too long".to_string());
    }
    if let Some(query_vector) = &request.query_vector {
        if query_vector.is_empty() {
            return Err("Query vector must not be empty".to_string());
        }
    }
    let top_k = request.top_k.unwrap_or(5);
    let mode = match request.query_vector {
        Some(query_vector) => search::SearchMode::Hybrid { query_vector },
        None => search::SearchMode::KeywordOnly,
    };
    search::search(store, &request.query, &request.collection_ids, mode, top_k)
        .map_err(|e| e.to_string())
        .map(|results| {
            results
                .into_iter()
                .map(|result| SearchResultResponse {
                    chunk_id: result.chunk_id,
                    doc_id: result.doc_id,
                    doc_title: result.doc_title,
                    section_path: result.section_path,
                    content: result.content,
                    score: result.score,
                    source: match result.source {
                        SearchSource::Bm25Only => "bm25",
                        SearchSource::VectorOnly => "vector",
                        SearchSource::Both => "both",
                    }
                    .to_string(),
                })
                .collect()
        })
}

pub fn rag_get_document_content(store: &RagStore, doc_id: &str) -> Result<String, String> {
    store
        .get_raw_content(doc_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("No raw content stored for document {doc_id}"))
}

pub fn rag_get_document(
    store: &RagStore,
    doc_id: &str,
) -> Result<DocumentContentResponse, RagError> {
    let (metadata, content, pending_embeddings) = store.get_document_for_editing(doc_id)?;
    Ok(DocumentContentResponse {
        document: document_response(metadata),
        content,
        semantic_index: if pending_embeddings == 0 {
            SemanticIndexState::Ready
        } else {
            SemanticIndexState::Pending {
                chunk_count: pending_embeddings,
            }
        },
    })
}

pub fn rag_save_document(
    store: &RagStore,
    doc_id: &str,
    content: String,
    expected_version: Option<u64>,
) -> Result<DocumentSaveOutcome, RagError> {
    rag_save_document_text(store, doc_id, &content, expected_version)
}

pub fn rag_save_document_text(
    store: &RagStore,
    doc_id: &str,
    content: &str,
    expected_version: Option<u64>,
) -> Result<DocumentSaveOutcome, RagError> {
    if content.len() > MAX_CONTENT_SIZE {
        return Err(RagError::InvalidInput(
            "Document content too large".to_string(),
        ));
    }
    let metadata = store
        .get_doc_metadata(doc_id)?
        .ok_or_else(|| RagError::DocumentNotFound(doc_id.to_string()))?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut chunks = chunker::chunk_document(doc_id, content, &metadata.format);
    let hash = content_hash(content);
    for chunk in &mut chunks {
        chunk.context_prefix = Some(build_context_prefix(
            &metadata.title,
            chunk.section_path.as_deref(),
        ));
    }
    let (updated, pending_count) = store.save_chunks(
        &metadata,
        content,
        &mut chunks,
        &hash,
        now,
        expected_version,
    )?;
    // Document persistence has already committed at this point. The global keyword index is
    // rebuilt by one coalescing owner so autosave bursts do not repeat the same full scan.
    let keyword_index = match store.queue_bm25_rebuild() {
        Ok(()) => KeywordIndexState::Pending,
        Err(error) => KeywordIndexState::Failed {
            message: error.to_string(),
        },
    };
    let semantic_index = if pending_count == 0 {
        SemanticIndexState::Ready
    } else {
        SemanticIndexState::Pending {
            chunk_count: pending_count,
        }
    };
    Ok(DocumentSaveOutcome {
        document: document_response(updated),
        keyword_index,
        semantic_index,
    })
}

pub fn rag_keyword_index_state(store: &RagStore) -> KeywordIndexState {
    match store.bm25_index_status() {
        Ok(Bm25IndexStatus::Ready) => KeywordIndexState::Ready,
        Ok(Bm25IndexStatus::Pending) => KeywordIndexState::Pending,
        Ok(Bm25IndexStatus::Rebuilding) => KeywordIndexState::Rebuilding,
        Ok(Bm25IndexStatus::Failed(message)) => KeywordIndexState::Failed { message },
        Err(error) => KeywordIndexState::Failed {
            message: error.to_string(),
        },
    }
}

pub fn rag_document_semantic_index_state(
    store: &RagStore,
    doc_id: &str,
) -> Result<SemanticIndexState, RagError> {
    let pending = store.get_pending_embedding_count_for_doc(doc_id)?;
    Ok(if pending == 0 {
        SemanticIndexState::Ready
    } else {
        SemanticIndexState::Pending {
            chunk_count: pending,
        }
    })
}

pub fn rag_update_document(
    store: &RagStore,
    doc_id: &str,
    content: String,
    expected_version: Option<u64>,
) -> Result<DocumentResponse, String> {
    rag_save_document(store, doc_id, content, expected_version)
        .map(|outcome| outcome.document)
        .map_err(|error| error.to_string())
}

pub fn rag_create_blank_document(
    store: &RagStore,
    request: CreateBlankDocumentRequest,
) -> Result<DocumentResponse, String> {
    if request.title.len() > MAX_NAME_LENGTH {
        return Err("Document title too long".to_string());
    }
    let doc_id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp_millis();
    let format = doc_format_from_wire(&request.format)?;
    let metadata = DocMetadata {
        id: doc_id,
        collection_id: request.collection_id,
        title: request.title,
        source_path: None,
        format,
        content_hash: String::new(),
        indexed_at: now,
        chunk_count: 0,
        version: 0,
    };
    store
        .add_document(&metadata, &[], Some(""))
        .map_err(|e| e.to_string())?;
    Ok(document_response(metadata))
}

pub fn rag_copy_document(
    store: &RagStore,
    doc_id: &str,
    collection_id: String,
    title: String,
) -> Result<DocumentResponse, RagError> {
    if title.trim().is_empty() || title.len() > MAX_NAME_LENGTH {
        return Err(RagError::InvalidInput("Invalid note title".into()));
    }
    let (mut metadata, content, _) = store.get_document_for_editing(doc_id)?;
    let content = zeroize::Zeroizing::new(content);
    metadata.id = uuid::Uuid::new_v4().to_string();
    metadata.collection_id = collection_id;
    metadata.title = title;
    metadata.version = 0;
    metadata.indexed_at = chrono::Utc::now().timestamp_millis();
    let mut chunks = chunker::chunk_document(&metadata.id, &content, &metadata.format);
    for chunk in &mut chunks {
        chunk.context_prefix = Some(build_context_prefix(
            &metadata.title,
            chunk.section_path.as_deref(),
        ));
    }
    metadata.chunk_count = chunks.len();
    // One transaction publishes the complete copy; a failed paste cannot leave a blank note.
    store.add_document(&metadata, &chunks, Some(&content))?;
    let _ = store.queue_bm25_rebuild();
    Ok(document_response(metadata))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(test_name: &str) -> RagStore {
        let directory = std::env::temp_dir().join(format!(
            "oxideterm_rag_facade_{}_{}_{}",
            test_name,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        RagStore::new(&directory).unwrap()
    }

    #[test]
    fn typed_document_save_reports_persistence_and_index_states() {
        let store = temp_store("typed_save_outcome");
        let collection = rag_create_collection(
            &store,
            CreateCollectionRequest {
                name: "docs".to_string(),
                scope: DocScopeRequest::Global,
            },
        )
        .unwrap();
        let document = rag_create_blank_document(
            &store,
            CreateBlankDocumentRequest {
                collection_id: collection.id.clone(),
                title: "guide".to_string(),
                format: "markdown".to_string(),
            },
        )
        .unwrap();
        let listed = rag_list_documents(&store, &collection.id, None, None).unwrap();
        assert_eq!(listed.documents, vec![document.clone()]);
        assert_eq!(rag_get_document(&store, &document.id).unwrap().content, "");

        let outcome = rag_save_document(
            &store,
            &document.id,
            "# Updated guide\n\nSearchable content.".to_string(),
            Some(document.version),
        )
        .unwrap();

        assert_eq!(outcome.document.version, 1);
        assert_eq!(outcome.keyword_index, KeywordIndexState::Pending);
        assert_eq!(
            store.wait_for_bm25_rebuild(std::time::Duration::from_secs(5)),
            Bm25IndexStatus::Ready
        );
        assert_eq!(rag_keyword_index_state(&store), KeywordIndexState::Ready);
        assert!(matches!(
            outcome.semantic_index,
            SemanticIndexState::Pending { chunk_count } if chunk_count > 0
        ));
        assert_eq!(
            rag_document_semantic_index_state(&store, &document.id).unwrap(),
            outcome.semantic_index
        );
        let loaded = rag_get_document(&store, &document.id).unwrap();
        assert_eq!(loaded.document.version, 1);
        assert_eq!(loaded.content, "# Updated guide\n\nSearchable content.");
        assert_eq!(loaded.semantic_index, outcome.semantic_index);

        let pending =
            rag_get_pending_embeddings(&store, &loaded.document.collection_id, None).unwrap();
        let embeddings = pending
            .into_iter()
            .map(|chunk| EmbeddingRecord {
                chunk_id: chunk.chunk_id,
                vector: vec![1.0, 0.0],
                model_name: "test-model".to_string(),
                dimensions: 2,
            })
            .collect::<Vec<_>>();
        store.store_embeddings_batch(&embeddings).unwrap();
        assert_eq!(
            rag_get_document(&store, &document.id)
                .unwrap()
                .semantic_index,
            SemanticIndexState::Ready
        );
        assert_eq!(
            rag_document_semantic_index_state(&store, &document.id).unwrap(),
            SemanticIndexState::Ready
        );
    }

    #[test]
    fn note_edits_reuse_unchanged_vectors_and_allow_duplicate_text() {
        let store = temp_store("note_vector_reuse");
        let collection = rag_create_collection(
            &store,
            CreateCollectionRequest {
                name: "Notes".into(),
                scope: DocScopeRequest::Global,
            },
        )
        .unwrap();
        let target = rag_create_collection(
            &store,
            CreateCollectionRequest {
                name: "Archive".into(),
                scope: DocScopeRequest::Global,
            },
        )
        .unwrap();
        let source = "# First\n\nBefore.\n\n# Stable\n\nKeep this paragraph.";
        let doc = rag_add_document(
            &store,
            AddDocumentRequest {
                collection_id: collection.id.clone(),
                title: "Runbook".into(),
                content: source.into(),
                format: "markdown".into(),
                source_path: None,
            },
        )
        .unwrap();
        let chunks = store.get_chunks_for_doc(&doc.id).unwrap();
        let stable = chunks
            .iter()
            .find(|chunk| chunk.section_path.as_deref() == Some("Stable"))
            .unwrap();
        let first = chunks
            .iter()
            .find(|chunk| chunk.section_path.as_deref() == Some("First"))
            .unwrap();
        store
            .store_embeddings_batch(&[EmbeddingRecord {
                chunk_id: stable.id.clone(),
                vector: vec![1.0, 0.0],
                model_name: "fixture".into(),
                dimensions: 2,
            }])
            .unwrap();
        let duplicate = rag_create_blank_document(
            &store,
            CreateBlankDocumentRequest {
                collection_id: collection.id.clone(),
                title: "Copy".into(),
                format: "markdown".into(),
            },
        )
        .unwrap();
        rag_save_document(&store, &duplicate.id, source.into(), Some(0)).unwrap();
        assert_eq!(
            rag_get_document_content(&store, &duplicate.id).unwrap(),
            source
        );
        let changed = source.replace("Before.", "After editing.");
        let saved = rag_save_document(&store, &doc.id, changed.clone(), Some(doc.version)).unwrap();
        let updated_chunks = store.get_chunks_for_doc(&doc.id).unwrap();
        assert_eq!(
            updated_chunks
                .iter()
                .find(|chunk| chunk.section_path.as_deref() == Some("Stable"))
                .unwrap()
                .id,
            stable.id
        );
        assert!(updated_chunks.iter().all(|chunk| chunk.id != first.id));
        assert_eq!(
            store
                .get_embeddings_for_chunks(std::slice::from_ref(&stable.id))
                .unwrap()[0]
                .vector,
            vec![1.0, 0.0]
        );
        assert_eq!(
            saved.semantic_index,
            SemanticIndexState::Pending { chunk_count: 1 }
        );
        let moved = store
            .edit_document_metadata(&doc.id, None, Some(&target.id), saved.document.version)
            .unwrap();
        assert_eq!(
            rag_list_documents(&store, &collection.id, None, None)
                .unwrap()
                .documents
                .iter()
                .map(|doc| doc.id.as_str())
                .collect::<Vec<_>>(),
            [duplicate.id.as_str()]
        );
        assert_eq!(
            rag_list_documents(&store, &target.id, None, None)
                .unwrap()
                .documents
                .iter()
                .map(|doc| doc.id.as_str())
                .collect::<Vec<_>>(),
            [doc.id.as_str()]
        );
        let renamed = store
            .edit_document_metadata(&doc.id, Some("Renamed"), None, moved.version)
            .unwrap();
        assert_eq!(renamed.title, "Renamed");
        assert_eq!(rag_get_document_content(&store, &doc.id).unwrap(), changed);
        assert!(matches!(
            store.edit_document_metadata(&doc.id, Some("Stale"), None, moved.version),
            Err(RagError::VersionConflict { .. })
        ));
    }

    #[test]
    fn blank_document_creation_rejects_a_deleted_parent_collection() {
        let store = temp_store("blank_document_deleted_parent");
        let collection = rag_create_collection(
            &store,
            CreateCollectionRequest {
                name: "docs".to_string(),
                scope: DocScopeRequest::Global,
            },
        )
        .unwrap();
        rag_delete_collection(&store, &collection.id).unwrap();

        let result = rag_create_blank_document(
            &store,
            CreateBlankDocumentRequest {
                collection_id: collection.id.clone(),
                title: "guide".to_string(),
                format: "markdown".to_string(),
            },
        );

        assert!(result.is_err());
        assert!(
            store
                .get_collection_doc_ids(&collection.id)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn imported_document_and_repeated_saves_publish_current_keyword_results() {
        let store = temp_store("coalesced_keyword_rebuild");
        let collection = rag_create_collection(
            &store,
            CreateCollectionRequest {
                name: "docs".to_string(),
                scope: DocScopeRequest::Global,
            },
        )
        .unwrap();
        let batch = store.begin_import_batch().unwrap();
        let document = rag_add_document(
            &store,
            AddDocumentRequest {
                collection_id: collection.id.clone(),
                title: "Imported guide".to_string(),
                content: "importeduniqueterm".to_string(),
                format: "markdown".to_string(),
                source_path: Some("/docs/imported.md".to_string()),
            },
        )
        .unwrap();
        assert_eq!(document.version, 0);
        assert!(matches!(
            store.bm25_index_status().unwrap(),
            Bm25IndexStatus::Pending
        ));
        drop(batch);
        assert_eq!(
            store.wait_for_bm25_rebuild(std::time::Duration::from_secs(5)),
            Bm25IndexStatus::Ready
        );
        let hits = bm25::search_bm25(
            &store,
            "importeduniqueterm",
            std::slice::from_ref(&collection.id),
            10,
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        let chunk = store.get_chunk(&hits[0].chunk_id).unwrap().unwrap();
        assert_eq!(chunk.doc_id, document.id);
        assert_eq!(chunk.content, "importeduniqueterm");

        let first = rag_save_document(
            &store,
            &document.id,
            "firstuniqueterm".to_string(),
            Some(document.version),
        )
        .unwrap();
        let second = rag_save_document(
            &store,
            &document.id,
            "seconduniqueterm".to_string(),
            Some(first.document.version),
        )
        .unwrap();

        assert_eq!(second.keyword_index, KeywordIndexState::Pending);
        assert_eq!(
            store.wait_for_bm25_rebuild(std::time::Duration::from_secs(5)),
            Bm25IndexStatus::Ready
        );
        let collection_ids = vec![collection.id];
        assert!(
            bm25::search_bm25(&store, "firstuniqueterm", &collection_ids, 10)
                .unwrap()
                .is_empty()
        );
        let hits = bm25::search_bm25(&store, "seconduniqueterm", &collection_ids, 10).unwrap();
        assert_eq!(hits.len(), 1);
        let chunk = store.get_chunk(&hits[0].chunk_id).unwrap().unwrap();
        assert_eq!(chunk.doc_id, document.id);
        assert_eq!(chunk.content, "seconduniqueterm");
        // Cancelling on the final progress callback must not publish a partial rebuild.
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let mut progress = Vec::new();
        let rebuild = bm25::reindex_all(
            &store,
            Some(&cancelled),
            Some(&mut |current, total| {
                progress.push((current, total));
                cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
            }),
        );
        assert!(matches!(
            rebuild,
            Err(crate::rag::error::RagError::Cancelled)
        ));
        assert_eq!(progress, [(1, 1)]);
        let hits = bm25::search_bm25(
            &store,
            "firstuniqueterm seconduniqueterm",
            &collection_ids,
            10,
        )
        .unwrap();
        assert_eq!(
            hits.into_iter().map(|h| h.chunk_id).collect::<Vec<_>>(),
            [chunk.id]
        );
    }

    #[test]
    fn later_keyword_failure_does_not_undo_a_committed_document() {
        let store = temp_store("committed_document_index_failure");
        let collection = rag_create_collection(
            &store,
            CreateCollectionRequest {
                name: "docs".to_string(),
                scope: DocScopeRequest::Global,
            },
        )
        .unwrap();
        let document = rag_create_blank_document(
            &store,
            CreateBlankDocumentRequest {
                collection_id: collection.id,
                title: "guide".to_string(),
                format: "markdown".to_string(),
            },
        )
        .unwrap();
        store.fail_next_bm25_rebuild();

        let outcome = rag_save_document(
            &store,
            &document.id,
            "durable content".to_string(),
            Some(document.version),
        )
        .unwrap();

        assert_eq!(outcome.document.version, 1);
        assert!(matches!(
            store.wait_for_bm25_rebuild(std::time::Duration::from_secs(5)),
            Bm25IndexStatus::Failed(_)
        ));
        let loaded = rag_get_document(&store, &document.id).unwrap();
        assert_eq!(loaded.document.version, 1);
        assert_eq!(loaded.content, "durable content");
        let data_dir = store.data_dir().to_path_buf();
        drop(store);

        let reopened = RagStore::new(&data_dir).unwrap();
        assert_eq!(
            reopened.wait_for_bm25_rebuild(std::time::Duration::from_secs(5)),
            Bm25IndexStatus::Ready
        );
        assert_eq!(
            rag_get_document(&reopened, &document.id).unwrap().content,
            "durable content"
        );
    }
}
