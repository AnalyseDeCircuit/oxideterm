// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::model::SqliteSchemaOverview;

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
    let needle = prefix_lower.as_bytes();
    let name = candidate.as_bytes();
    if name.eq_ignore_ascii_case(needle) {
        return None;
    }
    if name
        .get(..needle.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(needle))
    {
        Some(0)
    } else if name
        .windows(needle.len())
        .any(|part| part.eq_ignore_ascii_case(needle))
    {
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
    // Catalog identifiers are unique within their SQLite namespace. Rank borrowed
    // candidates, retaining source order for identical labels from different tables.
    type Rank<'a> = (u8, u8, usize, &'a str);
    let mut ranked: Vec<(Rank<'_>, SqlCompletionItem)> = Vec::new();
    let limit = limit.max(1);
    fn offer<'a>(
        ranked: &mut Vec<(Rank<'a>, SqlCompletionItem)>,
        limit: usize,
        prefix: &str,
        group: u8,
        name: &'a str,
        kind: SqlCompletionKind,
        detail: impl FnOnce() -> Option<String>,
    ) {
        let Some(score) = match_score(name, prefix) else {
            return;
        };
        let rank = (score, group, name.len(), name);
        let pos = ranked.partition_point(|(k, _)| *k <= rank);
        if pos >= limit {
            return;
        }
        if ranked.len() == limit {
            ranked.pop();
        }
        ranked.insert(
            pos,
            (
                rank,
                SqlCompletionItem {
                    label: name.to_owned(),
                    insert_text: name.to_owned(),
                    kind,
                    detail: detail(),
                },
            ),
        );
    }
    let entries = schema.tables.iter().chain(&schema.views);
    if let Some(qual) = qualifier {
        if let Some(entry) = entries
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(qual))
        {
            for col in &entry.columns {
                offer(
                    &mut ranked,
                    limit,
                    &prefix_lower,
                    0,
                    &col.name,
                    SqlCompletionKind::Column,
                    || Some(format!("{}.{} ({})", entry.name, col.name, col.data_type)),
                );
            }
        }
    } else {
        for entry in &schema.tables {
            offer(
                &mut ranked,
                limit,
                &prefix_lower,
                0,
                &entry.name,
                SqlCompletionKind::Table,
                || {
                    Some(
                        entry
                            .row_count
                            .map(|n| format!("{n} rows"))
                            .unwrap_or_else(|| "table".into()),
                    )
                },
            );
        }
        for entry in &schema.views {
            offer(
                &mut ranked,
                limit,
                &prefix_lower,
                1,
                &entry.name,
                SqlCompletionKind::View,
                || Some("view".into()),
            );
        }
        for entry in entries {
            for col in &entry.columns {
                offer(
                    &mut ranked,
                    limit,
                    &prefix_lower,
                    2,
                    &col.name,
                    SqlCompletionKind::Column,
                    || Some(format!("{} · {}", entry.name, col.data_type)),
                );
            }
        }
        for &kw in SQL_KEYWORDS {
            offer(
                &mut ranked,
                limit,
                &prefix_lower,
                3,
                kw,
                SqlCompletionKind::Keyword,
                || None,
            );
        }
        for &(func, category) in SQL_FUNCTIONS {
            offer(
                &mut ranked,
                limit,
                &prefix_lower,
                4,
                func,
                SqlCompletionKind::Function,
                || Some(category.into()),
            );
        }
    }
    if ranked.is_empty() {
        return None;
    }
    let items = ranked.into_iter().map(|(_, item)| item).collect();
    Some(SqlCompletionResult {
        replace_start: start,
        replace_end: cursor,
        items,
    })
}
