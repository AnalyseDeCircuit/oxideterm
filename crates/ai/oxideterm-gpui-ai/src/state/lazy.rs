use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use oxideterm_settings::default_settings_path;

#[derive(Clone)]
pub(super) struct LazyAiRagStore {
    data_dir: PathBuf,
    store: Arc<OnceLock<Arc<oxideterm_ai::RagStore>>>,
    accessed: async_channel::Sender<()>,
}

impl LazyAiRagStore {
    /// Returns whether a busy index still needs a later cleanup pass.
    pub(super) fn release_idle_index(&self) -> bool {
        let Some(store) = self.store.get() else {
            return false;
        };
        match store.release_idle_hnsw(std::time::Duration::from_secs(60)) {
            Ok(true) => false,
            Ok(false) => matches!(
                store.hnsw_status(),
                oxideterm_ai::HnswIndexStatus::Loading
                    | oxideterm_ai::HnswIndexStatus::Ready { .. }
            ),
            Err(error) => {
                tracing::warn!("Could not release idle knowledge index: {error}");
                false
            }
        }
    }

    pub(super) fn new(accessed: async_channel::Sender<()>) -> Self {
        Self {
            data_dir: default_rag_data_dir(),
            store: Arc::new(OnceLock::new()),
            accessed,
        }
    }

    pub(super) fn get(&self) -> Arc<oxideterm_ai::RagStore> {
        let store = self
            .store
            .get_or_init(|| open_rag_store_or_fallback(&self.data_dir));
        let _ = self.accessed.try_send(());
        store.clone()
    }
}

fn open_rag_store_or_fallback(data_dir: &PathBuf) -> Arc<oxideterm_ai::RagStore> {
    if let Err(error) = std::fs::create_dir_all(data_dir) {
        tracing::warn!(
            path = %data_dir.display(),
            error = %error,
            "failed to create AI RAG data directory"
        );
    }
    match oxideterm_ai::RagStore::new(data_dir) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            tracing::warn!(
                path = %data_dir.display(),
                error = %format!("{error:#}"),
                "failed to load AI RAG store; falling back to temporary store"
            );
            let fallback_dir = std::env::temp_dir().join(format!(
                "oxideterm-rag-unavailable-{}",
                uuid::Uuid::new_v4()
            ));
            // The fallback keeps AI and Knowledge UI usable when the configured
            // redb file is corrupt or locked, matching the previous startup path.
            std::fs::create_dir_all(&fallback_dir)
                .expect("failed to create fallback AI RAG data directory");
            Arc::new(
                oxideterm_ai::RagStore::new(&fallback_dir)
                    .expect("failed to open fallback AI RAG store"),
            )
        }
    }
}

fn default_rag_data_dir() -> PathBuf {
    default_settings_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
