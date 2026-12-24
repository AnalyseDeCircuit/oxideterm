use std::ops::Range;
#[cfg(not(target_family = "wasm"))]
use std::{
    env,
    path::{Path, PathBuf},
};

use gpui::SharedString;
use oxideterm_terminal_emulator::{HttpProbe, TerminalCell, TerminalSnapshot};
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
struct LinkCharCell {
    row: usize,
    start_col: usize,
    end_col: usize,
}

struct LinkText {
    // URL and path scans share one character buffer; terminal contents stay local to this scan.
    text: Zeroizing<Vec<char>>,
    // `Some` for characters on requested visible rows; `None` for off-screen wrapped context
    // or neighboring rows outside the caller's requested range.
    cells: Vec<Option<LinkCharCell>>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TerminalLinkRange {
    pub row: usize,
    pub start_col: usize,
    pub end_col: usize,
    // Cached visible link ranges are rebuilt every frame, so targets must remain cheap to clone.
    pub target: SharedString,
    pub kind: TerminalLinkKind,
    // A path hit may outlive the snapshot that the pointer was over.
    pub detected_path_row_signature: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TerminalLinkKind {
    Url,
    Path,
    Trigger,
}

pub fn link_should_be_styled(
    ranges: &[TerminalLinkRange],
    hovered: Option<&TerminalLinkRange>,
    row: usize,
    col: usize,
) -> bool {
    if hovered.is_some_and(|link| {
        link.kind == TerminalLinkKind::Trigger
            && link.row == row
            && (link.start_col..link.end_col).contains(&col)
    }) {
        return true;
    }
    ranges
        .iter()
        .find(|range| range.row == row && col >= range.start_col && col < range.end_col)
        .is_some_and(|range| range.kind == TerminalLinkKind::Url || hovered == Some(range))
}

pub fn is_link_stylable_cell(cell: &TerminalCell) -> bool {
    // Auto-detected links must not replace colors chosen by the terminal application.
    is_link_interactive_cell(cell) && !cell.style_origin.foreground_explicit()
}

pub fn is_link_interactive_cell(cell: &TerminalCell) -> bool {
    // Application-painted backgrounds usually mark UI chrome rather than plain output.
    !cell.style_origin.background_explicit()
}

/// `Some` enables path detection; the host classifies archive names without a directory prefix.
pub fn display_link_ranges_for_rows(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
    archive_path: Option<fn(&str) -> bool>,
) -> Vec<TerminalLinkRange> {
    filter_display_link_ranges(
        snapshot,
        detect_link_ranges_for_rows(snapshot, rows, archive_path),
    )
}

pub fn persistent_link_ranges_for_rows(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
) -> Vec<TerminalLinkRange> {
    display_link_ranges_for_rows(snapshot, rows, None)
}

fn filter_display_link_ranges(
    snapshot: &TerminalSnapshot,
    mut links: Vec<TerminalLinkRange>,
) -> Vec<TerminalLinkRange> {
    links.retain(|link| should_display_link(snapshot, link));
    links
}

fn should_display_link(snapshot: &TerminalSnapshot, link: &TerminalLinkRange) -> bool {
    link.kind != TerminalLinkKind::Path
        || !(snapshot
            .lines
            .get(link.row)
            .is_some_and(|row| row.active_input)
            || snapshot
                .logical_context_for_row(link.row)
                .is_some_and(|context| context.active_input))
}

pub fn detect_link_ranges_for_rows(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
    archive_path: Option<fn(&str) -> bool>,
) -> Vec<TerminalLinkRange> {
    let mut links = Vec::new();
    let start = rows.start.min(snapshot.lines.len());
    let end = rows.end.min(snapshot.lines.len());
    let requested_rows = start..end;
    let mut row_index = start;

    while row_index < end {
        let Some(line_range) = logical_line_range(snapshot, row_index) else {
            row_index += 1;
            continue;
        };
        let line_links_start = links.len();
        let mut osc8_ranges = Vec::new();
        let context = snapshot.logical_context_for_row(line_range.start);
        let mut probe = HttpProbe::default();
        for r in line_range.clone() {
            if let Some(row) = snapshot.lines.get(r) {
                collect_explicit_links(
                    r,
                    row,
                    snapshot.cols,
                    &mut osc8_ranges,
                    (context.is_none() && archive_path.is_none()).then_some(&mut probe),
                );
            }
        }
        for link in &osc8_ranges {
            if requested_rows.contains(&link.row) {
                links.push(link.clone());
            }
        }

        // File-path hover must still run without a scheme. OSC 8 does not
        // require URL-shaped labels and has already been handled above.
        if archive_path.is_none() && !context.map_or(probe.found(), |c| c.text.may_have_url()) {
            row_index = line_range.end.max(row_index + 1);
            continue;
        }
        let link_text = link_text_for_logical_line(snapshot, line_range.clone(), &requested_rows);
        let url_ranges = detect_url_ranges(&link_text, &osc8_ranges);
        links.extend(url_ranges);
        if let Some(is_archive_path) = archive_path {
            let path_ranges = detect_path_ranges(
                snapshot,
                &link_text,
                &osc8_ranges,
                &links[line_links_start..],
                is_archive_path,
            );
            links.extend(path_ranges);
        }

        if line_range.len() > 1 && links.len() > line_links_start + 1 {
            // Keep physical rows ordered for `partition_point` callers while preserving
            // explicit-link priority within each row.
            links[line_links_start..].sort_by_key(|link| link.row);
        }
        row_index = line_range.end.max(row_index + 1);
    }
    links
}

fn logical_line_range(snapshot: &TerminalSnapshot, row: usize) -> Option<Range<usize>> {
    if row >= snapshot.lines.len() {
        return None;
    }
    let mut start = row;
    while start > 0
        && !snapshot.lines[start].cells.is_empty()
        && snapshot
            .lines
            .get(start - 1)
            .is_some_and(|line| line.wrapped)
    {
        start -= 1;
    }
    let mut end = row + 1;
    while end < snapshot.lines.len()
        && !snapshot.lines[end].cells.is_empty()
        && snapshot.lines.get(end - 1).is_some_and(|line| line.wrapped)
    {
        end += 1;
    }
    Some(start..end)
}

fn link_text_for_logical_line(
    snapshot: &TerminalSnapshot,
    line_range: Range<usize>,
    requested_rows: &Range<usize>,
) -> LinkText {
    if let Some(context) = snapshot.logical_context_for_row(line_range.start) {
        return link_text_from_logical_context(snapshot, context, line_range, requested_rows);
    }

    let capacity: usize = line_range
        .clone()
        .filter_map(|row_index| snapshot.lines.get(row_index))
        .map(|row| row.cells.len())
        .sum();
    let mut text = Zeroizing::new(Vec::with_capacity(capacity));
    let mut cells = Vec::with_capacity(capacity);

    for row_index in line_range {
        let Some(row) = snapshot.lines.get(row_index) else {
            continue;
        };
        let in_requested = requested_rows.contains(&row_index);
        let mut skip_wide_spacer = false;

        for (col, cell) in row.cells.iter().take(snapshot.cols).enumerate() {
            if skip_wide_spacer {
                skip_wide_spacer = false;
                continue;
            }
            if cell.style_origin.leading_wide_spacer() {
                continue;
            }

            let location = in_requested.then_some(LinkCharCell {
                row: row_index,
                start_col: col,
                end_col: col + if cell.wide { 2 } else { 1 },
            });
            text.push(cell.ch);
            cells.push(location);

            for ch in cell.zerowidth().chars() {
                text.push(ch);
                cells.push(location);
            }

            skip_wide_spacer = cell.wide;
        }
    }

    LinkText { text, cells }
}

fn link_text_from_logical_context(
    snapshot: &TerminalSnapshot,
    context: &oxideterm_terminal_emulator::TerminalLogicalContext,
    line_range: Range<usize>,
    requested_rows: &Range<usize>,
) -> LinkText {
    let mut mapped_rows: Vec<(usize, &[(usize, usize)])> = Vec::new();
    for row_index in line_range {
        if !requested_rows.contains(&row_index) {
            continue;
        }
        let Some(row) = snapshot.lines.get(row_index) else {
            continue;
        };
        if let Some(mapped) = context
            .rows
            .iter()
            .find(|mapped| mapped.source_id == row.source_id)
        {
            mapped_rows.push((row_index, mapped.columns.as_slice()));
        }
    }
    mapped_rows.sort_by_key(|(_, columns)| columns.first().map_or(usize::MAX, |&(byte, _)| byte));

    let char_count = context.text.chars().count();
    let mut text = Zeroizing::new(Vec::with_capacity(char_count));
    let mut cells = Vec::with_capacity(char_count);
    let mut row_cursor = 0usize;
    let mut col_cursor = 0usize;

    for (byte_offset, ch) in context.text.char_indices() {
        text.push(ch);
        while row_cursor < mapped_rows.len() {
            let columns = mapped_rows[row_cursor].1;
            while col_cursor < columns.len() && columns[col_cursor].0 < byte_offset {
                col_cursor += 1;
            }
            if col_cursor < columns.len() {
                break;
            }
            row_cursor += 1;
            col_cursor = 0;
        }

        let location = mapped_rows
            .get(row_cursor)
            .and_then(|&(row_index, columns)| {
                let &(col_byte, col) = columns.get(col_cursor)?;
                (col_byte == byte_offset).then(|| {
                    let wide = snapshot
                        .lines
                        .get(row_index)
                        .and_then(|row| row.cells.get(col))
                        .is_some_and(|cell| cell.wide);
                    LinkCharCell {
                        row: row_index,
                        start_col: col,
                        end_col: col + if wide { 2 } else { 1 },
                    }
                })
            });
        cells.push(location);
    }

    LinkText { text, cells }
}

fn char_range_to_row_segments(
    link_text: &LinkText,
    start: usize,
    end: usize,
) -> Vec<(usize, usize, usize)> {
    let mut segments: Vec<(usize, usize, usize)> = Vec::new();
    let Some(slice) = link_text.cells.get(start..end) else {
        return segments;
    };
    for cell in slice.iter().flatten() {
        if let Some(last) = segments.last_mut().filter(|last| last.0 == cell.row) {
            last.1 = last.1.min(cell.start_col);
            last.2 = last.2.max(cell.end_col);
        } else {
            segments.push((cell.row, cell.start_col, cell.end_col));
        }
    }
    segments.retain(|(_, start_col, end_col)| end_col > start_col);
    segments
}

pub fn detect_osc8_ranges(
    row: usize,
    terminal_row: &oxideterm_terminal_emulator::TerminalRow,
) -> Vec<TerminalLinkRange> {
    let mut ranges = Vec::new();
    collect_explicit_links(
        row,
        terminal_row,
        terminal_row.cells.len(),
        &mut ranges,
        None,
    );
    ranges
}

fn collect_explicit_links(
    row: usize,
    terminal_row: &oxideterm_terminal_emulator::TerminalRow,
    cols: usize,
    ranges: &mut Vec<TerminalLinkRange>,
    mut probe: Option<&mut HttpProbe>,
) {
    let mut skip_wide_spacer = false;
    let mut observe = |col: usize| {
        let cell = &terminal_row.cells[col];
        if let Some(probe) = probe.as_deref_mut()
            && col < cols
            && !probe.found()
            && !std::mem::take(&mut skip_wide_spacer)
            && !cell.style_origin.leading_wide_spacer()
        {
            probe.push(cell.ch);
            for ch in cell.zerowidth().chars() {
                probe.push(ch);
            }
            skip_wide_spacer = cell.wide;
        }
    };
    let mut col = 0;
    while col < terminal_row.cells.len() {
        let cell = &terminal_row.cells[col];
        observe(col);
        let Some(uri) = cell.hyperlink() else {
            col += 1;
            continue;
        };

        let start_col = col;
        col += 1;
        while col < terminal_row.cells.len() && terminal_row.cells[col].hyperlink() == Some(uri) {
            observe(col);
            col += 1;
        }

        ranges.push(TerminalLinkRange {
            row,
            start_col,
            end_col: col,
            target: uri.into(),
            kind: terminal_link_kind_for_target(uri),
            detected_path_row_signature: None,
        });
    }
}

pub fn terminal_link_kind_for_target(target: &str) -> TerminalLinkKind {
    if target.contains("://") || target.starts_with("mailto:") {
        TerminalLinkKind::Url
    } else {
        TerminalLinkKind::Path
    }
}

fn segments_overlap_existing(
    segments: &[(usize, usize, usize)],
    existing_links: &[TerminalLinkRange],
) -> bool {
    segments.iter().any(|&(row, start_col, end_col)| {
        existing_links.iter().any(|link| {
            link.row == row && ranges_overlap(start_col, end_col, link.start_col, link.end_col)
        })
    })
}

fn detect_url_ranges(
    link_text: &LinkText,
    existing_links: &[TerminalLinkRange],
) -> Vec<TerminalLinkRange> {
    const HTTPS_PREFIX: [char; 8] = ['h', 't', 't', 'p', 's', ':', '/', '/'];
    const HTTP_PREFIX: [char; 7] = ['h', 't', 't', 'p', ':', '/', '/'];

    let chars = link_text.text.as_slice();
    let mut ranges = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        // Match directly on the character slice so a non-link prefix never allocates or copies
        // the remainder of a long terminal row.
        let prefix_len = if chars[index..].starts_with(&HTTPS_PREFIX) {
            HTTPS_PREFIX.len()
        } else if chars[index..].starts_with(&HTTP_PREFIX) {
            HTTP_PREFIX.len()
        } else {
            index += 1;
            continue;
        };

        let start = index;
        index += prefix_len;
        while index < chars.len() && !is_link_terminator(chars[index]) {
            index += 1;
        }
        let end = trim_link_end(chars, start, index);
        if end > start + prefix_len {
            let segments = char_range_to_row_segments(link_text, start, end);
            if segments.is_empty() || segments_overlap_existing(&segments, existing_links) {
                continue;
            }
            let target: SharedString = chars[start..end].iter().collect::<String>().into();
            for (row, start_col, end_col) in segments {
                ranges.push(TerminalLinkRange {
                    row,
                    start_col,
                    end_col,
                    target: target.clone(),
                    kind: TerminalLinkKind::Url,
                    detected_path_row_signature: None,
                });
            }
        }
    }
    ranges
}

fn detect_path_ranges(
    snapshot: &TerminalSnapshot,
    link_text: &LinkText,
    osc8_links: &[TerminalLinkRange],
    existing_links: &[TerminalLinkRange],
    is_archive_path: fn(&str) -> bool,
) -> Vec<TerminalLinkRange> {
    let chars = link_text.text.as_slice();
    let mut ranges = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        let start = index;
        let quoted_archive_end = chars
            .get(start)
            .filter(|ch| matches!(ch, '\'' | '"'))
            .and_then(|quote| {
                let end = (start + 1..chars.len()).find(|&i| chars[i] == *quote)?;
                let path: String = chars[start + 1..end].iter().collect();
                is_archive_path(&path).then_some(end + 1)
            });
        if let Some(end) = quoted_archive_end {
            index = end;
        } else {
            while index < chars.len() && !chars[index].is_whitespace() {
                index += 1;
            }
        }
        let end = trim_link_end(chars, start, index);
        if end <= start {
            continue;
        }
        let segments = char_range_to_row_segments(link_text, start, end);
        if segments.is_empty()
            || segments_overlap_existing(&segments, osc8_links)
            || segments_overlap_existing(&segments, existing_links)
        {
            continue;
        }
        let token: String = chars[start..end].iter().collect();
        if is_path_like(&token, is_archive_path) {
            let target: SharedString = token.into();
            for (row, start_col, end_col) in segments {
                ranges.push(TerminalLinkRange {
                    row,
                    start_col,
                    end_col,
                    target: target.clone(),
                    kind: TerminalLinkKind::Path,
                    detected_path_row_signature: snapshot.lines.get(row).map(|r| r.signature),
                });
            }
        }
    }
    ranges
}

