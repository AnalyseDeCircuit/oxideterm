// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::rag::error::RagError;
use crate::rag::store::RagStore;
use crate::rag::types::EmbeddingRecord;
use tracing::warn;

// ═══════════════════════════════════════════════════════════════════════════
// Vector Search
// ═══════════════════════════════════════════════════════════════════════════

/// A scored chunk from vector similarity search.
#[derive(Debug, Clone)]
pub struct VectorHit {
    pub chunk_id: String,
    pub score: f64,
}

/// Search by cosine similarity against stored embeddings.
/// `query_vector` comes from the provider's embedding API.
/// Only chunks within `collection_ids` are considered.
///
/// If an HNSW index is provided and its dimensions match, uses approximate
/// nearest neighbor search (O(log n)). Otherwise falls back to brute-force
/// cosine scan (O(n)).
pub fn search_vector(
    store: &RagStore,
    query_vector: &[f32],
    collection_ids: &[String],
    top_k: usize,
) -> Result<Vec<VectorHit>, RagError> {
    if query_vector.is_empty() {
        return Ok(Vec::new());
    }
    if top_k == 0 {
        return Ok(Vec::new());
    }
    if let Some(index) = store.ensure_hnsw_loaded()?
        && index.is_compatible(query_vector.len())
    {
        let hits = store.indexed_hits(&index, query_vector, collection_ids, top_k)?;
        if !hits.is_empty() {
            return Ok(hits);
        }
    }
    let query_norm = l2_norm(query_vector);
    if query_norm == 0.0 {
        return Ok(Vec::new());
    }

    // Keep equal scores in traversal order, as in the original stable full sort.
    let mut hits = Vec::<VectorHit>::new();
    store.visit_embeddings(collection_ids, |emb| {
        if emb.vector.len() != query_vector.len() {
            return;
        }
        let score = cosine_similarity(query_vector, &emb.vector, query_norm);
        let at = hits
            .partition_point(|hit| hit.score.partial_cmp(&score) != Some(std::cmp::Ordering::Less));
        if at < top_k {
            if hits.len() == top_k {
                hits.pop();
            }
            hits.insert(
                at,
                VectorHit {
                    chunk_id: emb.chunk_id,
                    score,
                },
            );
        }
    })?;
    Ok(hits)
}

/// Get chunk IDs that need embedding (not yet embedded).
pub fn get_pending_embeddings(
    store: &RagStore,
    collection_id: &str,
    limit: usize,
) -> Result<Vec<(String, String)>, RagError> {
    store.get_unembedded_chunk_ids(collection_id, limit)
}

/// Store embedding results from the provider.
/// Invalidates the HNSW index since the embedding set has changed.
pub fn store_embeddings(
    store: &RagStore,
    embeddings: Vec<EmbeddingRecord>,
) -> Result<usize, RagError> {
    let count = embeddings.len();
    store.store_embeddings_batch(&embeddings)?;
    // Mark HNSW index as stale — will be rebuilt asynchronously
    if let Err(e) = store.invalidate_hnsw_index() {
        warn!("Embeddings stored but HNSW invalidation failed: {}", e);
    }
    Ok(count)
}

// ═══════════════════════════════════════════════════════════════════════════
// Math Utilities
// ═══════════════════════════════════════════════════════════════════════════

