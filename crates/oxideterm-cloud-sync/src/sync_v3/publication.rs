// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use anyhow::{Result, bail};
use oxideterm_connections::oxide_file::{
    OxideBatchDecryptionContext, OxideBatchEncryptionContext, OxideDocumentKind,
    open_oxide_document, seal_oxide_document,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{PendingPublication, ReplicaSnapshot, SyncReplica};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub(super) enum PublicationSchema {
    #[default]
    V3 = 3,
    V4 = 4,
}

impl From<PublicationSchema> for u32 {
    fn from(schema: PublicationSchema) -> Self {
        schema as u32
    }
}

impl TryFrom<u32> for PublicationSchema {
    type Error = &'static str;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            3 => Ok(Self::V3),
            4 => Ok(Self::V4),
            _ => Err("Unsupported cloud sync schema"),
        }
    }
}

impl PublicationSchema {
    fn suffix(self) -> &'static str {
        match self {
            Self::V3 => ".oxide",
            // Released V3 readers enumerate only names ending in .oxide.
            Self::V4 => ".oxide-v4",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::V3, Self::V4]
            .into_iter()
            .find(|schema| name.ends_with(schema.suffix()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct PublicationId {
    pub writer: Uuid,
    pub sequence: u64,
    pub digest: String,
    #[serde(default)]
    pub(super) schema: PublicationSchema,
}

impl PublicationId {
    pub(crate) fn format_name(&self) -> &'static str {
        match self.schema {
            PublicationSchema::V3 => "oxide-sync-v3",
            PublicationSchema::V4 => "oxide-sync-v4",
        }
    }

    pub fn path(&self) -> String {
        format!(
            "sync-v3/{}/{}-{}{}",
            self.writer,
            self.sequence,
            self.digest,
            self.schema.suffix()
        )
    }

    pub(crate) fn has_known_suffix(name: &str) -> bool {
        PublicationSchema::from_name(name).is_some()
    }

    pub fn parse(path: &str) -> Result<Self> {
        let parts = path.split('/').collect::<Vec<_>>();
        if parts.len() != 3 || parts[0] != "sync-v3" {
            bail!("Invalid sync publication path");
        }
        let writer = Uuid::parse_str(parts[1])
            .map_err(|_| anyhow::anyhow!("Invalid sync writer identity"))?;
        let schema = PublicationSchema::from_name(parts[2])
            .ok_or_else(|| anyhow::anyhow!("Invalid sync publication filename"))?;
        let (sequence, digest) = parts[2]
            .strip_suffix(schema.suffix())
            .and_then(|name| name.split_once('-'))
            .ok_or_else(|| anyhow::anyhow!("Invalid sync publication filename"))?;
        let sequence = sequence
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid sync publication sequence"))?;
        if writer.is_nil()
            || sequence == 0
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            bail!("Invalid sync publication identity");
        }
        let id = Self {
            writer,
            sequence,
            digest: digest.into(),
            schema,
        };
        if id.path() != path {
            bail!("Noncanonical sync publication path");
        }
        Ok(id)
    }
}

#[derive(Serialize, Deserialize)]
pub struct PublishedReplica {
    schema: PublicationSchema,
    pub writer: Uuid,
    pub sequence: u64,
    pub created_at_ms: i64,
    pub snapshot: ReplicaSnapshot,
}

impl PublishedReplica {
    pub fn encode(
        writer: Uuid,
        sequence: u64,
        snapshot: ReplicaSnapshot,
        context: &OxideBatchEncryptionContext,
    ) -> Result<PendingPublication> {
        if writer.is_nil() || sequence == 0 {
            bail!("Invalid sync publication identity");
        }
        let publication = Self {
            schema: snapshot.schema,
            writer,
            sequence,
            created_at_ms: chrono::Utc::now().timestamp_millis(),
            snapshot,
        };
        let plaintext = Zeroizing::new(
            rmp_serde::to_vec_named(&publication)
                .map_err(|_| anyhow::anyhow!("Cannot encode cloud sync snapshot"))?,
        );
        let bytes = seal_oxide_document(OxideDocumentKind::SyncSnapshot, &plaintext, context)?;
        if bytes.len() > crate::MAX_REMOTE_SNAPSHOT_BYTES {
            bail!("Cloud sync snapshot exceeds the size limit");
        }
        let id = PublicationId {
            writer,
            sequence,
            digest: super::model::content_digest(&bytes),
            schema: publication.schema,
        };
        Ok(PendingPublication {
            path: id.path(),
            bytes,
        })
    }

    pub fn decode(
        id: &PublicationId,
        bytes: &[u8],
        context: &mut OxideBatchDecryptionContext,
    ) -> Result<Self> {
        if bytes.len() > crate::MAX_REMOTE_SNAPSHOT_BYTES
            || super::model::content_digest(bytes) != id.digest
        {
            bail!("Cloud sync snapshot size or digest mismatch");
        }
        let plaintext = open_oxide_document(bytes, OxideDocumentKind::SyncSnapshot, context)?;
        let publication: Self = rmp_serde::from_slice(&plaintext)
            .map_err(|_| anyhow::anyhow!("Invalid cloud sync snapshot"))?;
        if publication.schema != id.schema
            || publication.schema != publication.snapshot.schema
            || publication.writer != id.writer
            || publication.sequence != id.sequence
        {
            bail!("Cloud sync publication identity mismatch");
        }
        SyncReplica::load(publication.snapshot.clone(), publication.writer)?;
        Ok(publication)
    }
}
