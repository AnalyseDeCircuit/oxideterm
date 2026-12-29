// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::model::SqliteSchemaOverview;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlCompletionKind {
    Table,
    View,
    Column,
    Keyword,
    Function,
}

impl SqlCompletionKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Table => "TBL",
            Self::View => "VIEW",
            Self::Column => "COL",
            Self::Keyword => "KW",
            Self::Function => "FN",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlCompletionItem {
    pub label: String,
    pub insert_text: String,
    pub detail: Option<String>,
    pub kind: SqlCompletionKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlCompletionResult {
    /// Byte range `[replace_start, replace_end)` inside the SQL buffer that the
    /// chosen completion should replace.
    pub replace_start: usize,
    pub replace_end: usize,
    pub items: Vec<SqlCompletionItem>,
}

const SQL_KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS",
    "NULL",
    "LIKE",
    "GLOB",
    "BETWEEN",
    "ORDER BY",
    "GROUP BY",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "DISTINCT",
    "AS",
    "JOIN",
    "LEFT JOIN",
    "INNER JOIN",
    "CROSS JOIN",
    "ON",
    "UNION",
    "UNION ALL",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "CREATE TABLE",
    "CREATE INDEX",
    "ALTER TABLE",
    "DROP TABLE",
    "PRAGMA",
    "EXPLAIN QUERY PLAN",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "ASC",
    "DESC",
    "WITH",
];

const SQL_FUNCTIONS: &[(&str, &str)] = &[
    ("COUNT(*)", "aggregate"),
    ("SUM(", "aggregate"),
    ("AVG(", "aggregate"),
    ("MIN(", "aggregate"),
    ("MAX(", "aggregate"),
    ("GROUP_CONCAT(", "aggregate"),
    ("COALESCE(", "scalar"),
    ("IFNULL(", "scalar"),
    ("NULLIF(", "scalar"),
    ("LENGTH(", "text"),
    ("LOWER(", "text"),
    ("UPPER(", "text"),
    ("SUBSTR(", "text"),
    ("TRIM(", "text"),
    ("REPLACE(", "text"),
    ("TYPEOF(", "scalar"),
    ("DATETIME(", "datetime"),
    ("DATE(", "datetime"),
    ("STRFTIME(", "datetime"),
    ("JSON_EXTRACT(", "json"),
    ("JSON_EACH(", "json"),
    ("SQLITE_VERSION()", "meta"),
];

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn match_score(candidate: &str, prefix_lower: &str) -> Option<u8> {
    if prefix_lower.is_empty() {
        return Some(2);
    }
    let lower = candidate.to_ascii_lowercase();
    if lower == prefix_lower {
        return None; // Already typed completely.
    }
    if lower.starts_with(prefix_lower) {
        Some(0)
    } else if lower.contains(prefix_lower) {
        Some(1)
    } else {
        None
    }
}

