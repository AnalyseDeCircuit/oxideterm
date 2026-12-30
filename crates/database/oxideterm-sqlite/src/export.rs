// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SqliteDatabase, SqliteResultSet, SqliteTableBrowseRequest, SqliteValue, quote_sqlite_ident,
};
use anyhow::{Result, ensure};
use rusqlite::types::ValueRef;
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

pub fn write_delimited_field(out: &mut dyn Write, field: &str, delimiter: u8) -> Result<()> {
    let bytes = field.as_bytes();
    if memchr::memchr3(delimiter, b'\n', b'\r', bytes).is_some()
        || memchr::memchr(b'"', bytes).is_some()
    {
        write_quoted_field(out, field, b'"')
    } else {
        Ok(out.write_all(bytes)?)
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

fn write_hex(out: &mut dyn Write, bytes: &[u8]) -> Result<()> {
    use hex_simd::{AsOut, AsciiCase};
    let mut buf = [std::mem::MaybeUninit::<u8>::uninit(); 4096];
    for chunk in bytes.chunks(buf.len() / 2) {
        let encoded = hex_simd::encode(chunk, buf.as_mut_slice().as_out(), AsciiCase::Upper);
        out.write_all(encoded)?;
    }
    Ok(())
}

pub fn write_quoted_field(out: &mut dyn Write, text: &str, quote: u8) -> Result<()> {
    out.write_all(&[quote])?;
    let bytes = text.as_bytes();
    let mut start = 0;
    for at in memchr::memchr_iter(quote, bytes) {
        out.write_all(&bytes[start..=at])?;
        out.write_all(&[quote])?;
        start = at + 1;
    }
    out.write_all(&bytes[start..])?;
    out.write_all(&[quote])?;
    Ok(())
}

// Snapshot text is already UTF-8. Validate only raw SQLite text at the boundary.
enum ExportCell<'a> {
    Null,
    Integer(i64),
    Real(f64),
    Text(&'a str),
    Blob(&'a [u8]),
}

fn borrowed(value: &SqliteValue) -> Result<ExportCell<'_>> {
    Ok(match value {
        SqliteValue::Null => ExportCell::Null,
        SqliteValue::Integer(v) => ExportCell::Integer(*v),
        SqliteValue::Real(v) => ExportCell::Real(*v),
        SqliteValue::Text(v) => ExportCell::Text(v),
        SqliteValue::Blob(v) => ExportCell::Blob(v),
        SqliteValue::Deferred { .. } => anyhow::bail!("sqlite.work.limit"),
    })
}

fn from_sqlite(value: ValueRef<'_>) -> Result<ExportCell<'_>> {
    Ok(match value {
        ValueRef::Null => ExportCell::Null,
        ValueRef::Integer(v) => ExportCell::Integer(v),
        ValueRef::Real(v) => ExportCell::Real(v),
        ValueRef::Text(bytes) => ExportCell::Text(simdutf8::compat::from_utf8(bytes)?),
        ValueRef::Blob(bytes) => ExportCell::Blob(bytes),
    })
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
            ExportFormat::Csv => {
                for (i, name) in names.iter().enumerate() {
                    if i != 0 {
                        writer.write_all(b",")?;
                    }
                    write_delimited_field(writer, name, b',')?;
                }
                writer.write_all(b"\n")?;
            }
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
    fn row<'row>(&mut self, values: impl Iterator<Item = Result<ExportCell<'row>>>) -> Result<()> {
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
        for (i, value) in values.enumerate() {
            if i > 0 {
                out.write_all(match self.format {
                    ExportFormat::Csv => b",",
                    ExportFormat::Markdown => b" | ",
                    ExportFormat::Xlsx => b"",
                    _ => b", ",
                })?;
            }
            let value = value?;
            if self.format == ExportFormat::Json {
                serde_json::to_writer(&mut **out, &self.names[i])?;
                out.write_all(b": ")?;
            }
            match value {
                ExportCell::Blob(bytes) => {
                    let (start, end): (&[u8], &[u8]) = match self.format {
                        ExportFormat::SqlInsert => (b"X'", b"'"),
                        ExportFormat::Json => (b"\"0x", b"\""),
                        ExportFormat::Xlsx => {
                            ensure!(bytes.len() <= (32767 - 2) / 2, "sqlite.work.limit");
                            (
                                br#"<c t="inlineStr"><is><t xml:space="preserve">0x"#,
                                b"</t></is></c>",
                            )
                        }
                        _ => (b"0x", b""),
                    };
                    out.write_all(start)?;
                    write_hex(*out, bytes)?;
                    out.write_all(end)?;
                }
                ExportCell::Text(text) => match self.format {
                    ExportFormat::Json => serde_json::to_writer(&mut **out, text)?,
                    ExportFormat::Markdown => out.write_all(markdown(text).as_bytes())?,
                    ExportFormat::Xlsx => xlsx_text(*out, text)?,
                    ExportFormat::SqlInsert => write_quoted_field(*out, text, b'\'')?,
                    ExportFormat::Csv => write_delimited_field(*out, text, b',')?,
                },
                ExportCell::Null => out.write_all(match self.format {
                    ExportFormat::Csv => b"",
                    ExportFormat::Json => b"null",
                    ExportFormat::Xlsx => b"<c/>",
                    _ => b"NULL",
                })?,
                ExportCell::Integer(n) if self.format == ExportFormat::Xlsx => {
                    write!(out, "<c><v>{n}</v></c>")?
                }
                ExportCell::Integer(n) => write!(out, "{n}")?,
                ExportCell::Real(n) => match self.format {
                    ExportFormat::Json => serde_json::to_writer(&mut **out, &n)?,
                    ExportFormat::Xlsx if n.is_finite() => write!(out, "<c><v>{n}</v></c>")?,
                    ExportFormat::Xlsx => xlsx_text(*out, &n.to_string())?,
                    ExportFormat::SqlInsert if !n.is_finite() => out.write_all(b"NULL")?,
                    _ => write!(out, "{n}")?,
                },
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
        encoder.row(row.iter().map(borrowed))?;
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
                        encoder.row((0..columns.len()).map(|i| from_sqlite(row.get_ref(i)?)))?;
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
