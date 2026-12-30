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
    stamp: (u64, Option<std::time::SystemTime>),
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
    Ok(simdutf8::compat::from_utf8(bytes)?.trim_start_matches('\u{feff}'))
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

struct Data<'a> {
    headers: Vec<String>,
    total: usize,
    consume: &'a mut dyn FnMut(Vec<Value>) -> Result<()>,
}

impl Data<'_> {
    fn emit(&mut self, row: Vec<Value>) -> Result<()> {
        ensure!(
            row.len() <= self.headers.len() && self.headers.len() <= MAX_COLUMNS,
            "sqlite.work.conflict"
        );
        self.total += 1;
        ensure!(
            self.total <= MAX_ROWS && self.total * self.headers.len() <= MAX_CELLS,
            "sqlite.work.limit"
        );
        (self.consume)(row)
    }

    fn push_record(&mut self, row: Vec<Value>) -> Result<()> {
        ensure!(row.len() <= MAX_COLUMNS, "sqlite.work.limit");
        if self.headers.is_empty() {
            self.headers = row.iter().map(display).collect();
            Ok(())
        } else {
            self.emit(row)
        }
    }
}

fn scan(
    path: &Path,
    expected: Option<&ImportPreview>,
    mut consume: impl FnMut(Vec<Value>) -> Result<()>,
) -> Result<ImportPreview> {
    let format = detect_import_format(path).context("Unsupported import format")?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    let stamp = (meta.len(), meta.modified().ok());
    ensure!(stamp.0 <= MAX_BYTES as u64, "sqlite.work.limit");
    if let Some(old) = expected {
        ensure!(
            old.stamp == stamp && old.format == format,
            "sqlite.work.conflict"
        );
    }
    let mut data = Data {
        headers: Vec::new(),
        total: 0,
        consume: &mut consume,
    };
    match format {
        ImportFormat::Csv => csv(utf8(&read_bounded(file)?)?, &mut data)?,
        ImportFormat::Json => json(utf8(&read_bounded(file)?)?, &mut data)?,
        ImportFormat::Xlsx => xlsx(file, &mut data)?,
    }
    let meta = path.metadata()?;
    ensure!(
        stamp == (meta.len(), meta.modified().ok()),
        "sqlite.work.conflict"
    );
    ensure!(!data.headers.is_empty(), "sqlite.work.empty");
    if let Some(old) = expected {
        ensure!(
            old.headers == data.headers && old.total_rows == data.total,
            "sqlite.work.conflict"
        );
    }
    Ok(ImportPreview {
        format,
        headers: data.headers,
        total_rows: data.total,
        stamp,
        sample_rows: Vec::new(),
    })
}

pub fn preview_import_file(path: &Path) -> Result<ImportPreview> {
    let mut sample = Vec::new();
    let mut preview = scan(path, None, |row| {
        if sample.len() < SAMPLE_ROWS {
            sample.push(row.iter().map(display).collect::<Vec<_>>());
        }
        Ok(())
    })?;
    for row in &mut sample {
        row.resize(preview.headers.len(), String::new());
    }
    preview.sample_rows = sample;
    Ok(preview)
}

fn csv(mut input: &str, data: &mut Data<'_>) -> Result<()> {
    let mut row = Vec::new();
    // A trailing comma still contributes an empty field to the current row.
    while !input.is_empty() || !row.is_empty() {
        ensure!(row.len() < MAX_COLUMNS, "sqlite.work.limit");
        let field = if let Some(mut tail) = input.strip_prefix('"') {
            let mut field = String::new();
            loop {
                let at = memchr::memchr(b'"', tail.as_bytes()).context("Unclosed CSV field")?;
                field.push_str(&tail[..at]);
                tail = &tail[at + 1..];
                if let Some(escaped) = tail.strip_prefix('"') {
                    field.push('"');
                    tail = escaped;
                } else {
                    input = tail;
                    break field;
                }
            }
        } else {
            let end = memchr::memchr3(b',', b'\r', b'\n', input.as_bytes()).unwrap_or(input.len());
            let (field, tail) = input.split_at(end);
            ensure!(
                memchr::memchr(b'"', field.as_bytes()).is_none(),
                "Invalid CSV quote"
            );
            input = tail;
            field.to_owned()
        };
        row.push(Value::Text(field));
        match input.as_bytes().first() {
            Some(b',') => {
                input = &input[1..];
                continue;
            }
            Some(b'\r') => {
                input = &input[1..];
                input = input.strip_prefix('\n').unwrap_or(input);
            }
            Some(b'\n') => input = &input[1..],
            None => {}
            _ => bail!("Invalid CSV field separator"),
        }
        data.push_record(std::mem::take(&mut row))?;
    }
    Ok(())
}

