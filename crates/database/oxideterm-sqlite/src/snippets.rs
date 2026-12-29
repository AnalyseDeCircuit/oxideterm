// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlSnippet {
    pub id: String,
    pub title: String,
    pub sql: String,
    pub folder: Option<String>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlSnippetLibraryData {
    #[serde(default)]
    pub entries: Vec<SqlSnippet>,
}

#[derive(Clone, Default)]
pub struct SqlSnippetStore {
    storage_path: Option<PathBuf>,
    data: SqlSnippetLibraryData,
}

impl SqlSnippetStore {
    pub fn load(storage_path: PathBuf) -> Result<Self> {
        let data = match std::fs::read(&storage_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SqlSnippetLibraryData::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            storage_path: Some(storage_path),
            data,
        })
    }

    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[SqlSnippet] {
        &self.data.entries
    }

    pub fn upsert(&mut self, snippet: SqlSnippet) -> Result<()> {
        anyhow::ensure!(!snippet.id.trim().is_empty(), "sqlite.work.empty");
        let mut next = self.data.clone();
        next.entries.retain(|entry| entry.id != snippet.id);
        next.entries.push(snippet);
        next.entries
            .sort_by_key(|entry| std::cmp::Reverse(entry.updated_at));
        self.save(next)
    }

    pub fn delete(&mut self, id: &str) -> Result<bool> {
        let mut next = self.data.clone();
        next.entries.retain(|entry| entry.id != id);
        if next.entries.len() == self.entries().len() {
            return Ok(false);
        }
        self.save(next)?;
        Ok(true)
    }

    fn save(&mut self, next: SqlSnippetLibraryData) -> Result<()> {
        if let Some(path) = &self.storage_path {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            oxideterm_atomic_file::durable_write(path, &serde_json::to_vec_pretty(&next)?)?;
        }
        self.data = next;
        Ok(())
    }
}
