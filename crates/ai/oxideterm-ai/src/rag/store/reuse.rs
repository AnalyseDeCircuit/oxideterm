use super::*;
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};

pub(super) const MANIFEST: TableDefinition<&str, &[u8]> = TableDefinition::new("chunk_identity_v1");

// Position is not part of the embedding input. Keep it separate so moving
// unchanged text updates its coordinates without discarding its vector.
#[derive(serde::Serialize, serde::Deserialize)]
struct Identity {
    id: String,
    input: [u8; 32],
    position: (usize, usize, usize),
}
impl Identity {
    fn of(c: &DocChunk) -> Self {
        let mut digest = Sha256::new();
        for field in [
            Some(c.content.as_str()),
            c.section_path.as_deref(),
            c.context_prefix.as_deref(),
        ] {
            match field {
                Some(text) => {
                    digest.update((text.len() as u64).to_le_bytes());
                    digest.update(text.as_bytes());
                }
                None => digest.update(u64::MAX.to_le_bytes()),
            }
        }
        Self {
            id: c.id.clone(),
            input: digest.finalize().into(),
            position: (c.offset, c.length, c.tokens_estimate),
        }
    }
}

pub(super) fn encode(chunks: &[DocChunk]) -> Result<Vec<u8>, RagError> {
    Ok(rmp_serde::to_vec(
        &chunks.iter().map(Identity::of).collect::<Vec<_>>(),
    )?)
}

impl RagStore {
    pub(crate) fn save_chunks(
        &self,
        meta: &DocMetadata,
        content: &str,
        chunks: &mut [DocChunk],
        hash: &str,
        now: i64,
        expected: Option<u64>,
    ) -> Result<(DocMetadata, usize), RagError> {
        let tx = self.db.begin_read()?;
        let manifest = tx.open_table(MANIFEST)?;
        let old: Vec<Identity> = match manifest.get(meta.id.as_str())? {
            Some(data) => rmp_serde::from_slice(data.value())?,
            None => self
                .get_chunks_for_doc(&meta.id)?
                .iter()
                .map(Identity::of)
                .collect(),
        };
        let mut lookup = HashMap::<_, VecDeque<_>>::new();
        for item in old {
            lookup.entry(item.input).or_default().push_back(item);
        }
        let mut unchanged = HashSet::new();
        let mut updated = Vec::with_capacity(chunks.len());
        for chunk in chunks.iter_mut() {
            let mut item = Identity::of(chunk);
            if let Some(previous) = lookup.get_mut(&item.input).and_then(VecDeque::pop_front) {
                if item.position == previous.position {
                    unchanged.insert(previous.id.clone());
                }
                chunk.id = previous.id;
                item.id.clone_from(&chunk.id);
            }
            updated.push(item);
        }
        drop(manifest);
        drop(tx);
        self.persist_chunks(
            &meta.id,
            content,
            chunks,
            hash,
            now,
            expected.or(Some(meta.version)),
            &unchanged,
            &rmp_serde::to_vec(&updated)?,
        )
    }
}