/// Computes schema-aware SQL completion suggestions at `cursor_byte` inside `sql`.
///
/// Supports both bare identifier prefixes (tables, views, columns, keywords, functions)
/// and dot-qualified column lookup (`users.em|` -> columns of `users`).
pub fn complete_sql(
    sql: &str,
    cursor_byte: usize,
    schema: &SqliteSchemaOverview,
    explicit: bool,
    limit: usize,
) -> Option<SqlCompletionResult> {
    let cursor = cursor_byte.min(sql.len());
    if !sql.is_char_boundary(cursor) {
        return None;
    }
    let bytes = sql.as_bytes();
    let mut start = cursor;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let prefix = &sql[start..cursor];

    // Check for `table_or_alias.col_prefix` qualifier immediately preceding the token.
    let qualifier = if start > 0 && bytes[start - 1] == b'.' {
        let dot = start - 1;
        let mut q_start = dot;
        while q_start > 0 && is_ident_byte(bytes[q_start - 1]) {
            q_start -= 1;
        }
        (q_start < dot).then(|| &sql[q_start..dot])
    } else {
        None
    };

    if !explicit && prefix.is_empty() && qualifier.is_none() {
        return None;
    }

    let prefix_lower = prefix.to_ascii_lowercase();
    let mut ranked: Vec<(u8, u8, SqlCompletionItem)> = Vec::new();

    if let Some(qual) = qualifier {
        let matched_entry = schema
            .tables
            .iter()
            .chain(schema.views.iter())
            .find(|entry| entry.name.eq_ignore_ascii_case(qual));
        if let Some(entry) = matched_entry {
            for col in &entry.columns {
                if let Some(score) = match_score(&col.name, &prefix_lower) {
                    ranked.push((
                        score,
                        0,
                        SqlCompletionItem {
                            label: col.name.clone(),
                            insert_text: col.name.clone(),
                            detail: Some(format!(
                                "{}.{} ({})",
                                entry.name, col.name, col.data_type
                            )),
                            kind: SqlCompletionKind::Column,
                        },
                    ));
                }
            }
        }
    } else {
        let mut seen = HashSet::new();

        for table in &schema.tables {
            if let Some(score) = match_score(&table.name, &prefix_lower)
                && seen.insert((0u8, table.name.to_ascii_lowercase()))
            {
                let detail = table
                    .row_count
                    .map(|n| format!("{n} rows"))
                    .or_else(|| Some("table".to_string()));
                ranked.push((
                    score,
                    0,
                    SqlCompletionItem {
                        label: table.name.clone(),
                        insert_text: table.name.clone(),
                        detail,
                        kind: SqlCompletionKind::Table,
                    },
                ));
            }
        }

        for view in &schema.views {
            if let Some(score) = match_score(&view.name, &prefix_lower)
                && seen.insert((1u8, view.name.to_ascii_lowercase()))
            {
                ranked.push((
                    score,
                    1,
                    SqlCompletionItem {
                        label: view.name.clone(),
                        insert_text: view.name.clone(),
                        detail: Some("view".to_string()),
                        kind: SqlCompletionKind::View,
                    },
                ));
            }
        }

        for entry in schema.tables.iter().chain(schema.views.iter()) {
            for col in &entry.columns {
                if let Some(score) = match_score(&col.name, &prefix_lower)
                    && seen.insert((
                        2u8,
                        format!(
                            "{}.{}",
                            entry.name.to_ascii_lowercase(),
                            col.name.to_ascii_lowercase()
                        ),
                    ))
                {
                    ranked.push((
                        score,
                        2,
                        SqlCompletionItem {
                            label: col.name.clone(),
                            insert_text: col.name.clone(),
                            detail: Some(format!("{} · {}", entry.name, col.data_type)),
                            kind: SqlCompletionKind::Column,
                        },
                    ));
                }
            }
        }

        for &kw in SQL_KEYWORDS {
            if let Some(score) = match_score(kw, &prefix_lower) {
                ranked.push((
                    score,
                    3,
                    SqlCompletionItem {
                        label: kw.to_string(),
                        insert_text: kw.to_string(),
                        detail: None,
                        kind: SqlCompletionKind::Keyword,
                    },
                ));
            }
        }

        for &(func, category) in SQL_FUNCTIONS {
            if let Some(score) = match_score(func, &prefix_lower) {
                ranked.push((
                    score,
                    4,
                    SqlCompletionItem {
                        label: func.to_string(),
                        insert_text: func.to_string(),
                        detail: Some(category.to_string()),
                        kind: SqlCompletionKind::Function,
                    },
                ));
            }
        }
    }

    if ranked.is_empty() {
        return None;
    }

    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.label.len().cmp(&b.2.label.len()))
            .then_with(|| a.2.label.cmp(&b.2.label))
    });

    let items = ranked
        .into_iter()
        .take(limit.max(1))
        .map(|(_, _, item)| item)
        .collect();

    Some(SqlCompletionResult {
        replace_start: start,
        replace_end: cursor,
        items,
    })
}
