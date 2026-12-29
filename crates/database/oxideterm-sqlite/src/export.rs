// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SqliteDatabase, SqliteResultSet, SqliteTableBrowseRequest, SqliteValue, quote_sqlite_ident,
};
use anyhow::{Result, ensure};
use std::{
    collections::HashSet,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
    SqlInsert,
    Markdown,
    Xlsx,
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

fn markdown(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], "<br>")
}

fn xlsx_text(out: &mut dyn Write, text: &str) -> Result<()> {
    ensure!(
        text.encode_utf16().count() <= 32767
            && !text.chars().any(|c| {
                (c < ' ' && !matches!(c, '\t' | '\r' | '\n'))
                    || matches!(c, '\u{fffe}' | '\u{ffff}')
            }),
        "sqlite.work.limit"
    );
    let escaped = quick_xml::escape::escape(text).replace('\r', "&#13;");
    write!(
        out,
        r#"<c t="inlineStr"><is><t xml:space="preserve">{escaped}</t></is></c>"#
    )?;
    Ok(())
}

fn spreadsheet_value(value: &SqliteValue) -> String {
    if let SqliteValue::Blob(bytes) = value {
        use std::fmt::Write;
        let mut text = String::from("0x");
        for b in bytes {
            let _ = write!(text, "{b:02X}");
        }
        text
    } else {
        value.display_raw()
    }
}

// Workbook relationships resolve relative to the part that owns them.
const WORKBOOK_PARTS: [(&str, &str); 4] = [
    (
        "[Content_Types].xml",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#,
    ),
    (
        "_rels/.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
    ),
    (
        "xl/workbook.xml",
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
    ),
    (
        "xl/_rels/workbook.xml.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#,
    ),
];

fn write_result(
    out: &mut (impl Write + Seek),
    format: ExportFormat,
    encode: impl FnOnce(&mut dyn Write) -> Result<()>,
) -> Result<()> {
    if format != ExportFormat::Xlsx {
        return encode(out);
    }
    let mut archive = zip::ZipWriter::new(out);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, contents) in WORKBOOK_PARTS {
        archive.start_file(name, options)?;
        archive.write_all(contents.as_bytes())?;
    }
    archive.start_file("xl/worksheets/sheet1.xml", options.large_file(true))?;
    {
        let mut sheet = BufWriter::new(&mut archive);
        encode(&mut sheet)?;
        sheet.flush()?;
    }
    archive.finish()?;
    Ok(())
}

struct Encoder<'a> {
    writer: &'a mut dyn Write,
    format: ExportFormat,
    names: Vec<String>,
    prefix: String,
    first: bool,
    row_number: usize,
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
            ExportFormat::Markdown => {
                writeln!(
                    writer,
                    "| {} |",
                    names
                        .iter()
                        .map(|s| markdown(s))
                        .collect::<Vec<_>>()
                        .join(" | ")
                )?;
                writeln!(writer, "|{}", " --- |".repeat(names.len()))?;
            }
            ExportFormat::Xlsx => {
                ensure!(names.len() <= 16384, "sqlite.work.limit");
                writer.write_all(br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1">"#)?;
                for name in &names {
                    xlsx_text(writer, name)?;
                }
                writer.write_all(b"</row>")?;
            }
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
            row_number: 1,
        })
    }
    fn row(&mut self, values: &[SqliteValue]) -> Result<()> {
        let out = &mut self.writer;
        match self.format {
            ExportFormat::SqlInsert => out.write_all(self.prefix.as_bytes())?,
            ExportFormat::Json => out.write_all(if self.first { b"\n{" } else { b",\n{" })?,
            ExportFormat::Markdown => out.write_all(b"| ")?,
            ExportFormat::Xlsx => {
                self.row_number += 1;
                ensure!(self.row_number <= 1_048_576, "sqlite.work.limit");
                write!(out, r#"<row r="{}">"#, self.row_number)?;
            }
            _ => {}
        }
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                out.write_all(match self.format {
                    ExportFormat::Csv => b",",
                    ExportFormat::Markdown => b" | ",
                    ExportFormat::Xlsx => b"",
                    _ => b", ",
                })?;
            }
            ensure!(
                !matches!(value, SqliteValue::Deferred { .. }),
                "sqlite.work.limit"
            );
            match self.format {
                ExportFormat::Markdown => {
                    out.write_all(markdown(&spreadsheet_value(value)).as_bytes())?
                }
                ExportFormat::Xlsx => match value {
                    SqliteValue::Null => out.write_all(b"<c/>")?,
                    SqliteValue::Integer(n) => write!(out, "<c><v>{n}</v></c>")?,
                    SqliteValue::Real(n) if n.is_finite() => write!(out, "<c><v>{n}</v></c>")?,
                    _ => xlsx_text(*out, &spreadsheet_value(value))?,
                },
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
            ExportFormat::Markdown => b" |\n",
            ExportFormat::Xlsx => b"</row>",
        })?;
        self.first = false;
        Ok(())
    }
    fn finish(self) -> Result<()> {
        if self.format == ExportFormat::Json {
            self.writer.write_all(b"\n]")?;
        } else if self.format == ExportFormat::Xlsx {
            self.writer.write_all(b"</sheetData></worksheet>")?;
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
    ensure!(
        format != ExportFormat::Xlsx,
        "XLSX requires a file destination"
    );
    let mut bytes = Vec::new();
    write_snapshot(&mut bytes, result, table, format)?;
    Ok(String::from_utf8(bytes)?)
}

struct CancellableWriter<'a> {
    file: &'a mut std::fs::File,
    cancel: &'a std::sync::atomic::AtomicBool,
}
impl Seek for CancellableWriter<'_> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(pos)
    }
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
        self.export_to_path(path, source, table, format)
    }

    pub fn export_to_path(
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
                        return write_result(&mut out, format, |writer| {
                            write_snapshot(writer, &result, table, format)
                        });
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
                write_result(&mut out, format, |writer| {
                    let mut encoder = Encoder::new(writer, format, table, &columns)?;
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
                })
            })();
            result.map_err(std::io::Error::other)?;
            out.flush()
        })?;
        Ok(())
    }
}
