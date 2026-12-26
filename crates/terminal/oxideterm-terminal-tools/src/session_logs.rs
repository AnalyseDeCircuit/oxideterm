// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Safe read-only browsing, chunked loading, and SGR-only parsing for terminal
//! session log files. All filesystem access is strictly confined to the
//! configured log root and refuses to follow symbolic links.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

/// Default logical chunk size (128 KiB) for incremental log viewing.
pub const SESSION_LOG_DEFAULT_CHUNK_BYTES: usize = 128 * 1024;
const MAX_SCAN_DEPTH: usize = 4;
const MAX_LOG_FILES: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLogEntry {
    /// Forward-slash relative path inside the session log root directory.
    pub relative_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLogChunk {
    pub offset: u64,
    pub next_offset: u64,
    pub total_bytes: u64,
    pub content: String,
    pub has_prev: bool,
    pub has_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogAnsiColor {
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogSpanStyle {
    pub fg: Option<LogAnsiColor>,
    pub bg: Option<LogAnsiColor>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledLogSpan {
    pub text: String,
    pub style: LogSpanStyle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyledLogLine {
    pub spans: Vec<StyledLogSpan>,
}

impl StyledLogLine {
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            out.push_str(&span.text);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.text.is_empty())
    }
}

fn ensure_real_root_dir(root: &Path) -> io::Result<PathBuf> {
    let meta = fs::symlink_metadata(root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "session log root must be a real directory",
        ));
    }
    fs::canonicalize(root)
}

/// Lists regular log files under `root` (supporting nested directory templates
/// up to `MAX_SCAN_DEPTH`), refusing symbolic links and sorting newest first.
pub fn list_session_logs(root: &Path) -> io::Result<Vec<SessionLogEntry>> {
    let canonical_root = match ensure_real_root_dir(root) {
        Ok(path) => path,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };

    let mut entries = Vec::new();
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(canonical_root.clone(), String::new(), 0)];

    while let Some((dir, rel_prefix, depth)) = stack.pop() {
        let read_dir = match fs::read_dir(&dir) {
            Ok(iter) => iter,
            Err(_) => continue,
        };
        for item in read_dir.flatten() {
            if entries.len() >= MAX_LOG_FILES {
                break;
            }
            let path = item.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let rel = if rel_prefix.is_empty() {
                name.clone()
            } else {
                format!("{rel_prefix}/{name}")
            };
            if meta.is_dir() {
                if depth < MAX_SCAN_DEPTH {
                    stack.push((path, rel, depth + 1));
                }
            } else if meta.is_file() {
                let Ok(canonical_file) = fs::canonicalize(&path) else {
                    continue;
                };
                if !canonical_file.starts_with(&canonical_root) || canonical_file == canonical_root
                {
                    continue;
                }
                entries.push(SessionLogEntry {
                    relative_path: rel,
                    file_name: name,
                    size_bytes: meta.len(),
                    modified: meta.modified().ok(),
                });
            }
        }
    }

    entries.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.relative_path.cmp(&b.relative_path))
    });
    Ok(entries)
}

/// Validates and resolves `relative_path` strictly inside `root` without
/// following any symbolic link along any path component.
pub fn resolve_session_log_path(root: &Path, relative_path: &str) -> io::Result<PathBuf> {
    if relative_path.is_empty()
        || relative_path.contains('\\')
        || relative_path.contains('\0')
        || relative_path.starts_with('/')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session log relative path",
        ));
    }

    let canonical_root = ensure_real_root_dir(root)?;
    let mut current = canonical_root.clone();
    let mut components = Vec::new();
    for component in Path::new(relative_path).components() {
        match component {
            Component::Normal(part) => components.push(part),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "session log path must stay inside log directory",
                ));
            }
        }
    }
    if components.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty session log path",
        ));
    }

    let last_index = components.len() - 1;
    for (idx, part) in components.into_iter().enumerate() {
        current.push(part);
        let meta = fs::symlink_metadata(&current)?;
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "symbolic links are not permitted in session log viewer",
            ));
        }
        if idx < last_index {
            if !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "intermediate log path component is not a directory",
                ));
            }
        } else if !meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "session log target must be a regular file",
            ));
        }
    }

    let canonical_target = fs::canonicalize(&current)?;
    if !canonical_target.starts_with(&canonical_root) || canonical_target == canonical_root {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "session log target escapes log directory",
        ));
    }
    Ok(canonical_target)
}

