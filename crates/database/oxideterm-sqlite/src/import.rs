// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteDatabase, ddl::ident, query::qualified};
use anyhow::{Context, Result, bail, ensure};
use quick_xml::events::Event;
use rusqlite::{TransactionBehavior, params_from_iter, types::Value};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::Ordering,
};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 2_000;
const MAX_CELLS: usize = 1_000_000;
const SAMPLE_ROWS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFormat {
    Csv,
    Json,
    Xlsx,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub format: ImportFormat,
    pub headers: Vec<String>,
    pub sample_rows: Vec<Vec<String>>,
    pub total_rows: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportColumnMapping {
    pub source_index: usize,
    pub target_column: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportOptions {
    pub table: String,
    pub create_table: bool,
    pub batch_size: usize,
    pub mappings: Vec<ImportColumnMapping>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportProgress {
    pub processed: usize,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub inserted: usize,
    pub skipped: usize,
}

pub fn detect_import_format(path: &Path) -> Option<ImportFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "csv" => Some(ImportFormat::Csv),
        "json" => Some(ImportFormat::Json),
        "xlsx" => Some(ImportFormat::Xlsx),
        _ => None,
    }
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "sqlite.work.limit");
    Ok(bytes)
}

fn utf8(bytes: &[u8]) -> Result<&str> {
    Ok(std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}'))
}

fn display(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Integer(n) => n.to_string(),
        Value::Real(n) => n.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(_) => unreachable!("source files contain no binary cells"),
    }
}

#[derive(Default)]
struct Data {
    headers: Vec<String>,
    rows: Vec<Vec<Value>>,
}

impl Data {
    fn push_record(&mut self, row: Vec<Value>) -> Result<()> {
        ensure!(
            row.len() <= MAX_COLUMNS && self.rows.len() < MAX_ROWS,
            "sqlite.work.limit"
        );
        if self.headers.is_empty() {
            self.headers = row.iter().map(display).collect();
        } else {
            ensure!(row.len() <= self.headers.len(), "sqlite.work.conflict");
            ensure!(
                (self.rows.len() + 1) * self.headers.len() <= MAX_CELLS,
                "sqlite.work.limit"
            );
            self.rows.push(row);
        }
        Ok(())
    }

    fn load(path: &Path) -> Result<(ImportFormat, Self)> {
        let format = detect_import_format(path).context("Unsupported import format")?;
        let file = File::open(path)?;
        ensure!(
            file.metadata()?.len() <= MAX_BYTES as u64,
            "sqlite.work.limit"
        );
        let data = match format {
            ImportFormat::Csv => csv(utf8(&read_bounded(file)?)?)?,
            ImportFormat::Json => json(utf8(&read_bounded(file)?)?)?,
            ImportFormat::Xlsx => xlsx(file)?,
        };
        ensure!(!data.headers.is_empty(), "sqlite.work.empty");
        Ok((format, data))
    }
}

pub fn preview_import_file(path: &Path) -> Result<ImportPreview> {
    let (format, data) = Data::load(path)?;
    let sample_rows = data
        .rows
        .iter()
        .take(SAMPLE_ROWS)
        .map(|row| {
            let mut cells: Vec<_> = row.iter().map(display).collect();
            cells.resize(data.headers.len(), String::new());
            cells
        })
        .collect();
    Ok(ImportPreview {
        format,
        headers: data.headers,
        sample_rows,
        total_rows: data.rows.len(),
    })
}

fn csv(input: &str) -> Result<Data> {
    let mut data = Data::default();
    let mut chars = input.chars().peekable();
    let mut row = Vec::new();
    while chars.peek().is_some() || !row.is_empty() {
        ensure!(row.len() < MAX_COLUMNS, "sqlite.work.limit");
        let mut field = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                let ch = chars.next().context("Unclosed CSV field")?;
                if ch == '"' && chars.next_if_eq(&'"').is_none() {
                    break;
                }
                field.push(ch);
            }
        } else {
            while let Some(ch) = chars.next_if(|c| !matches!(*c, ',' | '\r' | '\n')) {
                ensure!(ch != '"', "Invalid CSV quote");
                field.push(ch);
            }
        }
        row.push(Value::Text(field));
        match chars.next() {
            Some(',') => continue,
            Some('\r') => {
                chars.next_if_eq(&'\n');
            }
            Some('\n') | None => {}
            _ => bail!("Invalid CSV field separator"),
        }
        data.push_record(std::mem::take(&mut row))?;
    }
    Ok(data)
}

fn xlsx(file: File) -> Result<Data> {
    let mut zip = zip::ZipArchive::new(file)?;
    let mut shared = Vec::new();
    match zip.by_name("xl/sharedStrings.xml") {
        Ok(part) => {
            let bytes = read_bounded(part)?;
            read_sheet_xml(&bytes, &mut shared, None)?;
        }
        Err(zip::result::ZipError::FileNotFound) => {}
        Err(err) => return Err(err.into()),
    }
    let sheet = read_bounded(zip.by_name("xl/worksheets/sheet1.xml")?)?;
    let mut data = Data::default();
    read_sheet_xml(&sheet, &mut shared, Some(&mut data))?;
    Ok(data)
}

