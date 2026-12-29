//! Parse one bounded line at a time. The desktop player keeps an immutable
//! private spool, so replacing the source file cannot invalidate a seek.
use super::*;
use serde::Deserialize;
use std::{
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Mutex},
};

const MAX_LINE: u64 = 64 * 1024 * 1024;
const MAX_METADATA: usize = 8 * 1024 * 1024;
const MAX_PAGES: usize = 262144;
const PAGE_BYTES: usize = 64 * 1024;
const CHUNK: usize = 16 * 1024;
const INVALID: &str = "Invalid terminal recording";
pub fn valid_size(cols: usize, rows: usize) -> bool {
    (1..=16384).contains(&cols) && (1..=16384).contains(&rows) && cols * rows <= 1_048_576
}
fn seconds(value: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(value).map_err(|_| INVALID.to_owned())
}
fn read_line(input: &mut impl BufRead, line: &mut String) -> Result<bool, String> {
    line.clear();
    let n = input
        .take(MAX_LINE + 1)
        .read_line(line)
        .map_err(|_| INVALID)?;
    if n as u64 > MAX_LINE {
        return Err("Recording line exceeds the supported size".into());
    }
    Ok(n != 0)
}

enum Row {
    Event(f64, String, String),
    Exit(f64, Option<i32>),
    Ignored(f64),
}
impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct EventVisitor;
        impl<'de> serde::de::Visitor<'de> for EventVisitor {
            type Value = Row;
            fn expecting(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                fmt.write_str("asciicast event")
            }
            fn visit_seq<S: serde::de::SeqAccess<'de>>(self, mut seq: S) -> Result<Row, S::Error> {
                use serde::de::{Error, IgnoredAny};
                let time = seq
                    .next_element::<f64>()?
                    .ok_or_else(|| S::Error::custom(INVALID))?;
                let kind = seq
                    .next_element::<String>()?
                    .ok_or_else(|| S::Error::custom(INVALID))?;
                let row = match kind.as_str() {
                    "o" | "i" | "r" | "m" => Row::Event(
                        time,
                        kind,
                        seq.next_element()?
                            .ok_or_else(|| S::Error::custom(INVALID))?,
                    ),
                    "x" => Row::Exit(
                        time,
                        seq.next_element::<serde_json::Value>()?.and_then(|v| {
                            v.as_str()
                                .and_then(|s| s.parse().ok())
                                .or_else(|| v.as_i64().and_then(|i| i.try_into().ok()))
                        }),
                    ),
                    _ => Row::Ignored(time),
                };
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(row)
            }
        }
        d.deserialize_seq(EventVisitor)
    }
}

pub(super) fn parse(
    file_name: String,
    mut input: impl BufRead,
    cancelled: impl Fn() -> bool,
    mut emit: impl FnMut(AsciicastEvent) -> Result<(), String>,
) -> Result<AsciicastRecording, String> {
    let mut line = String::new();
    if !read_line(&mut input, &mut line)? {
        return Err(INVALID.into());
    }
    let mut header: serde_json::Value = serde_json::from_str(&line).map_err(|_| INVALID)?;
    let version = match header.get("version") {
        None => 1,
        Some(v) => v.as_u64().ok_or(INVALID)?,
    };
    let dim = |value: &serde_json::Value, default: usize| -> Result<usize, String> {
        if value.is_null() && version != 3 {
            return Ok(default);
        }
        usize::try_from(value.as_u64().ok_or(INVALID)?).map_err(|_| INVALID.to_owned())
    };
    let (width, height) = match version {
        1 | 2 => (dim(&header["width"], 80)?, dim(&header["height"], 24)?),
        3 => (
            dim(&header["term"]["cols"], 80)?,
            dim(&header["term"]["rows"], 24)?,
        ),
        _ => return Err("Unsupported recording version".into()),
    };
    if !valid_size(width, height) {
        return Err("Invalid terminal dimensions".into());
    }
    let mut recording = AsciicastRecording {
        file_name,
        width,
        height,
        duration: 0.,
        events: Vec::new(),
        markers: Vec::new(),
        exit_status: None,
    };
    let mut elapsed = Duration::ZERO;
    if version == 1 {
        let stdout = header
            .get_mut("stdout")
            .and_then(|v| v.as_array_mut())
            .ok_or(INVALID)?;
        for pair in stdout {
            if cancelled() {
                return Err(INVALID.into());
            }
            let (time, data): (f64, String) =
                serde_json::from_value(pair.take()).map_err(|_| INVALID)?;
            elapsed = elapsed.checked_add(seconds(time)?).ok_or(INVALID)?;
            emit(AsciicastEvent {
                at: elapsed.as_secs_f64(),
                kind: AsciicastEventKind::Output,
                data,
            })?;
        }
    } else {
        let mut metadata = 0;
        while read_line(&mut input, &mut line)? {
            if cancelled() {
                return Err(INVALID.into());
            }
            let row = line.trim();
            if row.is_empty() || row.starts_with('#') {
                continue;
            }
            let row: Row = serde_json::from_str(row).map_err(|_| INVALID)?;
            let time = match &row {
                Row::Event(t, ..) | Row::Exit(t, ..) | Row::Ignored(t) => *t,
            };
            let delta = seconds(time)?;
            elapsed = if version == 3 {
                elapsed.checked_add(delta).ok_or(INVALID)?
            } else if delta >= elapsed {
                delta
            } else {
                return Err(INVALID.into());
            };
            let at = elapsed.as_secs_f64();
            let (tag, data) = match row {
                Row::Event(_, tag, data) => (tag, data),
                Row::Exit(_, code) => {
                    if version == 3 {
                        recording.exit_status = code;
                    }
                    continue;
                }
                Row::Ignored(_) => continue,
            };
            let kind = match tag.as_str() {
                "o" => AsciicastEventKind::Output,
                "i" => AsciicastEventKind::Input,
                "r" => AsciicastEventKind::Resize,
                "m" => {
                    let label = data;
                    metadata += label.len() + size_of::<AsciicastMarker>();
                    if metadata > MAX_METADATA {
                        return Err(INVALID.into());
                    }
                    recording.markers.push(AsciicastMarker { at, label });
                    continue;
                }
                _ => continue,
            };
            if kind == AsciicastEventKind::Resize && parse_cast_resize(&data).is_none() {
                return Err(INVALID.into());
            }
            emit(AsciicastEvent { at, kind, data })?;
        }
    }
    if version != 3
        && let Some(duration) = header.get("duration")
    {
        elapsed = elapsed.max(seconds(duration.as_f64().ok_or(INVALID)?)?);
    }
    recording.duration = elapsed.as_secs_f64();
    Ok(recording)
}

