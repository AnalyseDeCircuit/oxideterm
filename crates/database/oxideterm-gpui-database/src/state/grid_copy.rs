// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use anyhow::{Context as _, ensure};
use oxideterm_gpui_datagrid::GridCopyTicket;
use oxideterm_sqlite::{
    GridEdits, GridRead, SqliteResultSet, write_delimited_field, write_quoted_field,
};
use std::{io::Write, ops::RangeInclusive};

#[derive(Clone, Copy)]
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
    edits: GridEdits,
    rows: RangeInclusive<usize>,
    columns: Vec<usize>,
    loaded: Option<(usize, usize, SelectedValue)>,
    format: Format,
}

const COPY_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct Output(Vec<u8>);

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.len() > COPY_LIMIT - self.0.len() {
            return Err(std::io::Error::other("sqlite.work.limit"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Output {
    fn hex(&mut self, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= (COPY_LIMIT - self.0.len()) / 2,
            "sqlite.work.limit"
        );
        hex_simd::encode_append(bytes, &mut self.0, hex_simd::AsciiCase::Upper);
        Ok(())
    }

    fn field(&mut self, value: &SqliteValue, format: Format, multiple: bool) -> Result<()> {
        match (format, value) {
            (_, SqliteValue::Deferred { .. }) => anyhow::bail!("sqlite.work.limit"),
            (fmt, SqliteValue::Blob(bytes)) => {
                let (start, end) = match fmt {
                    Format::Insert => ("X'", "'"),
                    Format::Tsv => ("0x", ""),
                    Format::Json => ("\"0x", "\""),
                };
                self.write_all(start.as_bytes())?;
                self.hex(bytes)?;
                self.write_all(end.as_bytes())?;
            }
            (Format::Json, SqliteValue::Text(text)) => serde_json::to_writer(self, text)?,
            (Format::Json, SqliteValue::Null) => self.write_all(b"null")?,
            (Format::Json, SqliteValue::Integer(n)) => serde_json::to_writer(self, n)?,
            (Format::Json, SqliteValue::Real(n)) => serde_json::to_writer(self, n)?,
            (Format::Insert, SqliteValue::Text(text))
                if memchr::memchr(0, text.as_bytes()).is_some() =>
            {
                self.write_all(b"CAST(X'")?;
                self.hex(text.as_bytes())?;
                self.write_all(b"' AS TEXT)")?;
            }
            (Format::Insert, SqliteValue::Text(text)) => write_quoted_field(self, text, b'\'')?,
            (Format::Insert, _) => self.write_all(value.sql_literal().as_bytes())?,
            (Format::Tsv, SqliteValue::Text(text)) if multiple => {
                write_delimited_field(self, text, b'\t')?
            }
            (Format::Tsv, SqliteValue::Text(text)) => self.write_all(text.as_bytes())?,
            (Format::Tsv, _) => self.write_all(value.display_raw().as_bytes())?,
        }
        Ok(())
    }
}

impl GridCopy {
    async fn render_backend(
        self,
        driver: backend::Driver,
        meta: Arc<backend::BackendPage>,
        edits: Option<Arc<backend::Changes>>,
        filtered: Option<Arc<Vec<usize>>>,
    ) -> Result<String> {
        let mut budget = COPY_LIMIT;
        let mut resolved = HashMap::new();
        for row in self.rows.clone() {
            for &col in &self.columns {
                let name = &self.page.columns[col];
                let staged = edits.as_ref().and_then(|e| e.value(&meta, row, name));
                let value = staged.map(Arc::as_ref).unwrap_or(&self.page.rows[row][col]);
                budget = budget
                    .checked_sub(value.byte_len())
                    .context("sqlite.work.limit")?;
                if let Some(v) = staged {
                    resolved.insert((row, col), v.clone());
                } else if matches!(value, SqliteValue::Deferred { .. }) {
                    let original = filtered.as_ref().map_or(row, |rows| rows[row]);
                    let v = meta.read(&driver, original, col, name).await?;
                    budget = budget
                        .checked_sub(v.byte_len().saturating_sub(value.byte_len()))
                        .context("sqlite.work.limit")?;
                    resolved.insert((row, col), Arc::new(v));
                }
            }
        }
        self.encode(None, Some(&resolved))
    }

    fn needs_read(&self) -> bool {
        self.rows.clone().any(|r| {
            let Some(key) = self.page.identities.get(r).and_then(Option::as_deref) else {
                return false;
            };
            let edits = self.edits.get(key);
            self.columns.iter().any(|&c| {
                matches!(self.page.rows[r].get(c), Some(SqliteValue::Deferred { .. }))
                    && !edits.is_some_and(|(_, m)| m.contains_key(&self.page.columns[c]))
            })
        })
    }

    fn render(self, db: Option<&SqliteDatabase>) -> Result<String> {
        match db {
            Some(db) => db.with_grid_reader(|reader| self.encode(Some(reader), None)),
            None => self.encode(None, None),
        }
    }

    fn encode(
        self,
        mut reader: Option<&mut oxideterm_sqlite::GridReader<'_>>,
        resolved: Option<&HashMap<(usize, usize), Arc<SqliteValue>>>,
    ) -> Result<String> {
        let mut out = Output::default();
        let multiple = self.rows.start() != self.rows.end() || self.columns.len() > 1;
        if matches!(self.format, Format::Insert) {
            out.write_all(b"INSERT INTO ")?;
            write_quoted_field(&mut out, &self.table, b'"')?;
            out.write_all(b" (")?;
            for (i, &col) in self.columns.iter().enumerate() {
                if i != 0 {
                    out.write_all(b", ")?;
                }
                write_quoted_field(&mut out, &self.page.columns[col], b'"')?;
            }
            out.write_all(b") VALUES (")?;
        }
        if matches!(self.format, Format::Json) {
            out.write_all(b"{\n")?;
        }
        let mut keys = std::collections::HashSet::new();
        let mut deferred = Vec::new();
        for (index, row) in self.rows.enumerate() {
            let values = self.page.rows.get(row).context("sqlite.work.conflict")?;
            let identity = self.page.identities.get(row).and_then(Option::as_deref);
            let changes = identity
                .and_then(|key| self.edits.get(key))
                .map(|(_, values)| values);
            let value_at = |col: usize| {
                resolved
                    .and_then(|m| m.get(&(row, col)))
                    .or_else(|| changes.and_then(|m| m.get(&self.page.columns[col])))
                    .map(Arc::as_ref)
                    .or_else(|| values.get(col))
                    .context("sqlite.work.conflict")
            };
            if index > 0 {
                out.write_all(b"\n")?;
            }
            deferred.clear();
            // Reject an oversized row before fetching any full deferred payloads.
            let mut remaining = COPY_LIMIT - out.0.len();
            for &col in &self.columns {
                let value = value_at(col)?;
                let min = match value {
                    SqliteValue::Blob(_) | SqliteValue::Deferred { blob: true, .. } => {
                        value.byte_len().saturating_mul(2).saturating_add(2)
                    }
                    SqliteValue::Text(_) | SqliteValue::Deferred { .. } => value.byte_len(),
                    _ => 1,
                };
                remaining = remaining.checked_sub(min).context("sqlite.work.limit")?;
                if matches!(value, SqliteValue::Deferred { .. }) {
                    deferred.push(col);
                }
            }
            let fetched = match identity {
                Some(key) if !deferred.is_empty() => reader
                    .as_deref_mut()
                    .context("sqlite.work.conflict")?
                    .read_columns(key, &deferred)?,
                _ => Vec::new(),
            };
            let mut fetched = fetched.iter();
            for (i, &col) in self.columns.iter().enumerate() {
                let mut value = value_at(col)?;
                if matches!(value, SqliteValue::Deferred { .. }) {
                    value = fetched
                        .next()
                        .or_else(|| {
                            self.loaded
                                .as_ref()
                                .filter(|(r, c, _)| (*r, *c) == (row, col))
                                .map(|(_, _, v)| v.as_ref())
                        })
                        .context("sqlite.work.limit")?;
                }
                if i != 0 {
                    out.write_all(match self.format {
                        Format::Json => b",\n",
                        Format::Insert => b", ",
                        Format::Tsv => b"\t",
                    })?;
                }
                if matches!(self.format, Format::Json) {
                    let name = &self.page.columns[col];
                    ensure!(keys.insert(name), "sqlite.work.conflict");
                    out.write_all(b"  ")?;
                    serde_json::to_writer(&mut out, name)?;
                    out.write_all(b": ")?;
                }
                out.field(value, self.format, multiple)?;
            }
        }
        match self.format {
            Format::Json => out.write_all(b"\n}")?,
            Format::Insert => out.write_all(b");")?,
            Format::Tsv => {}
        }
        Ok(String::from_utf8(out.0)?)
    }
}

fn retain_insert_columns(
    columns: &mut Vec<usize>,
    page: &SqliteResultSet,
    info: &SqliteTableStructure,
) {
    columns.retain(|&col| {
        info.columns
            .iter()
            .any(|field| field.name == page.columns[col] && !field.generated)
    });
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
                t.pending_edits.grid_lookup(),
                Some(&t.hidden_columns),
            ),
            (InnerTabKind::Query(q), false) => (
                "query_result".into(),
                q.result.clone(),
                GridEdits::default(),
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
        if matches!(format, Format::Insert)
            && let InnerTabKind::Table(t) = &tab.kind
            && let Some(info) = t.structure.as_deref()
        {
            retain_insert_columns(&mut columns, &page, info);
        }
        if columns.is_empty() && matches!(format, Format::Insert) {
            self.sessions.get_mut(&id).unwrap().status_notice =
                Some((self.env.i18n.t("sqlite.work.conflict"), true));
            cx.notify();
            return;
        }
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
        let ticket = GridCopyTicket::begin(cx);
        let hidden = hidden.cloned();
        let backend = session.backend().and_then(|b| {
            let (meta, edits) = match &tab.kind {
                InnerTabKind::Table(t) => (
                    t.backend_page.clone()?,
                    Some(t.backend_edits.as_ref()?.current.clone()),
                ),
                InnerTabKind::Query(q) => (q.backend_pages.get(q.result_index)?.clone(), None),
                _ => return None,
            };
            let filtered = match &tab.kind {
                InnerTabKind::Query(q) => q.filtered_rows.clone(),
                _ => None,
            };
            Some((b.driver.clone(), meta, edits, filtered))
        });
        let task = cx.background_executor().spawn(async move {
            if let Some((driver, meta, edits, filtered)) = backend {
                return Ok(copy.render_backend(driver, meta, edits, filtered).await);
            }
            if copy.needs_read() {
                Err(copy)
            } else {
                Ok(copy.render(None))
            }
        });
        cx.spawn(async move |owner, cx| {
            let result = match task.await {
                Ok(result) => result,
                Err(copy) => {
                    let Ok(Some(read)) = owner.update(cx, |this, cx| {
                        let session = this.sessions.get(&id)?;
                        if !ticket.current(cx) || session.active_inner_tab != Some(inner) {
                            return None;
                        }
                        Some(
                            session
                                .worker()?
                                .grid_read(GridRead::Clipboard, move |db| copy.render(Some(db))),
                        )
                    }) else {
                        return;
                    };
                    read.await
                }
            };
            let _ = owner.update(cx, |this, cx| {
                let Some(session) = this.sessions.get_mut(&id) else {
                    return;
                };
                let current = session
                    .active_tab()
                    .filter(|t| t.id == inner)
                    .and_then(|t| match &t.kind {
                        InnerTabKind::Table(t) if Some(&t.hidden_columns) == hidden.as_ref() => {
                            t.result.as_ref()
                        }
                        InnerTabKind::Query(q) => q.result.as_ref(),
                        _ => None,
                    });
                if !ticket.current(cx) || !current.is_some_and(|r| Arc::ptr_eq(r, &page)) {
                    return;
                }
                match result {
                    Ok(text) if notice => this.copy_plain_text(text, "sqlite.notify.copied", cx),
                    Ok(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                    Err(error) => {
                        session.status_notice = Some((jobs::failure(error, &this.env.i18n), true));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_copy_resolves_staged_cells_and_complete_blobs_without_writing() {
        let db = SqliteDatabase::open_in_memory().unwrap();
        db.execute_sql("CREATE TABLE t(id INTEGER PRIMARY KEY, label TEXT, data BLOB, derived AS (id * 2)); INSERT INTO t(id,label,data) VALUES(1,'original',zeroblob(300000));").unwrap();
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
        let structure = db.table_structure("t").unwrap();
        let copy = |format, mut columns: Vec<usize>| {
            if matches!(format, Format::Insert) {
                retain_insert_columns(&mut columns, &page, &structure);
            }
            let copy = GridCopy {
                table: "t".into(),
                page: page.clone(),
                edits: changes.grid_lookup(),
                rows: 0..=0,
                columns,
                loaded: None,
                format,
            };
            let read = copy.needs_read();
            copy.render(read.then_some(&db))
        };
        assert_eq!(copy(Format::Tsv, vec![1]).unwrap(), "new\tvalue");
        assert_eq!(copy(Format::Tsv, vec![0, 1]).unwrap(), "1\t\"new\tvalue\"");
        assert_eq!(
            copy(Format::Insert, vec![0, 1, 3]).unwrap(),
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
        let mut view = crate::convert::result_set_to_snapshot(
            &page,
            None,
            None,
            true,
            Some(&structure),
            true,
            Default::default(),
        );
        // Match the SQLite row refresh: keep the column metadata and replace only the source.
        assert_eq!(view.cell(0, 1).unwrap().raw.as_deref(), Some("original"));
        Arc::get_mut(&mut view).unwrap().source = Some(Arc::new(crate::convert::SqliteCells {
            page: page.clone(),
            edits: changes.grid_lookup(),
            backend: None,
        }));
        assert_eq!(view.cell(0, 1).unwrap().raw.as_deref(), Some("new\tvalue"));
        let source = view.source.as_ref().unwrap();
        assert!(source.editable(0, 1));
        assert!(!source.editable(0, 3));
        db.execute_sql("UPDATE t SET data=x'12'").unwrap();
        assert!(copy(Format::Tsv, vec![2]).is_err());
    }
}