/// Reads a single bounded UTF-8-aligned byte chunk from a validated log file.
pub fn read_session_log_chunk(
    root: &Path,
    relative_path: &str,
    offset: u64,
    max_bytes: usize,
) -> io::Result<SessionLogChunk> {
    let path = resolve_session_log_path(root, relative_path)?;
    let mut file = File::open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "session log target must be a regular file",
        ));
    }
    let total_bytes = meta.len();
    let clamped_offset = offset.min(total_bytes);
    let read_limit = max_bytes.max(1024);

    file.seek(SeekFrom::Start(clamped_offset))?;
    let mut raw = Vec::with_capacity(read_limit.min((total_bytes - clamped_offset) as usize));
    file.take(read_limit as u64).read_to_end(&mut raw)?;

    // If seeking landed inside a multi-byte UTF-8 sequence, skip up to 3
    // leading continuation bytes so chunks stay cleanly aligned.
    let mut lead_skip = 0usize;
    if clamped_offset > 0 {
        while lead_skip < raw.len()
            && lead_skip < 3
            && (raw[lead_skip] & 0b1100_0000) == 0b1000_0000
        {
            lead_skip += 1;
        }
    }
    let slice = &raw[lead_skip..];
    let reached_eof = clamped_offset + raw.len() as u64 >= total_bytes;
    let valid_end = if reached_eof {
        slice.len()
    } else {
        trim_incomplete_utf8_tail(slice)
    };
    let effective_offset = clamped_offset + lead_skip as u64;
    let next_offset = (effective_offset + valid_end as u64).min(total_bytes);
    let content = String::from_utf8_lossy(&slice[..valid_end]).into_owned();

    Ok(SessionLogChunk {
        offset: effective_offset,
        next_offset,
        total_bytes,
        content,
        has_prev: clamped_offset > 0,
        has_next: next_offset < total_bytes,
    })
}

/// Computes the byte offset of the last chunk so callers can jump directly to
/// the tail of large log files without reading earlier chunks.
pub fn tail_chunk_offset(total_bytes: u64, chunk_bytes: usize) -> u64 {
    let chunk = chunk_bytes.max(1024) as u64;
    total_bytes.saturating_sub(chunk)
}

fn trim_incomplete_utf8_tail(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(err) => {
            // Walk back only if the final bytes form an incomplete sequence at
            // the end of the buffer; leave invalid interior bytes to lossy decoding.
            let len = bytes.len();
            let check_start = len.saturating_sub(3);
            for idx in (check_start..len).rev() {
                let b = bytes[idx];
                if (b & 0b1100_0000) != 0b1000_0000 {
                    let expected = if b < 0x80 {
                        1
                    } else if (b & 0b1110_0000) == 0b1100_0000 {
                        2
                    } else if (b & 0b1111_0000) == 0b1110_0000 {
                        3
                    } else if (b & 0b1111_1000) == 0b1111_0000 {
                        4
                    } else {
                        return len;
                    };
                    if idx + expected > len {
                        return idx;
                    }
                    break;
                }
            }
            let _ = err;
            len
        }
    }
}

