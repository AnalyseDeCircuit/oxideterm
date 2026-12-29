// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::ChartConfig;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, fs, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiDashboardCard {
    pub id: String,
    pub db_key: String,
    pub title: String,
    pub sql: String,
    pub config: ChartConfig,
    pub created_at: i64,
}

#[derive(Clone, Default)]
pub struct BiDashboardStore {
    storage_path: Option<PathBuf>,
    cards: Vec<BiDashboardCard>,
}

impl BiDashboardStore {
    pub fn load(storage_path: PathBuf) -> Result<Self> {
        let cards = match fs::read(&storage_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            storage_path: Some(storage_path),
            cards,
        })
    }
    pub fn in_memory() -> Self {
        Self::default()
    }
    pub fn cards_for_db(&self, db_key: &str) -> Vec<&BiDashboardCard> {
        self.cards.iter().filter(|c| c.db_key == db_key).collect()
    }
    pub fn upsert(&mut self, card: BiDashboardCard) -> Result<()> {
        ensure!(
            !card.id.trim().is_empty() && !card.db_key.trim().is_empty(),
            "sqlite.work.empty"
        );
        let mut next = self.cards.clone();
        next.retain(|c| c.id != card.id);
        next.push(card);
        next.sort_by_key(|c| Reverse(c.created_at));
        self.save(next)
    }
    pub fn delete(&mut self, id: &str) -> Result<bool> {
        let mut next = self.cards.clone();
        next.retain(|c| c.id != id);
        if next.len() == self.cards.len() {
            return Ok(false);
        }
        self.save(next)?;
        Ok(true)
    }
    fn save(&mut self, next: Vec<BiDashboardCard>) -> Result<()> {
        if let Some(path) = &self.storage_path {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            oxideterm_atomic_file::durable_write(path, &serde_json::to_vec_pretty(&next)?)?;
        }
        self.cards = next;
        Ok(())
    }
}