pub fn ranges_overlap(a_start: usize, a_end: usize, b_start: usize, b_end: usize) -> bool {
    a_start < b_end && b_start < a_end
}

pub fn is_path_like(token: &str, is_archive_path: fn(&str) -> bool) -> bool {
    let token = token.trim_matches(|ch: char| matches!(ch, '"' | '\'' | '`'));
    token.starts_with('/')
        || token.starts_with("./")
        || token.starts_with("../")
        || token.starts_with("~/")
        || (token.contains('/') && token.contains('.'))
        || is_archive_path(token)
}

#[cfg(not(target_family = "wasm"))]
pub fn path_link_to_file_url(target: &str, base_dir: &Path) -> Option<String> {
    let target = target.trim_matches(|ch: char| matches!(ch, '"' | '\'' | '`'));
    let path = if let Some(rest) = target.strip_prefix("~/") {
        home_dir()?.join(rest)
    } else {
        let path = PathBuf::from(target);
        if path.is_absolute() {
            path
        } else {
            base_dir.join(path)
        }
    };

    // File URLs require platform-aware handling of drive letters and UNC roots.
    url::Url::from_file_path(path).ok().map(String::from)
}

#[cfg(not(target_family = "wasm"))]
pub fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

pub fn is_link_terminator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | '<' | '>' | '[' | ']' | '{' | '}')
}

pub fn trim_link_end(chars: &[char], start: usize, mut end: usize) -> usize {
    while end > start
        && matches!(
            chars[end - 1],
            '.' | ',' | ':' | ';' | '!' | '?' | ')' | ']'
        )
    {
        end -= 1;
    }
    end
}