/// Parses raw terminal log text into display lines, safely stripping all
/// non-SGR escape sequences (OSC, DCS, APC, CSI cursor/query commands) so log
/// files can never execute terminal side effects. When `render_ansi` is true,
/// standard SGR color and emphasis attributes are preserved on each span.
pub fn parse_terminal_log_lines(raw: &str, render_ansi: bool) -> Vec<StyledLogLine> {
    let mut lines: Vec<StyledLogLine> = Vec::new();
    let mut current_spans: Vec<StyledLogSpan> = Vec::new();
    let mut current_text = String::new();
    let mut style = LogSpanStyle::default();

    let flush_span = |spans: &mut Vec<StyledLogSpan>, text: &mut String, style: LogSpanStyle| {
        if !text.is_empty() {
            if let Some(last) = spans.last_mut()
                && last.style == style
            {
                last.text.push_str(text);
                text.clear();
            } else {
                spans.push(StyledLogSpan {
                    text: std::mem::take(text),
                    style,
                });
            }
        }
    };

    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\x1b' => {
                flush_span(&mut current_spans, &mut current_text, style);
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                match bytes[i] {
                    b'[' => {
                        // CSI sequence: ESC [ <params 0x30..=0x3F>* <interm 0x20..=0x2F>* <final 0x40..=0x7E>
                        i += 1;
                        let params_start = i;
                        while i < bytes.len() && (0x30..=0x3F).contains(&bytes[i]) {
                            i += 1;
                        }
                        let params_end = i;
                        while i < bytes.len() && (0x20..=0x2F).contains(&bytes[i]) {
                            i += 1;
                        }
                        if i < bytes.len() && (0x40..=0x7E).contains(&bytes[i]) {
                            let final_byte = bytes[i];
                            i += 1;
                            if final_byte == b'm' && render_ansi {
                                apply_sgr(&mut style, &raw[params_start..params_end]);
                            }
                        }
                    }
                    b']' | b'P' | b'X' | b'^' | b'_' => {
                        // OSC / DCS / SOS / PM / APC: consume until BEL (0x07) or ST (ESC \)
                        i += 1;
                        while i < bytes.len() {
                            if bytes[i] == 0x07 {
                                i += 1;
                                break;
                            }
                            if bytes[i] == b'\x1b' && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                                i += 2;
                                break;
                            }
                            i += 1;
                        }
                    }
                    b'(' | b')' | b'*' | b'+' => {
                        // Charset designation (e.g. ESC ( B)
                        i = (i + 2).min(bytes.len());
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    flush_span(&mut current_spans, &mut current_text, style);
                    lines.push(StyledLogLine {
                        spans: std::mem::take(&mut current_spans),
                    });
                    i += 2;
                } else {
                    // Bare carriage return overwrites the current line (progress bars).
                    current_text.clear();
                    current_spans.clear();
                    i += 1;
                }
            }
            b'\n' => {
                flush_span(&mut current_spans, &mut current_text, style);
                lines.push(StyledLogLine {
                    spans: std::mem::take(&mut current_spans),
                });
                i += 1;
            }
            b'\t' => {
                current_text.push_str("    ");
                i += 1;
            }
            0x08 => {
                // Backspace: erase the preceding character on the current line.
                if current_text.pop().is_none()
                    && let Some(last) = current_spans.last_mut()
                {
                    last.text.pop();
                    if last.text.is_empty() {
                        current_spans.pop();
                    }
                }
                i += 1;
            }
            0x00..=0x1F | 0x7F => {
                // Strip other control bytes cleanly.
                i += 1;
            }
            _ => {
                let ch = raw[i..].chars().next().unwrap_or('\u{FFFD}');
                current_text.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    flush_span(&mut current_spans, &mut current_text, style);
    if !current_spans.is_empty() || lines.is_empty() {
        lines.push(StyledLogLine {
            spans: current_spans,
        });
    }
    lines
}

/// Joins parsed lines back into clean plain text suitable for clipboard copy.
pub fn plain_text_from_lines(lines: &[StyledLogLine]) -> String {
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        for span in &line.spans {
            out.push_str(&span.text);
        }
    }
    out
}