fn cell_column(reference: &[u8]) -> Result<usize> {
    let mut n = 0;
    for b in reference.iter().take_while(|b| b.is_ascii_alphabetic()) {
        n = n * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1;
        ensure!(n <= MAX_COLUMNS, "sqlite.work.limit");
    }
    n.checked_sub(1)
        .context("Invalid spreadsheet cell reference")
}

fn read_sheet_xml(
    bytes: &[u8],
    shared: &mut Vec<String>,
    mut data: Option<&mut Data>,
) -> Result<()> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    reader.config_mut().expand_empty_elements = true;
    let mut row = Vec::new();
    let mut cell_type = String::new();
    let mut text = String::new();
    let mut capture = false;
    let mut depth = 0usize;
    let mut expanded = 0;
    let mut in_row = false;
    let mut in_cell = false;
    let mut has_value = false;
    loop {
        match reader.read_event()? {
            Event::Start(tag) => {
                depth += 1;
                ensure!(depth <= 64, "sqlite.work.limit");
                match tag.local_name().as_ref() {
                    b"row" if data.is_some() => {
                        ensure!(!in_row, "Invalid worksheet row");
                        in_row = true;
                    }
                    b"c" if data.is_some() => {
                        ensure!(in_row && !in_cell, "Invalid worksheet cell");
                        in_cell = true;
                        cell_type.clear();
                        text.clear();
                        has_value = false;
                        for attr in tag.attributes() {
                            let attr = attr?;
                            match attr.key.as_ref() {
                                b"t" => cell_type.push_str(std::str::from_utf8(&attr.value)?),
                                b"r" => {
                                    let col = cell_column(&attr.value)?;
                                    ensure!(col >= row.len(), "Invalid worksheet column order");
                                    row.resize(col, Value::Null);
                                }
                                _ => {}
                            }
                        }
                        ensure!(row.len() < MAX_COLUMNS, "sqlite.work.limit");
                    }
                    b"si" if data.is_none() => {
                        text.clear();
                        in_cell = true;
                    }
                    b"t" | b"v" if in_cell => {
                        capture = true;
                        has_value = true;
                    }
                    _ => {}
                }
            }
            Event::Text(s) if capture => text.push_str(std::str::from_utf8(s.as_ref())?),
            Event::CData(s) if capture => text.push_str(std::str::from_utf8(s.as_ref())?),
            Event::GeneralRef(r) if capture => {
                let entity = format!("&{};", std::str::from_utf8(r.as_ref())?);
                text.push_str(&quick_xml::escape::unescape(&entity)?);
            }
            Event::End(tag) => {
                depth = depth.checked_sub(1).context("Unexpected XML end")?;
                match tag.local_name().as_ref() {
                    b"t" | b"v" => capture = false,
                    b"si" if data.is_none() => {
                        ensure!(shared.len() < MAX_CELLS, "sqlite.work.limit");
                        shared.push(std::mem::take(&mut text));
                        in_cell = false;
                    }
                    b"c" if data.is_some() => {
                        in_cell = false;
                        let cell = match cell_type.as_str() {
                            _ if !has_value => Value::Null,
                            "s" => {
                                let s = shared
                                    .get(text.trim().parse::<usize>()?)
                                    .context("Invalid shared string index")?;
                                expanded += s.len();
                                ensure!(expanded <= MAX_BYTES, "sqlite.work.limit");
                                Value::Text(s.clone())
                            }
                            "" | "n" if text.is_empty() => Value::Null,
                            "" | "n" => {
                                if let Ok(i) = text.trim().parse::<i64>() {
                                    Value::Integer(i)
                                } else {
                                    let f = text.trim().parse::<f64>()?;
                                    ensure!(f.is_finite(), "Invalid spreadsheet number");
                                    Value::Real(f)
                                }
                            }
                            "b" => Value::Integer(text.trim().parse()?),
                            _ => Value::Text(std::mem::take(&mut text)),
                        };
                        row.push(cell);
                    }
                    b"row" if in_row => {
                        in_row = false;
                        if !row.is_empty() {
                            data.as_deref_mut()
                                .context("Invalid worksheet")?
                                .push_record(std::mem::take(&mut row))?;
                        }
                    }
                    _ => {}
                }
            }
            Event::DocType(_) => bail!("Unsupported XML document type"),
            Event::Eof => {
                ensure!(depth == 0, "Truncated spreadsheet");
                return Ok(());
            }
            _ => {}
        }
    }
}

