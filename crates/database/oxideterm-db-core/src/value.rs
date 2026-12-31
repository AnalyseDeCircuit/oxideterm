// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum DbValue {
    Null,
    Bool(bool),
    Integer(i64),
    Real(f64),
    /// Exact numeric representation for DECIMAL / NUMERIC / BIGINT(>i64) / UUID.
    Decimal(String),
    Text(String),
    /// Validated or engine-typed JSON/JSONB payload.
    Json(String),
    /// ISO-8601 / RFC-3339 or engine-formatted date/time/timestamp/interval.
    Temporal {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtype: Option<String>,
    },
    /// Wire encoding uses base64 in JSON-RPC; local backends pass raw Vec<u8>.
    Blob(#[serde(with = "base64_bytes")] Vec<u8>),
    /// Placeholder for oversized text/blob cells; fetched on demand via `db.cell.read`.
    Deferred {
        bytes: u64,
        blob: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
}

impl DbValue {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "NULL",
            Self::Bool(_) => "BOOLEAN",
            Self::Integer(_) => "INTEGER",
            Self::Real(_) => "REAL",
            Self::Decimal(_) => "DECIMAL",
            Self::Text(_) | Self::Deferred { blob: false, .. } => "TEXT",
            Self::Json(_) => "JSON",
            Self::Temporal { .. } => "TEMPORAL",
            Self::Blob(_) | Self::Deferred { blob: true, .. } => "BLOB",
        }
    }

    pub fn byte_len(&self) -> u64 {
        match self {
            Self::Null => 0,
            Self::Bool(_) => 1,
            Self::Integer(_) | Self::Real(_) => 8,
            Self::Decimal(s) | Self::Text(s) | Self::Json(s) | Self::Temporal { text: s, .. } => {
                s.len() as u64
            }
            Self::Blob(bytes) => bytes.len() as u64,
            Self::Deferred { bytes, .. } => *bytes,
        }
    }

    pub fn display_raw(&self) -> String {
        match self {
            Self::Null => "NULL".into(),
            Self::Bool(v) => v.to_string(),
            Self::Integer(v) => v.to_string(),
            Self::Real(v) => v.to_string(),
            Self::Decimal(s) | Self::Text(s) | Self::Json(s) | Self::Temporal { text: s, .. } => {
                s.clone()
            }
            Self::Blob(bytes) => hex_simd::encode_to_string(bytes, hex_simd::AsciiCase::Upper),
            Self::Deferred { bytes, preview, .. } => preview
                .clone()
                .unwrap_or_else(|| format!("⟨{} · {bytes} B⟩", self.type_name())),
        }
    }
}

mod base64_bytes {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use std::borrow::Cow;

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let encoded = Cow::<str>::deserialize(deserializer)?;
        STANDARD
            .decode(encoded.as_bytes())
            .map_err(D::Error::custom)
    }
}