fn apply_sgr(style: &mut LogSpanStyle, params: &str) {
    if params.is_empty() {
        *style = LogSpanStyle::default();
        return;
    }
    let codes: Vec<u16> = params
        .split([';', ':'])
        .map(|part| {
            if part.is_empty() {
                0
            } else {
                part.parse::<u16>().unwrap_or(0)
            }
        })
        .collect();
    let mut idx = 0usize;
    while idx < codes.len() {
        match codes[idx] {
            0 => *style = LogSpanStyle::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            30..=37 => style.fg = Some(LogAnsiColor::Indexed((codes[idx] - 30) as u8)),
            39 => style.fg = None,
            40..=47 => style.bg = Some(LogAnsiColor::Indexed((codes[idx] - 40) as u8)),
            49 => style.bg = None,
            90..=97 => style.fg = Some(LogAnsiColor::Indexed((codes[idx] - 90 + 8) as u8)),
            100..=107 => style.bg = Some(LogAnsiColor::Indexed((codes[idx] - 100 + 8) as u8)),
            38 | 48 => {
                let is_fg = codes[idx] == 38;
                if idx + 2 < codes.len() && codes[idx + 1] == 5 {
                    let color = LogAnsiColor::Indexed(codes[idx + 2].min(255) as u8);
                    if is_fg {
                        style.fg = Some(color);
                    } else {
                        style.bg = Some(color);
                    }
                    idx += 2;
                } else if idx + 4 < codes.len() && codes[idx + 1] == 2 {
                    let color = LogAnsiColor::Rgb(
                        codes[idx + 2].min(255) as u8,
                        codes[idx + 3].min(255) as u8,
                        codes[idx + 4].min(255) as u8,
                    );
                    if is_fg {
                        style.fg = Some(color);
                    } else {
                        style.bg = Some(color);
                    }
                    idx += 4;
                }
            }
            _ => {}
        }
        idx += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn lists_nested_logs_sorted_newest_first_and_rejects_symlinks_and_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("secret.log");
        fs::write(&outside_file, "secret").unwrap();

        let older = dir.path().join("older.log");
        let nested_dir = dir.path().join("2026-12-26").join("prod");
        fs::create_dir_all(&nested_dir).unwrap();
        let newer = nested_dir.join("session.log");

        fs::write(&older, "first").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&newer, "second").unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_file, dir.path().join("escape.log")).unwrap();
            std::os::unix::fs::symlink(outside.path(), dir.path().join("escape-dir")).unwrap();
        }

        let listed = list_session_logs(dir.path()).unwrap();
        let paths: Vec<&str> = listed.iter().map(|e| e.relative_path.as_str()).collect();
        assert_eq!(paths, vec!["2026-12-26/prod/session.log", "older.log"]);

        assert!(resolve_session_log_path(dir.path(), "../secret.log").is_err());
        assert!(resolve_session_log_path(dir.path(), "/etc/passwd").is_err());
        #[cfg(unix)]
        {
            assert!(resolve_session_log_path(dir.path(), "escape.log").is_err());
            assert!(resolve_session_log_path(dir.path(), "escape-dir/secret.log").is_err());
        }
    }

    #[test]
    fn reads_chunks_across_multibyte_utf8_boundaries_without_corruption() {
        let dir = tempfile::tempdir().unwrap();
        // Repeat a 3-byte CJK character so a 1024-byte chunk boundary lands mid-character.
        let unit = "日志行\n";
        let payload = unit.repeat(260);
        fs::write(dir.path().join("utf8.log"), &payload).unwrap();

        let first = read_session_log_chunk(dir.path(), "utf8.log", 0, 1024).unwrap();
        assert!(!first.has_prev);
        assert!(first.has_next);
        assert!(!first.content.contains('\u{FFFD}'));

        let second =
            read_session_log_chunk(dir.path(), "utf8.log", first.next_offset, 1024).unwrap();
        assert!(second.has_prev);
        assert!(!second.content.contains('\u{FFFD}'));

        let mut combined = first.content;
        let mut next = first.next_offset;
        while next < first.total_bytes {
            let chunk = read_session_log_chunk(dir.path(), "utf8.log", next, 1024).unwrap();
            combined.push_str(&chunk.content);
            next = chunk.next_offset;
        }
        assert_eq!(combined, payload);
    }

    #[test]
    fn parses_sgr_colors_and_strips_osc_side_effect_sequences() {
        let raw = "\x1b]0;Window Title\x07\x1b]52;c;c2VjcmV0\x1b\\\x1b[1;32mOK\x1b[0m \x1b[38;2;255;128;0mwarn\x1b[0m\r\nloading...\rready\n";
        let styled = parse_terminal_log_lines(raw, true);
        assert_eq!(plain_text_from_lines(&styled), "OK warn\nready");
        assert_eq!(styled[0].spans[0].text, "OK");
        assert!(styled[0].spans[0].style.bold);
        assert_eq!(styled[0].spans[0].style.fg, Some(LogAnsiColor::Indexed(2)));
        assert_eq!(styled[0].spans[2].text, "warn");
        assert_eq!(
            styled[0].spans[2].style.fg,
            Some(LogAnsiColor::Rgb(255, 128, 0))
        );

        let plain = parse_terminal_log_lines(raw, false);
        assert_eq!(plain_text_from_lines(&plain), "OK warn\nready");
        assert_eq!(plain[0].spans.len(), 1);
        assert_eq!(plain[0].spans[0].style, LogSpanStyle::default());
    }
}
