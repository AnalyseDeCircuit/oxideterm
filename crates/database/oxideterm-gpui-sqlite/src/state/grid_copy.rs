// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use anyhow::{Context as _, ensure};
use oxideterm_gpui_datagrid::append_tsv_field;
use oxideterm_sqlite::{SqliteResultSet, quote_sqlite_ident};
use std::{borrow::Cow, ops::RangeInclusive};

enum Format {
    Tsv,
    Json,
    Insert,
}

// A display snapshot intentionally omits large values. Resolve only requested
// cells against the same page and edit batch, never by replaying arbitrary SQL.
struct GridCopy {
    table: String,
    page: Arc<SqliteResultSet>,
    edits: PendingEditBatch,
    rows: RangeInclusive<usize>,
    columns: Vec<usize>,
    loaded: Option<(usize, usize, SqliteValue)>,
    format: Format,
}

fn clipboard_text(value: &SqliteValue) -> Cow<'_, str> {
    match value {
        SqliteValue::Text(text) => Cow::Borrowed(text),
        SqliteValue::Blob(bytes) => {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            let mut hex = String::with_capacity(2 + bytes.len() * 2);
            hex.push_str("0x");
            for &b in bytes {
                hex.push(HEX[(b >> 4) as usize] as char);
                hex.push(HEX[(b & 15) as usize] as char);
            }
            Cow::Owned(hex)
        }
        _ => Cow::Owned(value.display_raw()),
    }
}

impl GridCopy {
    fn render(self, db: &SqliteDatabase) -> Result<String> {
        const LIMIT: usize = 64 * 1024 * 1024;
        let mut output = String::new();
        let multiple = self.rows.start() != self.rows.end() || self.columns.len() > 1;
        let lookup = self.edits.grid_lookup();
        let mut object = serde_json::Map::new();
        if matches!(self.format, Format::Insert) {
            let names = self
                .columns
                .iter()
                .map(|&c| quote_sqlite_ident(&self.page.columns[c]))
                .collect::<Vec<_>>()
                .join(", ");
            output = format!(
                "INSERT INTO {} ({names}) VALUES (",
                quote_sqlite_ident(&self.table)
            );
        }
        let mut budget = LIMIT;
        for (index, row) in self.rows.enumerate() {
            let values = self.page.rows.get(row).context("sqlite.work.conflict")?;
            let identity = self.page.identities.get(row).and_then(Option::as_deref);
            let changes = identity.and_then(&lookup).map(|(_, values)| values);
            let mut fetched = None;
            if index > 0 {
                output.push('\n');
            }
            for (i, &col) in self.columns.iter().enumerate() {
                let name = &self.page.columns[col];
                let mut value = changes
                    .and_then(|m| m.get(name))
                    .or_else(|| values.get(col))
                    .context("sqlite.work.conflict")?;
                if matches!(value, SqliteValue::Deferred { .. }) {
                    if let Some(key) = identity {
                        if fetched.is_none() {
                            fetched = Some(db.read_row(key)?);
                        }
                        value = fetched
                            .as_ref()
                            .and_then(|r| r.get(col))
                            .context("sqlite.work.conflict")?;
                    } else {
                        value = self
                            .loaded
                            .as_ref()
                            .filter(|(r, c, _)| (*r, *c) == (row, col))
                            .map(|(_, _, v)| v)
                            .context("sqlite.work.limit")?;
                    }
                }
                ensure!(
                    !matches!(value, SqliteValue::Deferred { .. }),
                    "sqlite.work.limit"
                );
                let size = if matches!(value, SqliteValue::Blob(_)) {
                    value.byte_len() * 2 + 2
                } else {
                    value.byte_len()
                };
                budget = budget.checked_sub(size).context("sqlite.work.limit")?;
                match self.format {
                    Format::Tsv => {
                        if i > 0 {
                            output.push('\t');
                        }
                        append_tsv_field(&mut output, &clipboard_text(value), multiple);
                    }
                    Format::Json => {
                        let field = match value {
                            SqliteValue::Null => serde_json::Value::Null,
                            SqliteValue::Integer(n) => (*n).into(),
                            SqliteValue::Real(n) => (*n).into(),
                            _ => serde_json::Value::String(clipboard_text(value).into_owned()),
                        };
                        ensure!(
                            object.insert(name.clone(), field).is_none(),
                            "sqlite.work.conflict"
                        );
                    }
                    Format::Insert => {
                        if i > 0 {
                            output.push_str(", ");
                        }
                        output.push_str(&value.sql_literal());
                    }
                }
                ensure!(output.len() <= LIMIT, "sqlite.work.limit");
            }
        }
        match self.format {
            Format::Json => output = serde_json::to_string_pretty(&object)?,
            Format::Insert => output.push_str(");"),
            Format::Tsv => {}
        }
        ensure!(output.len() <= LIMIT, "sqlite.work.limit");
        Ok(output)
    }
}

impl SqliteWorkbenchEntity {
    pub(super) fn copy_grid_selection(
        &mut self,
        id: TabId,
        inner: u64,
        is_table: bool,
        rows: RangeInclusive<usize>,
        columns: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        self.copy_grid(
            id,
            inner,
            is_table,
            rows,
            Some(columns),
            Format::Tsv,
            false,
            cx,
        );
    }

    pub fn copy_grid_cell_value(
        &mut self,
        id: TabId,
        inner: u64,
        is_table: bool,
        row: usize,
        col: usize,
        cx: &mut Context<Self>,
    ) {
        self.copy_grid(
            id,
            inner,
            is_table,
            row..=row,
            Some(vec![col]),
            Format::Tsv,
            true,
            cx,
        );
    }

