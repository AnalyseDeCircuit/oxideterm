use super::*;
use redb::WriteTransaction;

// Ordinals are monotonically allocated, so deletion never renumbers the suffix.
pub(super) const MEMBERS: TableDefinition<(&str, u64), &str> =
    TableDefinition::new("collection_members");
const SLOTS: TableDefinition<&str, u64> = TableDefinition::new("document_ordinal");
const SIZES: TableDefinition<&str, (u64, u64)> = TableDefinition::new("collection_size_next");
const HASHES: TableDefinition<(&str, &str), u64> =
    TableDefinition::new("collection_content_counts");

pub(super) fn init(tx: &WriteTransaction) -> Result<(), RagError> {
    tx.open_table(MEMBERS)?;
    tx.open_table(SLOTS)?;
    tx.open_table(SIZES)?;
    tx.open_table(HASHES)?;
    // Consume the previous ordered lists atomically with publishing the new indexes.
    let legacy = tx.open_table(COLLECTION_DOCS_TABLE)?;
    if legacy.is_empty()? {
        return Ok(());
    }
    let meta = tx.open_table(DOC_METADATA_TABLE)?;
    for row in legacy.iter()? {
        let (collection, bytes) = row?;
        let ids: Vec<String> = rmp_serde::from_slice(bytes.value())?;
        for id in ids {
            let Some(data) = meta.get(id.as_str())? else {
                continue;
            };
            let doc: DocMetadata = rmp_serde::from_slice(data.value())?;
            if doc.collection_id == collection.value() {
                add(tx, &doc, false)?;
            }
        }
    }
    drop(legacy);
    tx.delete_table(COLLECTION_DOCS_TABLE)?;
    Ok(())
}

pub(super) fn adjust(
    tx: &WriteTransaction,
    collection: &str,
    hash: &str,
    add: bool,
    unique: bool,
) -> Result<(), RagError> {
    if hash.is_empty() {
        return Ok(());
    }
    let mut hashes = tx.open_table(HASHES)?;
    let key = (collection, hash);
    let count = hashes.get(key)?.map_or(0, |v| v.value());
    if add {
        if unique && count != 0 {
            return Err(RagError::DuplicateDocument(hash.chars().take(8).collect()));
        }
        hashes.insert(key, count + 1)?;
    } else if count <= 1 {
        hashes.remove(key)?;
    } else {
        hashes.insert(key, count - 1)?;
    }
    Ok(())
}

pub(super) fn add(tx: &WriteTransaction, doc: &DocMetadata, unique: bool) -> Result<(), RagError> {
    let collection = doc.collection_id.as_str();
    let id = doc.id.as_str();
    let mut sizes = tx.open_table(SIZES)?;
    let (count, next) = sizes.get(collection)?.map_or((0, 0), |v| v.value());
    if tx.open_table(SLOTS)?.insert(id, next)?.is_some() {
        return Err(RagError::InvalidInput("Document ID already exists".into()));
    }
    tx.open_table(MEMBERS)?.insert((collection, next), id)?;
    sizes.insert(collection, (count + 1, next + 1))?;
    adjust(tx, collection, &doc.content_hash, true, unique)
}

pub(super) fn remove(tx: &WriteTransaction, doc: &DocMetadata) -> Result<(), RagError> {
    let collection = doc.collection_id.as_str();
    let slot = tx
        .open_table(SLOTS)?
        .remove(doc.id.as_str())?
        .ok_or_else(|| RagError::DocumentNotFound(doc.id.clone()))?
        .value();
    tx.open_table(MEMBERS)?.remove((collection, slot))?;
    let mut sizes = tx.open_table(SIZES)?;
    let (count, next) = sizes
        .get(collection)?
        .ok_or_else(|| RagError::CollectionNotFound(collection.into()))?
        .value();
    if count == 1 {
        sizes.remove(collection)?;
    } else {
        sizes.insert(collection, (count - 1, next))?;
    }
    adjust(tx, collection, &doc.content_hash, false, false)
}

impl RagStore {
    pub fn check_content_hash_exists(
        &self,
        collection: &str,
        hash: &str,
    ) -> Result<bool, RagError> {
        let tx = self.db.begin_read()?;
        Ok(tx.open_table(HASHES)?.get((collection, hash))?.is_some())
    }

    pub fn get_collection_doc_ids(&self, id: &str) -> Result<Vec<String>, RagError> {
        let tx = self.db.begin_read()?;
        let members = tx.open_table(MEMBERS)?;
        members
            .range((id, 0)..=(id, u64::MAX))?
            .map(|row| Ok(row?.1.value().to_owned()))
            .collect()
    }

    pub(crate) fn document_page(
        &self,
        id: &str,
        offset: usize,
        limit: Option<usize>,
    ) -> Result<crate::rag_model::PaginatedDocuments, RagError> {
        let tx = self.db.begin_read()?;
        let (count, next) = tx.open_table(SIZES)?.get(id)?.map_or((0, 0), |v| v.value());
        let total = count as usize;
        let start = offset.min(total);
        let take = limit.unwrap_or(total).min(total - start);
        let mut documents = Vec::with_capacity(take);
        let members = tx.open_table(MEMBERS)?;
        let meta = tx.open_table(DOC_METADATA_TABLE)?;
        // A dense collection can seek directly. With holes, walk from the closer end.
        let dense = count == next;
        let first = if dense { start as u64 } else { 0 };
        let mut rows = members.range((id, first)..=(id, u64::MAX))?;
        let reverse = !dense && total - start - take < start;
        if !dense {
            let skip = if reverse { total - start - take } else { start };
            for _ in 0..skip {
                if reverse {
                    rows.next_back()
                } else {
                    rows.next()
                }
                .transpose()?;
            }
        }
        for _ in 0..take {
            let Some((_, doc)) = (if reverse {
                rows.next_back()
            } else {
                rows.next()
            })
            .transpose()?
            else {
                break;
            };
            if let Some(data) = meta.get(doc.value())? {
                documents.push(crate::rag::document_response(rmp_serde::from_slice(
                    data.value(),
                )?));
            }
        }
        if reverse {
            documents.reverse();
        }
        Ok(crate::rag_model::PaginatedDocuments { documents, total })
    }
}