struct Page {
    first: f64,
    offset: u64,
    len: usize,
}
pub struct IndexedCast {
    file: Mutex<File>,
    pages: Vec<Page>,
}

impl IndexedCast {
    pub fn open(
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<(AsciicastRecording, Arc<Self>), String> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let input = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        Self::read(name, input, cancelled)
    }
    pub fn read(
        name: String,
        input: impl BufRead,
        cancelled: impl Fn() -> bool,
    ) -> Result<(AsciicastRecording, Arc<Self>), String> {
        let mut file = BufWriter::new(tempfile::tempfile().map_err(|e| e.to_string())?);
        let mut pages: Vec<Page> = Vec::new();
        let mut offset = 0;
        let recording = parse(name, input, &cancelled, |event| {
            if event.kind == AsciicastEventKind::Input {
                return Ok(());
            }
            let mut data = event.data.as_str();
            while !data.is_empty() {
                if cancelled() {
                    return Err(INVALID.into());
                }
                let n = data.floor_char_boundary(data.len().min(CHUNK));
                let len = 13 + n;
                if pages.last().is_none_or(|p| p.len + len > PAGE_BYTES) {
                    if pages.len() >= MAX_PAGES {
                        return Err("Recording exceeds the playback limit".into());
                    }
                    pages.push(Page {
                        first: event.at,
                        offset,
                        len: 0,
                    });
                }
                file.write_all(&event.at.to_le_bytes())
                    .and_then(|_| file.write_all(&[event.kind.as_char() as u8]))
                    .and_then(|_| file.write_all(&(n as u32).to_le_bytes()))
                    .and_then(|_| file.write_all(&data.as_bytes()[..n]))
                    .map_err(|e| e.to_string())?;
                pages.last_mut().unwrap().len += len;
                offset += len as u64;
                data = &data[n..];
            }
            Ok(())
        })?;
        let file = file.into_inner().map_err(|e| e.to_string())?;
        Ok((
            recording,
            Arc::new(Self {
                file: Mutex::new(file),
                pages,
            }),
        ))
    }
    pub fn page_due(&self, index: usize, at: f64) -> bool {
        self.pages.get(index).is_some_and(|p| p.first <= at)
    }
    pub fn page(&self, index: usize) -> std::io::Result<Vec<AsciicastEvent>> {
        let mut events = Vec::new();
        self.visit_page(index, &mut Vec::new(), |at, kind, text| {
            events.push(AsciicastEvent {
                at,
                kind,
                data: text.to_owned(),
            });
            true
        })?;
        Ok(events)
    }
    fn visit_page(
        &self,
        index: usize,
        data: &mut Vec<u8>,
        mut visit: impl FnMut(f64, AsciicastEventKind, &str) -> bool,
    ) -> std::io::Result<bool> {
        let page = self
            .pages
            .get(index)
            .ok_or_else(|| std::io::Error::other(INVALID))?;
        data.resize(page.len, 0);
        {
            let mut f = self
                .file
                .lock()
                .map_err(|_| std::io::Error::other(INVALID))?;
            f.seek(SeekFrom::Start(page.offset))?;
            f.read_exact(data)?;
        }
        let mut bytes = &data[..];
        while !bytes.is_empty() {
            let mut head = [0; 13];
            bytes.read_exact(&mut head)?;
            let at = f64::from_le_bytes(head[..8].try_into().unwrap());
            let kind = if head[8] == b'r' {
                AsciicastEventKind::Resize
            } else {
                AsciicastEventKind::Output
            };
            let n = u32::from_le_bytes(head[9..].try_into().unwrap()) as usize;
            let text = std::str::from_utf8(
                bytes
                    .get(..n)
                    .ok_or_else(|| std::io::Error::other(INVALID))?,
            )
            .map_err(|_| std::io::Error::other(INVALID))?;
            if !visit(at, kind, text) {
                return Ok(false);
            }
            bytes = &bytes[n..];
        }
        Ok(true)
    }
    pub fn search(
        &self,
        query: &str,
        cancelled: impl Fn() -> bool,
    ) -> std::io::Result<Vec<TerminalRecordingSearchResult>> {
        let mut search = search::Search::new(query);
        let mut data = Vec::new();
        for i in 0..self.pages.len() {
            if cancelled() {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            if !self.visit_page(i, &mut data, |at, kind, text| {
                search.push_parts(at, kind, text)
            })? {
                break;
            }
        }
        Ok(search.finish())
    }
}