fn xlsx(file: File, data: &mut Data<'_>) -> Result<()> {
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
    read_sheet_xml(&sheet, &mut shared, Some(data))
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
    mut data: Option<&mut Data<'_>>,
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
            Event::Text(s) if capture => text.push_str(simdutf8::compat::from_utf8(s.as_ref())?),
            Event::CData(s) if capture => text.push_str(simdutf8::compat::from_utf8(s.as_ref())?),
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
        on_progress: impl FnMut(ImportProgress),
    ) -> Result<ImportSummary> {
        self.require_idle_writer()?;
        self.import_previewed_file(path, &preview_import_file(path)?, options, on_progress)
    }

    pub fn import_previewed_file(
        &mut self,
        path: &Path,
        data: &ImportPreview,
        options: &ImportOptions,
        mut on_progress: impl FnMut(ImportProgress),
    ) -> Result<ImportSummary> {
        self.require_idle_writer()?;
        ident(&options.table)?;
        let table = qualified(&options.table);
        let total = data.total_rows;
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
        scan(path, Some(data), |row| {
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
            processed += 1;
            if processed < total && processed.is_multiple_of(options.batch_size.max(1)) {
                on_progress(ImportProgress { processed, total });
            }
            Ok(())
        })?;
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

fn json(input: &str, data: &mut Data<'_>) -> Result<()> {
    // Bound allocation for densely packed arrays before building a JSON tree.
    let mut nodes = 0;
    let mut bytes = input.as_bytes();
    while let Some((&b, rest)) = bytes.split_first() {
        bytes = rest;
        if b == b'"' {
            // Skip string payloads; serde_json still validates escapes and termination.
            loop {
                let Some(at) = memchr::memchr2(b'"', b'\\', bytes) else {
                    bytes = &[];
                    break;
                };
                if bytes[at] == b'"' {
                    bytes = &bytes[at + 1..];
                    break;
                }
                bytes = bytes.get(at + 2..).unwrap_or_default();
            }
        } else if matches!(b, b',' | b'[' | b'{') {
            nodes += 1;
            ensure!(nodes <= MAX_CELLS + MAX_ROWS, "sqlite.work.limit");
        }
    }
    // Discover new fields in encounter order. A missing suffix is NULL,
    // including rows consumed before a later object introduced a column.
    struct Rows<'a, 'b>(&'a mut Data<'b>);
    impl<'de> serde::de::Visitor<'de> for Rows<'_, '_> {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of records")
        }
        fn visit_seq<S: serde::de::SeqAccess<'de>>(
            self,
            mut seq: S,
        ) -> std::result::Result<Self::Value, S::Error> {
            let data = self.0;
            let mut objects = None;
            let mut positions = HashMap::<String, usize>::new();
            while let Some(row) = seq.next_element::<serde_json::Value>()? {
                let result = (|| -> Result<()> {
                    let cells = if *objects.get_or_insert(row.is_object()) {
                        let object = row.as_object().context("Expected JSON object")?;
                        let mut cells = vec![Value::Null; data.headers.len()];
                        for (name, v) in object {
                            let index = if let Some(&index) = positions.get(name) {
                                index
                            } else {
                                let i = data.headers.len();
                                ensure!(i < MAX_COLUMNS, "sqlite.work.limit");
                                positions.insert(name.clone(), i);
                                data.headers.push(name.clone());
                                cells.push(Value::Null);
                                i
                            };
                            cells[index] = json_cell(v);
                        }
                        cells
                    } else {
                        let array = row.as_array().context("Expected JSON array")?;
                        ensure!(array.len() <= MAX_COLUMNS, "sqlite.work.limit");
                        while data.headers.len() < array.len() {
                            data.headers
                                .push(format!("column{}", data.headers.len() + 1));
                        }
                        array.iter().map(json_cell).collect()
                    };
                    data.emit(cells)
                })();
                result.map_err(serde::de::Error::custom)?;
            }
            Ok(())
        }
    }
    let mut parser = serde_json::Deserializer::from_str(input);
    serde::Deserializer::deserialize_seq(&mut parser, Rows(data))?;
    parser.end()?;
    Ok(())
}