    pub fn copy_grid_row_json(
        &mut self,
        id: TabId,
        inner: u64,
        is_table: bool,
        row: usize,
        cx: &mut Context<Self>,
    ) {
        self.copy_grid(id, inner, is_table, row..=row, None, Format::Json, true, cx);
    }

    pub fn copy_grid_row_insert_sql(
        &mut self,
        id: TabId,
        inner: u64,
        is_table: bool,
        row: usize,
        cx: &mut Context<Self>,
    ) {
        self.copy_grid(
            id,
            inner,
            is_table,
            row..=row,
            None,
            Format::Insert,
            true,
            cx,
        );
    }

    fn copy_grid(
        &mut self,
        id: TabId,
        inner: u64,
        is_table: bool,
        rows: RangeInclusive<usize>,
        columns: Option<Vec<usize>>,
        format: Format,
        notice: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .sessions
            .get(&id)
            .filter(|s| s.busy.is_none() && s.active_inner_tab == Some(inner))
        else {
            return;
        };
        let Some(tab) = session.active_tab() else {
            return;
        };
        let (table, page, edits, hidden) = match (&tab.kind, is_table) {
            (InnerTabKind::Table(t), true) => (
                t.table_name.clone(),
                t.result.clone(),
                t.pending_edits.grid_changes(),
                Some(&t.hidden_columns),
            ),
            (InnerTabKind::Query(q), false) => (
                "query_result".into(),
                q.result.clone(),
                PendingEditBatch::default(),
                None,
            ),
            _ => return,
        };
        let Some(page) = page else {
            return;
        };
        let mut columns = columns.unwrap_or_else(|| (0..page.columns.len()).collect());
        columns.retain(|&col| {
            page.columns
                .get(col)
                .is_some_and(|name| hidden.is_none_or(|h| !h.contains(name.as_str())))
        });
        if columns.is_empty() || rows.is_empty() || *rows.end() >= page.rows.len() {
            return;
        }
        let loaded = session
            .selected_cell
            .as_ref()
            .filter(|s| {
                !is_table
                    && s.inner_tab_id == inner
                    && rows.contains(&s.row_index)
                    && columns.contains(&s.col_index)
                    && matches!(
                        page.rows[s.row_index].get(s.col_index),
                        Some(SqliteValue::Deferred { .. })
                    )
            })
            .map(|s| (s.row_index, s.col_index, s.value.clone()));
        let copy = GridCopy {
            table,
            page: page.clone(),
            edits,
            rows,
            columns,
            loaded,
            format,
        };
        let sequence = cx.clipboard_sequence_number();
        self.submit(
            id,
            move |db| copy.render(db),
            move |this, id, text, cx| {
                let current = this
                    .sessions
                    .get(&id)
                    .and_then(|s| s.active_tab())
                    .filter(|t| t.id == inner)
                    .and_then(|t| match &t.kind {
                        InnerTabKind::Table(t) => t.result.as_ref(),
                        InnerTabKind::Query(q) => q.result.as_ref(),
                        _ => None,
                    });
                if sequence != cx.clipboard_sequence_number()
                    || !current.is_some_and(|r| Arc::ptr_eq(r, &page))
                {
                    return;
                }
                if notice {
                    this.copy_plain_text(text, "sqlite.notify.copied", cx);
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_copy_resolves_staged_cells_and_complete_blobs_without_writing() {
        let db = SqliteDatabase::open_in_memory().unwrap();
        db.execute_sql("CREATE TABLE t(id INTEGER PRIMARY KEY, label TEXT, data BLOB); INSERT INTO t VALUES(1,'original',zeroblob(300000));").unwrap();
        let page = Arc::new(
            db.browse_table(&SqliteTableBrowseRequest {
                table: "t".into(),
                where_clause: None,
                sort_column: None,
                sort_direction: SqliteSortDirection::Asc,
                offset: 0,
                limit: 10,
            })
            .unwrap(),
        );
        let key = page.identities[0].clone().unwrap();
        let mut changes = PendingEditBatch::default();
        changes.stage_cell_update(
            key.clone(),
            "label".into(),
            SqliteValue::Text("new\tvalue".into()),
        );
        let copy = |format, columns| {
            GridCopy {
                table: "t".into(),
                page: page.clone(),
                edits: changes.grid_changes(),
                rows: 0..=0,
                columns,
                loaded: None,
                format,
            }
            .render(&db)
        };
        assert_eq!(copy(Format::Tsv, vec![1]).unwrap(), "new\tvalue");
        assert_eq!(copy(Format::Tsv, vec![0, 1]).unwrap(), "1\t\"new\tvalue\"");
        assert_eq!(
            copy(Format::Insert, vec![0, 1]).unwrap(),
            "INSERT INTO \"t\" (\"id\", \"label\") VALUES (1, 'new\tvalue');"
        );
        let json: serde_json::Value =
            serde_json::from_str(&copy(Format::Json, vec![1]).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({"label":"new\tvalue"}));
        assert_eq!(
            copy(Format::Tsv, vec![2]).unwrap(),
            format!("0x{}", "00".repeat(300000))
        );
        assert_eq!(
            db.read_cell(&key, 1).unwrap(),
            SqliteValue::Text("original".into())
        );
        db.execute_sql("UPDATE t SET data=x'12'").unwrap();
        assert!(copy(Format::Tsv, vec![2]).is_err());
    }
}
