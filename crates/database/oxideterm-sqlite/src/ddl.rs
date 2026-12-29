// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SqliteDatabase, SqliteOpenMode, SqliteTableStructure,
    query::qualified,
    quote_sqlite_ident,
    sql_tools::{Kind, statement_slices, tokens},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Batch, fallible_iterator::FallibleIterator};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnDefSpec {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub primary_key: bool,
    pub auto_increment: bool,
    pub unique: bool,
    pub default_value: Option<String>,
    pub check_expr: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForeignKeySpec {
    pub columns: Vec<String>,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreateTableSpec {
    pub name: String,
    pub columns: Vec<ColumnDefSpec>,
    pub foreign_keys: Vec<ForeignKeySpec>,
    pub table_checks: Vec<String>,
    pub without_rowid: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreateIndexSpec {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub where_clause: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreateViewSpec {
    pub name: String,
    pub select_sql: String,
    pub replace: bool,
}

pub(crate) fn ident(name: &str) -> Result<String> {
    ensure!(
        !name.trim().is_empty() && !name.contains('\0'),
        "sqlite.work.empty"
    );
    Ok(quote_sqlite_ident(name))
}

fn names(list: &[String]) -> Result<String> {
    ensure!(!list.is_empty(), "sqlite.work.empty");
    Ok(list
        .iter()
        .map(|n| ident(n))
        .collect::<Result<Vec<_>>>()?
        .join(", "))
}

// Expressions are SQL, not bound values. Keep them inside their own clause.
fn expression(sql: &str) -> Result<&str> {
    let sql = sql.trim();
    ensure!(!sql.is_empty() && !sql.contains('\0'), "sqlite.work.empty");
    let mut depth = 0usize;
    for t in tokens(sql) {
        ensure!(
            t.kind != Kind::Comment && t.text != ";",
            "sqlite.work.conflict"
        );
        match t.text {
            "(" => depth += 1,
            ")" => depth = depth.checked_sub(1).context("sqlite.work.conflict")?,
            "," if depth == 0 => anyhow::bail!("sqlite.work.conflict"),
            _ => {}
        }
    }
    ensure!(depth == 0, "sqlite.work.conflict");
    Ok(sql)
}

fn column_sql(col: &ColumnDefSpec, composite: bool) -> Result<String> {
    let mut sql = ident(&col.name)?;
    let ty = col.data_type.trim();
    if !ty.is_empty() {
        ensure!(
            ty.chars()
                .all(|c| c.is_alphanumeric() || "_ (),.+-".contains(c))
                && !ty.contains("--"),
            "sqlite.work.conflict"
        );
        sql.push(' ');
        sql.push_str(expression(ty)?);
    }
    if col.primary_key && !composite {
        sql.push_str(" PRIMARY KEY");
    }
    if col.auto_increment {
        ensure!(
            col.primary_key && !composite && ty.eq_ignore_ascii_case("INTEGER"),
            "sqlite.work.conflict"
        );
        sql.push_str(" AUTOINCREMENT");
    }
    if col.not_null {
        sql.push_str(" NOT NULL");
    }
    if col.unique {
        sql.push_str(" UNIQUE");
    }
    if let Some(default) = &col.default_value {
        sql.push_str(" DEFAULT ");
        sql.push_str(expression(default)?);
    }
    if let Some(check) = &col.check_expr {
        sql.push_str(&format!(" CHECK ({})", expression(check)?));
    }
    Ok(sql)
}

fn create_table(spec: &CreateTableSpec, name: &str) -> Result<String> {
    ensure!(!spec.columns.is_empty(), "sqlite.work.empty");
    let keys: Vec<_> = spec
        .columns
        .iter()
        .filter(|c| c.primary_key)
        .map(|c| c.name.clone())
        .collect();
    ensure!(
        !spec.without_rowid || (!keys.is_empty() && !spec.columns.iter().any(|c| c.auto_increment)),
        "sqlite.work.conflict"
    );
    let mut known = HashSet::new();
    let mut defs = Vec::new();
    for col in &spec.columns {
        ensure!(
            known.insert(col.name.to_ascii_lowercase()),
            "sqlite.work.conflict"
        );
        defs.push(column_sql(col, keys.len() > 1)?);
    }
    if keys.len() > 1 {
        defs.push(format!("PRIMARY KEY ({})", names(&keys)?));
    }
    for fk in &spec.foreign_keys {
        ensure!(
            fk.columns
                .iter()
                .all(|c| known.contains(&c.to_ascii_lowercase())),
            "sqlite.work.conflict"
        );
        let mut clause = format!(
            "FOREIGN KEY ({}) REFERENCES {}",
            names(&fk.columns)?,
            ident(&fk.ref_table)?
        );
        if !fk.ref_columns.is_empty() {
            ensure!(
                fk.columns.len() == fk.ref_columns.len(),
                "sqlite.work.conflict"
            );
            clause.push_str(&format!(" ({})", names(&fk.ref_columns)?));
        }
        for (event, action) in [("DELETE", &fk.on_delete), ("UPDATE", &fk.on_update)] {
            if let Some(action) = action {
                let action = action.trim().to_ascii_uppercase();
                ensure!(
                    matches!(
                        action.as_str(),
                        "NO ACTION" | "RESTRICT" | "CASCADE" | "SET NULL" | "SET DEFAULT"
                    ),
                    "sqlite.work.conflict"
                );
                clause.push_str(&format!(" ON {event} {action}"));
            }
        }
        defs.push(clause);
    }
    for check in &spec.table_checks {
        defs.push(format!("CHECK ({})", expression(check)?));
    }
    let suffix = if spec.without_rowid {
        " WITHOUT ROWID"
    } else {
        ""
    };
    Ok(format!(
        "CREATE TABLE {name} (\n  {}\n){suffix};",
        defs.join(",\n  ")
    ))
}

pub fn build_create_table_sql(spec: &CreateTableSpec) -> Result<String> {
    create_table(spec, &ident(&spec.name)?)
}

pub fn build_add_column_sql(table: &str, col: &ColumnDefSpec) -> Result<String> {
    ensure!(!col.primary_key && !col.unique, "sqlite.work.conflict");
    Ok(format!(
        "ALTER TABLE {} ADD COLUMN {};",
        ident(table)?,
        column_sql(col, false)?
    ))
}

pub fn build_rename_table_sql(old_name: &str, new_name: &str) -> Result<String> {
    Ok(format!(
        "ALTER TABLE {} RENAME TO {};",
        ident(old_name)?,
        ident(new_name)?
    ))
}

pub fn build_rename_column_sql(table: &str, old_name: &str, new_name: &str) -> Result<String> {
    Ok(format!(
        "ALTER TABLE {} RENAME COLUMN {} TO {};",
        ident(table)?,
        ident(old_name)?,
        ident(new_name)?
    ))
}

pub fn build_drop_column_sql(table: &str, column: &str) -> Result<String> {
    Ok(format!(
        "ALTER TABLE {} DROP COLUMN {};",
        ident(table)?,
        ident(column)?
    ))
}

pub fn build_create_index_sql(spec: &CreateIndexSpec) -> Result<String> {
    let unique = if spec.unique { "UNIQUE " } else { "" };
    let mut sql = format!(
        "CREATE {unique}INDEX {} ON {} ({})",
        ident(&spec.name)?,
        ident(&spec.table)?,
        names(&spec.columns)?
    );
    if let Some(filter) = &spec.where_clause {
        sql.push_str(" WHERE ");
        sql.push_str(expression(filter)?);
    }
    Ok(sql + ";")
}

pub fn build_drop_index_sql(name: &str) -> Result<String> {
    Ok(format!("DROP INDEX {};", ident(name)?))
}

pub fn build_create_view_sql(spec: &CreateViewSpec) -> Result<String> {
    let select = spec.select_sql.trim().trim_end_matches(';').trim_end();
    ensure!(
        !select.contains('\0')
            && statement_slices(select).count() == 1
            && tokens(select)
                .find(|t| t.kind != Kind::Comment)
                .is_some_and(|t| t.is("SELECT") || t.is("WITH") || t.is("VALUES")),
        "sqlite.work.conflict"
    );
    let name = ident(&spec.name)?;
    let prefix = if spec.replace {
        format!("DROP VIEW IF EXISTS {name};\n")
    } else {
        String::new()
    };
    let newline = if tokens(select)
        .last()
        .is_some_and(|t| t.text.starts_with("--"))
    {
        "\n"
    } else {
        ""
    };
    Ok(format!("{prefix}CREATE VIEW {name} AS {select}{newline};"))
}

pub fn build_drop_view_sql(name: &str) -> Result<String> {
    Ok(format!("DROP VIEW {};", ident(name)?))
}

pub fn build_drop_table_sql(name: &str) -> Result<String> {
    Ok(format!("DROP TABLE {};", ident(name)?))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreateTriggerSpec {
    pub name: String,
    pub table: String,
    pub timing: String,
    pub event: String,
    pub body_sql: String,
    pub replace: bool,
}

pub fn build_create_trigger_sql(spec: &CreateTriggerSpec) -> Result<String> {
    let timing = spec.timing.trim().to_ascii_uppercase();
    let event = spec.event.trim().to_ascii_uppercase();
    ensure!(
        matches!(timing.as_str(), "BEFORE" | "AFTER" | "INSTEAD OF")
            && matches!(event.as_str(), "INSERT" | "UPDATE" | "DELETE"),
        "sqlite.work.conflict"
    );
    let name = ident(&spec.name)?;
    let table = ident(&spec.table)?;
    let body = spec.body_sql.trim();
    ensure!(!body.contains('\0'), "sqlite.work.conflict");
    let last = tokens(body)
        .filter(|t| t.kind != Kind::Comment)
        .last()
        .context("sqlite.work.empty")?;
    ensure!(
        tokens(body).any(|t| t.kind != Kind::Comment && t.text != ";"),
        "sqlite.work.empty"
    );
    let end = last.start + last.text.len();
    let separator = if last.text == ";" { "" } else { ";" };
    let sql = format!(
        "CREATE TRIGGER {name} {timing} {event} ON {table}\nBEGIN\n  {}{separator}{}\nEND;",
        &body[..end],
        &body[end..]
    );
    // A body may contain multiple statements, but cannot close its own trigger.
    ensure!(statement_slices(&sql).count() == 1, "sqlite.work.conflict");
    Ok(if spec.replace {
        format!("DROP TRIGGER IF EXISTS {name};\n{sql}")
    } else {
        sql
    })
}

pub fn build_drop_trigger_sql(name: &str) -> Result<String> {
    Ok(format!("DROP TRIGGER {};", ident(name)?))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableStorageStat {
    pub name: String,
    pub row_count: u64,
    pub index_count: usize,
    pub column_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteDiagnostics {
    pub pragma: crate::SqlitePragmaInfo,
    pub freelist_count: u64,
    pub cache_size: i64,
    pub wal_autocheckpoint: i64,
    pub total_tables: usize,
    pub total_views: usize,
    pub total_indexes: usize,
    pub total_triggers: usize,
    pub table_stats: Vec<TableStorageStat>,
}

// Preserve sort order, collations, expressions and partial predicates. Never
// broaden a partial unique index into a full unique index.
fn index_tail(ddl: &str, mapping: &HashMap<String, Option<&str>>) -> Result<Option<String>> {
    let mut stream = tokens(ddl).peekable();
    let open = stream
        .find(|t| t.text == "(")
        .context("sqlite.work.conflict")?;
    let mut start = open.start;
    let mut tail = String::new();
    let mut collation = false;
    while let Some(t) = stream.next() {
        if t.kind == Kind::Comment {
            continue;
        }
        if t.text == ";" {
            ensure!(stream.next().is_none(), "sqlite.work.conflict");
            return Ok(Some(tail + &ddl[start..t.start]));
        }
        let skip = collation || stream.peek().is_some_and(|next| next.text == "(");
        collation = t.is("COLLATE");
        if skip || !matches!(t.kind, Kind::Word | Kind::Quoted) || t.text.starts_with('\'') {
            continue;
        }
        let key = if t.kind == Kind::Quoted {
            ensure!(
                t.text.len() >= 2 && t.text.is_char_boundary(t.text.len() - 1),
                "sqlite.work.conflict"
            );
            let quote = &t.text[..1];
            t.text[1..t.text.len() - 1].replace(&quote.repeat(2), quote)
        } else {
            t.text.to_owned()
        };
        if let Some(dest) = mapping.get(&key.to_ascii_lowercase()) {
            let Some(dest) = dest else { return Ok(None) };
            if key != *dest {
                tail.push_str(&ddl[start..t.start]);
                tail.push_str(&ident(dest)?);
                start = t.start + t.text.len();
            }
        }
    }
    Ok(Some(tail + &ddl[start..]))
}

pub fn build_alter_table_rebuild_sql(
    current: &SqliteTableStructure,
    target: &CreateTableSpec,
    column_renames: &[(String, String)],
) -> Result<String> {
    ensure!(!current.is_view, "sqlite.work.readonly");
    ident(&current.name)?;
    let name = ident(&target.name)?;
    let old = qualified(&current.name);
    let temp_name = format!("__oxide_rebuild_{}", target.name);
    let temp = qualified(&temp_name);
    let create = create_table(target, &temp)?;
    let mut renames = HashMap::new();
    for (from, to) in column_renames {
        ensure!(
            current
                .columns
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(from))
                && target
                    .columns
                    .iter()
                    .any(|c| c.name.eq_ignore_ascii_case(to))
                && renames
                    .insert(from.to_ascii_lowercase(), to.as_str())
                    .is_none(),
            "sqlite.work.conflict"
        );
    }
    let mut mapping = HashMap::new();
    let mut used = HashSet::new();
    let mut source = Vec::new();
    let mut dest = Vec::new();
    for col in &current.columns {
        let key = col.name.to_ascii_lowercase();
        let next = renames.get(&key).copied().unwrap_or(&col.name);
        let matched = target
            .columns
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(next));
        if let Some(c) = matched {
            ensure!(used.insert(&c.name), "sqlite.work.conflict");
            source.push(ident(&col.name)?);
            dest.push(ident(&c.name)?);
        }
        mapping.insert(key, matched.map(|c| c.name.as_str()));
    }
    ensure!(!source.is_empty(), "sqlite.work.conflict");
    let mut lines = vec![
        "PRAGMA foreign_keys=OFF;".into(),
        "BEGIN IMMEDIATE;".into(),
        create,
        format!(
            "INSERT INTO {temp} ({}) SELECT {} FROM {old};",
            dest.join(", "),
            source.join(", ")
        ),
    ];
    let old_name = crate::SqliteValue::Text(current.name.clone()).sql_literal();
    if target.columns.iter().any(|c| c.auto_increment)
        && tokens(&current.ddl).any(|t| t.is("AUTOINCREMENT"))
    {
        // A deleted highest id must not be reused after the copy.
        let new_name = crate::SqliteValue::Text(temp_name).sql_literal();
        lines.push(format!("UPDATE main.sqlite_sequence SET seq=max(seq, coalesce((SELECT seq FROM main.sqlite_sequence WHERE name={old_name}),0)) WHERE name={new_name};"));
    }
    // Table structures do not carry trigger bodies. Refuse to silently erase them.
    lines.push("CREATE TEMP TABLE __oxide_rebuild_guard (has_triggers INTEGER CHECK (has_triggers=0), invalid_fk INTEGER CHECK (invalid_fk=0));".into());
    lines.push(format!("INSERT INTO temp.__oxide_rebuild_guard SELECT 1,0 FROM main.sqlite_schema WHERE type='trigger' AND tbl_name={old_name} COLLATE NOCASE LIMIT 1;"));
    lines.push(format!("DROP TABLE {old};"));
    // A dependent view is briefly unresolved between DROP and RENAME.
    if current.name.eq_ignore_ascii_case(&target.name) {
        lines.push("PRAGMA legacy_alter_table=ON;".into());
    }
    lines.push(format!("ALTER TABLE {temp} RENAME TO {name};"));
    if current.name.eq_ignore_ascii_case(&target.name) {
        lines.push("PRAGMA legacy_alter_table=OFF;".into());
    }
    for idx in &current.indexes {
        if idx.origin != "c" || idx.name.starts_with("sqlite_autoindex_") {
            continue;
        }
        let mut columns = Vec::new();
        let mut removed = false;
        for column in &idx.columns {
            if column == "<expr>" && idx.ddl.is_some() {
                continue;
            }
            if let Some(Some(dest)) = mapping.get(&column.to_ascii_lowercase()) {
                columns.push(ident(dest)?);
            } else {
                removed = true;
                break;
            }
        }
        if removed {
            continue;
        }
        let tail = if let Some(ddl) = &idx.ddl {
            let Some(tail) = index_tail(ddl, &mapping)? else {
                continue;
            };
            tail
        } else {
            ensure!(!idx.partial && !columns.is_empty(), "sqlite.work.conflict");
            format!("({})", columns.join(", "))
        };
        let unique = if idx.unique { "UNIQUE " } else { "" };
        lines.push(format!(
            "CREATE {unique}INDEX main.{} ON {name} {tail};",
            ident(&idx.name)?
        ));
    }
    // Enabling enforcement after COMMIT does not validate rows already copied.
    lines.push(
        "INSERT INTO temp.__oxide_rebuild_guard SELECT 0,1 FROM pragma_foreign_key_check LIMIT 1;"
            .into(),
    );
    lines.push("DROP TABLE temp.__oxide_rebuild_guard;".into());
    lines.push("COMMIT;".into());
    lines.push("PRAGMA foreign_keys=ON;".into());
    Ok(lines.join("\n"))
}

impl SqliteDatabase {
    pub fn load_diagnostics(&self) -> Result<SqliteDiagnostics> {
        let conn = self.conn();
        let catalog = self.load_catalog()?;
        let mut table_stats = Vec::with_capacity(catalog.tables.len());
        for entry in catalog.tables {
            ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
            let info = self.table_structure(&entry.name)?;
            let sql = format!("SELECT count(*) FROM {}", qualified(&entry.name));
            table_stats.push(TableStorageStat {
                name: entry.name,
                row_count: conn.query_row(&sql, [], |r| r.get(0))?,
                index_count: info.indexes.len(),
                column_count: info.columns.len(),
            });
        }
        Ok(SqliteDiagnostics {
            pragma: self.pragma_info()?,
            freelist_count: conn.pragma_query_value(None, "freelist_count", |r| r.get(0))?,
            cache_size: conn.pragma_query_value(None, "cache_size", |r| r.get(0))?,
            wal_autocheckpoint: conn
                .pragma_query_value(None, "wal_autocheckpoint", |r| r.get(0))?,
            total_tables: table_stats.len(),
            total_views: catalog.views.len(),
            total_indexes: catalog.indexes.len(),
            total_triggers: catalog.triggers.len(),
            table_stats,
        })
    }

    pub fn wal_checkpoint(&mut self) -> Result<(i64, i64, i64)> {
        self.require_idle_writer()?;
        Ok(self
            .conn()
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?)
    }

    pub(crate) fn require_idle_writer(&self) -> Result<()> {
        ensure!(
            self.mode() == SqliteOpenMode::ReadWrite,
            "sqlite.work.readonly"
        );
        ensure!(!self.in_transaction(), "sqlite.work.finish_tx");
        Ok(())
    }

    pub fn execute_ddl_script(&mut self, sql: &str) -> Result<()> {
        self.require_idle_writer()?;
        self.run_statements(sql, false, |_, _| {})?;
        Ok(())
    }

    pub(crate) fn run_statements(
        &mut self,
        sql: &str,
        restore: bool,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        ensure!(!sql.contains('\0'), "sqlite.work.conflict");
        let mut total = 0;
        let mut managed = true;
        for part in statement_slices(sql) {
            total += 1;
            if let Some(first) = tokens(part).find(|t| t.kind != Kind::Comment) {
                managed &= ![
                    "BEGIN",
                    "COMMIT",
                    "END",
                    "ROLLBACK",
                    "SAVEPOINT",
                    "RELEASE",
                    "PRAGMA",
                    "VACUUM",
                ]
                .iter()
                .any(|s| first.is(s));
            }
        }
        ensure!(total > 0, "sqlite.work.empty");
        let conn = self.conn();
        let fk: bool = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
        let legacy: bool = conn.pragma_query_value(None, "legacy_alter_table", |r| r.get(0))?;
        self.invalidate();
        let result = (|| -> Result<usize> {
            if managed {
                conn.execute_batch("BEGIN IMMEDIATE")?;
            }
            // SQLite's prepare tail is authoritative even for trigger programs.
            let mut batch = Batch::new(conn, sql);
            let mut done = 0;
            while let Some(mut stmt) = batch.next().with_context(|| format!("#{}", done + 1))? {
                ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
                let mut rows = stmt.query([]).with_context(|| format!("#{}", done + 1))?;
                while rows
                    .next()
                    .with_context(|| format!("#{}", done + 1))?
                    .is_some()
                {}
                done += 1;
                if done < total {
                    progress(done, total);
                }
            }
            if managed {
                conn.execute_batch("COMMIT")?;
            }
            ensure!(!self.in_transaction(), "sqlite.work.finish_tx");
            Ok(done)
        })();
        if self.in_transaction() {
            conn.execute_batch("ROLLBACK")?;
        }
        conn.pragma_update(None, "legacy_alter_table", legacy)?;
        if restore || result.is_err() {
            conn.pragma_update(None, "foreign_keys", fk)?;
        }
        let done = result?;
        progress(done, done);
        Ok(done)
    }
}