/// Cosine similarity with pre-computed query norm.
fn cosine_similarity(a: &[f32], b: &[f32], a_norm: f32) -> f64 {
    let b_norm = l2_norm(b);
    if b_norm == 0.0 {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    (dot / (a_norm * b_norm)) as f64
}

/// L2 (Euclidean) norm of a vector.
fn l2_norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

// ═══════════════════════════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::hnsw::hnsw_index_path;
    use crate::rag::store::HnswIndexStatus;
    use crate::rag::store::RagStore;
    use crate::rag::types::{DocCollection, DocFormat, DocMetadata, DocScope};
    use tempfile::tempdir;

    fn add_chunk_with_embedding(
        store: &RagStore,
        collection_id: &str,
        doc_id: &str,
        chunk_id: &str,
        content: &str,
        vector: Vec<f32>,
    ) {
        let now = chrono::Utc::now().timestamp_millis();
        store
            .create_collection(&DocCollection {
                id: collection_id.to_string(),
                name: collection_id.to_string(),
                scope: DocScope::Global,
                created_at: now,
                updated_at: now,
            })
            .unwrap();

        let metadata = DocMetadata {
            id: doc_id.to_string(),
            collection_id: collection_id.to_string(),
            title: doc_id.to_string(),
            source_path: None,
            format: DocFormat::PlainText,
            content_hash: format!("hash-{doc_id}"),
            indexed_at: now,
            chunk_count: 1,
            version: 0,
        };
        let chunk = crate::rag::types::DocChunk {
            id: chunk_id.to_string(),
            doc_id: doc_id.to_string(),
            section_path: None,
            content: content.to_string(),
            tokens_estimate: 1,
            offset: 0,
            length: content.len(),
            context_prefix: None,
        };
        store
            .add_document(&metadata, &[chunk], Some(content))
            .unwrap();
        store
            .store_embeddings_batch(&[EmbeddingRecord {
                chunk_id: chunk_id.to_string(),
                dimensions: vector.len(),
                model_name: "test-model".to_string(),
                vector,
            }])
            .unwrap();
    }

    #[test]
    fn vector_search_preserves_filtering_and_ranking_across_index_lifecycle() {
        let dir = tempdir().unwrap();
        let store = RagStore::new(dir.path()).unwrap();
        add_chunk_with_embedding(&store, "col-a", "doc-a", "chunk-a", "alpha", vec![1.0, 0.0]);
        add_chunk_with_embedding(&store, "col-b", "doc-b", "chunk-b", "beta", vec![0.0, 1.0]);
        let results = search_vector(&store, &[0.9, 0.1], &[], 2).unwrap();
        assert_eq!(
            results
                .iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            vec!["chunk-a", "chunk-b"]
        );
        store.rebuild_hnsw_index().unwrap();
        drop(store);

        let reopened = RagStore::new(dir.path()).unwrap();
        assert_eq!(reopened.hnsw_status(), HnswIndexStatus::Unloaded);
        let results = search_vector(&reopened, &[0.9, 0.1], &[], 2).unwrap();
        assert_eq!(
            results
                .iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            vec!["chunk-a", "chunk-b"]
        );
        assert!(matches!(
            reopened.hnsw_status(),
            HnswIndexStatus::Ready { .. }
        ));
        let active_query = reopened.ensure_hnsw_loaded().unwrap().unwrap();
        assert!(
            !reopened
                .release_idle_hnsw(std::time::Duration::ZERO)
                .unwrap()
        );
        drop(active_query);
        assert!(
            reopened
                .release_idle_hnsw(std::time::Duration::ZERO)
                .unwrap()
        );
        assert_eq!(reopened.hnsw_status(), HnswIndexStatus::Unloaded);
        let filtered = search_vector(&reopened, &[0.9, 0.1], &["col-b".to_string()], 2).unwrap();
        assert_eq!(
            filtered
                .iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            vec!["chunk-b"]
        );

        store_embeddings(
            &reopened,
            vec![EmbeddingRecord {
                chunk_id: "chunk-a".to_string(),
                dimensions: 2,
                model_name: "test-model".to_string(),
                vector: vec![-1.0, 0.0],
            }],
        )
        .unwrap();
        assert_eq!(reopened.hnsw_status(), HnswIndexStatus::Stale);
        assert!(!hnsw_index_path(dir.path()).exists());
        let results = search_vector(&reopened, &[0.9, 0.1], &[], 2).unwrap();
        assert_eq!(
            results
                .iter()
                .map(|hit| hit.chunk_id.as_str())
                .collect::<Vec<_>>(),
            vec!["chunk-b", "chunk-a"]
        );
        assert_eq!(reopened.hnsw_status(), HnswIndexStatus::Stale);
    }
}