impl SqliteDatabase {
    pub fn import_file(
        &mut self,
        path: &Path,
        options: &ImportOptions,
        mut on_progress: impl FnMut(ImportProgress),
    ) -> Result<ImportSummary> {
        self.require_idle_writer()?;
        ident(&options.table)?;
        let table = qualified(&options.table);
        let (_, data) = Data::load(path)?;
        let total = data.rows.len();
        let defaults;
        let mappings = if options.mappings.is_empty() {
            defaults = data
                .headers
                .iter()
                .cloned()
                .enumerate()
                .map(|(source_index, target_column)| ImportColumnMapping {
                    source_index,
                    target_column,
                })
                .collect::<Vec<_>>();
            &defaults
        } else {
            &options.mappings
        };
        let mut targets = HashSet::new();
        let mut columns = Vec::new();
        for mapping in mappings {
            ensure!(
                mapping.source_index < data.headers.len()
                    && targets.insert(mapping.target_column.to_ascii_lowercase()),
                "sqlite.work.conflict"
            );
            columns.push(ident(&mapping.target_column)?);
        }
        let columns_sql = columns.join(", ");
        let placeholders = vec!["?"; columns.len()].join(", ");
        let sql = format!("INSERT INTO {table} ({columns_sql}) VALUES ({placeholders})");
        let cancel = self.cancel.clone();
        let tx = self
            .conn_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if options.create_table {
            // No declared affinity: preserve JSON/XLSX storage classes and CSV leading zeroes.
            tx.execute(&format!("CREATE TABLE {table} ({columns_sql})"), [])?;
        }
        let mut summary = ImportSummary::default();
        let mut insert = tx.prepare(&sql)?;
        let mut processed = 0;
        for batch in data.rows.chunks(options.batch_size.max(1)) {
            for row in batch {
                ensure!(!cancel.load(Ordering::Acquire), "sqlite.work.stopped");
                let params = mappings
                    .iter()
                    .map(|m| row.get(m.source_index).unwrap_or(&Value::Null));
                let changes = insert.execute(params_from_iter(params))?;
                if changes == 0 {
                    summary.skipped += 1;
                } else {
                    summary.inserted += 1;
                }
            }
            processed += batch.len();
            if processed < total {
                on_progress(ImportProgress { processed, total });
            }
        }
        drop(insert);
        ensure!(!cancel.load(Ordering::Acquire), "sqlite.work.stopped");
        tx.commit()?;
        self.invalidate();
        on_progress(ImportProgress { processed, total });
        Ok(summary)
    }

    pub fn restore_sql_file(
        &mut self,
        path: &Path,
        mut on_progress: impl FnMut(usize, usize),
    ) -> Result<usize> {
        self.require_idle_writer()?;
        let bytes = read_bounded(File::open(path)?)?;
        self.run_statements(utf8(&bytes)?, true, &mut on_progress)
    }
}

fn json_cell(v: &serde_json::Value) -> Value {
    use serde_json::Value as Json;
    match v {
        Json::Null => Value::Null,
        Json::String(s) => Value::Text(s.clone()),
        Json::Bool(b) => Value::Integer(i64::from(*b)),
        Json::Number(n) if n.is_i64() => Value::Integer(n.as_i64().unwrap()),
        Json::Number(n) if n.is_f64() => Value::Real(n.as_f64().unwrap()),
        _ => Value::Text(v.to_string()),
    }
}

fn json(input: &str) -> Result<Data> {
    // Bound allocation for densely packed arrays before building a JSON tree.
    let mut quoted = false;
    let mut escaped = false;
    let mut nodes = 0;
    for b in input.bytes() {
        if escaped {
            escaped = false;
        } else if quoted && b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            quoted = !quoted;
        } else if !quoted && matches!(b, b',' | b'[' | b'{') {
            nodes += 1;
            ensure!(nodes <= MAX_CELLS + MAX_ROWS, "sqlite.work.limit");
        }
    }
    let rows: Vec<serde_json::Value> = serde_json::from_str(input)?;
    ensure!(rows.len() <= MAX_ROWS, "sqlite.work.limit");
    let mut data = Data::default();
    if rows.first().is_some_and(|row| row.is_object()) {
        let mut positions = HashMap::<&str, usize>::new();
        for row in &rows {
            for name in row.as_object().context("Expected JSON object")?.keys() {
                if !positions.contains_key(name.as_str()) {
                    ensure!(positions.len() < MAX_COLUMNS, "sqlite.work.limit");
                    positions.insert(name.as_str(), data.headers.len());
                    data.headers.push(name.clone());
                }
            }
        }
        ensure!(
            data.headers.len() * rows.len() <= MAX_CELLS,
            "sqlite.work.limit"
        );
        for row in &rows {
            let mut cells = vec![Value::Null; data.headers.len()];
            for (name, v) in row.as_object().context("Expected JSON object")? {
                cells[positions[name.as_str()]] = json_cell(v);
            }
            data.rows.push(cells);
        }
    } else {
        // Arrays have no field names. Never discard their first data row.
        for row in rows {
            let cells = row.as_array().context("Expected JSON array")?;
            ensure!(cells.len() <= MAX_COLUMNS, "sqlite.work.limit");
            while data.headers.len() < cells.len() {
                data.headers
                    .push(format!("column{}", data.headers.len() + 1));
            }
            data.rows.push(cells.iter().map(json_cell).collect());
        }
        ensure!(
            data.headers.len() * data.rows.len() <= MAX_CELLS,
            "sqlite.work.limit"
        );
    }
    Ok(data)
}
