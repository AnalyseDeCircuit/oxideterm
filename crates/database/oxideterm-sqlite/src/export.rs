// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SqliteDatabase, SqliteResultSet, SqliteTableBrowseRequest, SqliteValue, quote_sqlite_ident,
};
use anyhow::{Result, ensure};
use std::{
    collections::HashSet,
    io::{BufWriter, Write},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
    SqlInsert,
}

#[derive(Clone)]
pub enum ExportSource {
    Snapshot(Arc<SqliteResultSet>),
    Table(SqliteTableBrowseRequest, bool),
    Page(SqliteTableBrowseRequest),
    Query(String),
    Binary(Vec<u8>),
    RemoteCopy,
}

fn csv(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.into()
    }
}

fn unique_names(columns: &[String]) -> Vec<String> {
    let mut used = HashSet::new();
    columns
        .iter()
        .map(|col| {
            let mut name = col.clone();
            let mut n = 1;
            while !used.insert(name.clone()) {
                n += 1;
                name = format!("{col}_{n}");
            }
            name
        })
        .collect()
}

struct Encoder<'a> {
    writer: &'a mut dyn Write,
    format: ExportFormat,
    names: Vec<String>,
    prefix: String,
    first: bool,
}

impl<'a> Encoder<'a> {
    fn new(
        writer: &'a mut dyn Write,
        format: ExportFormat,
        table: &str,
        columns: &[String],
    ) -> Result<Self> {
        let names = unique_names(columns);
        let mut prefix = String::new();
        match format {
            ExportFormat::Csv => writeln!(
                writer,
                "{}",
                names.iter().map(|s| csv(s)).collect::<Vec<_>>().join(",")
            )?,
            ExportFormat::Json => writer.write_all(b"[")?,
            ExportFormat::SqlInsert => {
                prefix = format!(
                    "INSERT INTO {} ({}) VALUES (",
                    quote_sqlite_ident(table),
                    names
                        .iter()
                        .map(|s| quote_sqlite_ident(s))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        Ok(Self {
            writer,
            format,
            names,
            prefix,
            first: true,
        })
    }
    fn row(&mut self, values: &[SqliteValue]) -> Result<()> {
        let out = &mut self.writer;
        match self.format {
            ExportFormat::SqlInsert => out.write_all(self.prefix.as_bytes())?,
            ExportFormat::Json => out.write_all(if self.first { b"\n{" } else { b",\n{" })?,
            _ => {}
        }
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                out.write_all(if self.format == ExportFormat::Csv {
                    b","
                } else {
                    b", "
                })?;
            }
            ensure!(
                !matches!(value, SqliteValue::Deferred { .. }),
                "sqlite.work.limit"
            );
            match self.format {
                ExportFormat::Json => {
                    serde_json::to_writer(&mut **out, &self.names[i])?;
                    out.write_all(b": ")?;
                    match value {
                        SqliteValue::Null => out.write_all(b"null")?,
                        SqliteValue::Integer(n) => write!(out, "{n}")?,
                        SqliteValue::Real(n) => serde_json::to_writer(&mut **out, n)?,
                        SqliteValue::Text(s) => serde_json::to_writer(&mut **out, s)?,
                        SqliteValue::Blob(b) => {
                            out.write_all(b"\"0x")?;
                            for byte in b {
                                write!(out, "{byte:02X}")?;
                            }
                            out.write_all(b"\"")?;
                        }
                        SqliteValue::Deferred { .. } => unreachable!(),
                    }
                }
                ExportFormat::Csv => match value {
                    SqliteValue::Null => {}
                    SqliteValue::Blob(b) => {
                        out.write_all(b"0x")?;
                        for byte in b {
                            write!(out, "{byte:02X}")?;
                        }
                    }
                    v => out.write_all(csv(&v.display_raw()).as_bytes())?,
                },
                ExportFormat::SqlInsert => out.write_all(value.sql_literal().as_bytes())?,
            }
        }
        out.write_all(match self.format {
            ExportFormat::Csv => b"\n",
            ExportFormat::Json => b"}",
            ExportFormat::SqlInsert => b");\n",
        })?;
        self.first = false;
        Ok(())
    }
    fn finish(self) -> Result<()> {
        if self.format == ExportFormat::Json {
            self.writer.write_all(b"\n]")?;
        }
        Ok(())
    }
}

fn write_snapshot(
    out: &mut dyn Write,
    result: &SqliteResultSet,
    table: &str,
    format: ExportFormat,
) -> Result<()> {
    let mut encoder = Encoder::new(out, format, table, &result.columns)?;
    for row in &result.rows {
        encoder.row(row)?;
    }
    encoder.finish()
}

pub fn format_export(
    result: &SqliteResultSet,
    table: &str,
    format: ExportFormat,
) -> Result<String> {
    let mut bytes = Vec::new();
    write_snapshot(&mut bytes, result, table, format)?;
    Ok(String::from_utf8(bytes)?)
}

struct CancellableWriter<'a> {
    file: &'a mut std::fs::File,
    cancel: &'a std::sync::atomic::AtomicBool,
}
impl Write for CancellableWriter<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(std::io::Error::other("sqlite.work.stopped"));
        }
        self.file.write(data)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl SqliteDatabase {
    pub fn export(
        &self,
        path: &Path,
        source: ExportSource,
        table: &str,
        format: ExportFormat,
    ) -> Result<()> {
        // Never replace an open database or one of its journal files with an export.
        {
            let dest = if path.exists() {
                path.canonicalize()?
            } else {
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                parent.canonicalize()?.join(
                    path.file_name()
                        .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?,
                )
            };
            if let Ok(db) = self.path().canonicalize() {
                ensure!(
                    dest != db
                        && !["-wal", "-shm", "-journal"].iter().any(|suffix| {
                            let mut name = db.as_os_str().to_owned();
                            name.push(suffix);
                            dest.as_os_str() == name
                        }),
                    "sqlite.work.conflict"
                );
            }
        }
        oxideterm_atomic_file::durable_write_stream(path, |file| {
            let mut out = BufWriter::new(CancellableWriter {
                file,
                cancel: &self.cancel,
            });
            let result = (|| -> Result<()> {
                let sql = match source {
                    ExportSource::Binary(bytes) => {
                        out.write_all(&bytes)?;
                        return Ok(());
                    }
                    ExportSource::RemoteCopy => {
                        ensure!(
                            self.snapshot && self.mode() == crate::SqliteOpenMode::ReadOnly,
                            "sqlite.work.readonly"
                        );
                        std::io::copy(&mut std::fs::File::open(self.path())?, &mut out)?;
                        return Ok(());
                    }
                    ExportSource::Snapshot(result) => {
                        return write_snapshot(&mut out, &result, table, format);
                    }
                    ExportSource::Page(req) => format!(
                        "{} LIMIT {} OFFSET {}",
                        req.select(None, true).0,
                        req.limit,
                        req.offset
                    ),
                    ExportSource::Table(req, filtered) => req.select(None, filtered).0,
                    ExportSource::Query(sql) => sql,
                };
                let mut stmt = self.conn().prepare(&sql)?;
                ensure!(
                    stmt.readonly() && stmt.column_count() > 0,
                    "sqlite.work.readonly"
                );
                let columns = stmt
                    .column_names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let mut encoder = Encoder::new(&mut out, format, table, &columns)?;
                let mut cursor = stmt.query([])?;
                while let Some(row) = cursor.next()? {
                    let mut cells = Vec::with_capacity(columns.len());
                    for i in 0..columns.len() {
                        let v = row.get_ref(i)?;
                        if let rusqlite::types::ValueRef::Text(b) = v {
                            std::str::from_utf8(b)?;
                        }
                        cells.push(SqliteValue::from_value_ref(v));
                    }
                    encoder.row(&cells)?;
                }
                encoder.finish()
            })();
            result.map_err(std::io::Error::other)?;
            out.flush()
        })?;
        Ok(())
    }
}
