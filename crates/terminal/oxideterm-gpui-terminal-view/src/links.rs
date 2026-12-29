use std::ops::Range;
#[cfg(not(target_family = "wasm"))]
use std::{
    env,
    path::{Path, PathBuf},
};

use gpui::SharedString;
use oxideterm_terminal_emulator::{HttpProbe, TerminalCell, TerminalSnapshot};
use zeroize::Zeroizing;

// Context text is already shared by the emulator. For synthetic rows we
// build only the local UTF-8 string and its physical column offsets.
struct LinkText<'a> {
    snapshot: &'a TerminalSnapshot,
    mapped: Option<crate::highlight::WrappedColumns<'a>>,
    context: Option<&'a oxideterm_terminal_emulator::TerminalLogicalContext>,
    local: Zeroizing<String>,
    columns: Vec<(usize, Vec<(usize, usize)>)>,
}

impl<'a> LinkText<'a> {
    fn new(
        snapshot: &'a TerminalSnapshot,
        rows: Range<usize>,
        context: Option<&'a oxideterm_terminal_emulator::TerminalLogicalContext>,
    ) -> Self {
        let mut local = Zeroizing::new(String::new());
        let mut columns = Vec::new();
        if context.is_none() {
            for index in rows.clone() {
                let mut mapped = Vec::new();
                for (col, cell) in snapshot.lines[index]
                    .text_cells()
                    .take_while(|(col, _)| *col < snapshot.cols)
                {
                    mapped.push((local.len(), col));
                    local.push(cell.ch);
                    for ch in cell.zerowidth().chars() {
                        mapped.push((local.len(), col));
                        local.push(ch);
                    }
                }
                if !mapped.is_empty() {
                    columns.push((index, mapped));
                }
            }
        }
        Self {
            snapshot,
            mapped: context
                .map(|ctx| crate::highlight::WrappedColumns::new(snapshot, rows.clone(), ctx)),
            context,
            local,
            columns,
        }
    }

    fn text(&self) -> &str {
        self.context
            .map_or(self.local.as_str(), |ctx| ctx.text.as_str())
    }

    // Segments are emitted in physical order. An explicit link on any row
    // invalidates the entire inferred target, including already emitted rows.
    fn append_target(
        &self,
        output: &mut Vec<TerminalLinkRange>,
        (existing, origin): (&[TerminalLinkRange], usize),
        start: usize,
        text: &str,
        kind: TerminalLinkKind,
    ) {
        let checkpoint = output.len();
        let bytes = start..start + text.len();
        let mut target = None;
        let mut append = |row: usize, columns: &[(usize, usize)]| {
            let (Some(&(_, start_col)), Some(&(_, last))) = (columns.first(), columns.last())
            else {
                return true;
            };
            let end_col = (last
                + self.snapshot.lines[row]
                    .cells
                    .get(last)
                    .map_or(1, |c| c.span()))
            .min(self.snapshot.cols);
            // Persistent ranges are sorted, disjoint, and may be relative to
            // a cached logical line rather than the current viewport.
            let pos = existing.partition_point(|l| (origin + l.row, l.end_col) <= (row, start_col));
            if existing
                .get(pos)
                .is_some_and(|l| origin + l.row == row && l.start_col < end_col)
            {
                output.truncate(checkpoint);
                return false;
            }
            output.push(TerminalLinkRange {
                row,
                start_col,
                end_col,
                target: target
                    .get_or_insert_with(|| SharedString::from(text.to_owned()))
                    .clone(),
                kind,
                explicit: false,
                detected_path_row_signature: (kind == TerminalLinkKind::Path)
                    .then(|| self.snapshot.lines[row].signature),
            });
            true
        };
        if let Some(mapped) = &self.mapped {
            for (row, columns) in mapped.matching(bytes) {
                if !append(row, columns) {
                    break;
                }
            }
        } else {
            let first = self
                .columns
                .partition_point(|(_, cols)| cols[cols.len() - 1].0 < bytes.start);
            for (row, columns) in &self.columns[first..] {
                if columns[0].0 >= bytes.end {
                    break;
                }
                let from = columns.partition_point(|&(byte, _)| byte < bytes.start);
                let end = columns.partition_point(|&(byte, _)| byte < bytes.end);
                if !append(*row, &columns[from..end]) {
                    break;
                }
            }
        }
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
pub struct TerminalLinkRange {
    pub row: usize,
    pub start_col: usize,
    pub end_col: usize,
    // Cached visible link ranges are rebuilt every frame, so targets must remain cheap to clone.
    pub target: SharedString,
    pub kind: TerminalLinkKind,
    /// True when produced by an explicit OSC 8 hyperlink sequence rather than text detection.
    pub explicit: bool,
    // A path hit may outlive the snapshot that the pointer was over.
    pub detected_path_row_signature: Option<u64>,
}

impl std::fmt::Debug for TerminalLinkRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalLinkRange")
            .field("row", &self.row)
            .field("columns", &(self.start_col..self.end_col))
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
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

pub(crate) fn should_display_link(snapshot: &TerminalSnapshot, link: &TerminalLinkRange) -> bool {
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
    let mut result = Vec::new();
    let mut row = rows.start;
    while row < rows.end {
        let Some(range) = crate::highlight::logical_line_range(snapshot, row) else {
            break;
        };
        row = range.end;
        let context = snapshot.logical_context_for_row(range.start);
        let mut links = links_for_line(snapshot, range.clone(), context);
        if let Some(archive) = archive_path {
            let paths = paths_for_line(snapshot, range.clone(), context, (&links, 0), archive);
            links.extend(paths);
            links.sort_by_key(|link| link.row);
        }
        result.extend(links.into_iter().filter(|link| rows.contains(&link.row)));
    }
    result
}

pub(crate) fn links_for_line(
    snapshot: &TerminalSnapshot,
    range: Range<usize>,
    context: Option<&oxideterm_terminal_emulator::TerminalLogicalContext>,
) -> Vec<TerminalLinkRange> {
    let mut links = Vec::new();
    let mut probe = HttpProbe::default();
    // A URL can cross any soft wrap, so test the entire logical range.
    // Offscreen prefixes and suffixes are covered by the context's probe.
    let rows = &snapshot.lines[range.clone()];
    let probe_url = context.is_none()
        && rows.iter().any(|r| r.hints.may_have_colon())
        && rows.iter().any(|r| r.hints.may_start_http());
    for row in range.clone() {
        if !snapshot.lines[row].hints.may_have_links() && (!probe_url || probe.found()) {
            continue;
        }
        collect_explicit_links(
            row,
            &snapshot.lines[row],
            snapshot.cols,
            &mut links,
            probe_url.then_some(&mut probe),
        );
    }
    if context.map_or(probe.found(), |ctx| ctx.text.may_have_url()) {
        let text = LinkText::new(snapshot, range, context);
        let urls = detect_url_ranges(&text, &links);
        links.extend(urls);
        links.sort_by_key(|link| (link.row, link.start_col));
    }
    links
}

pub(crate) fn paths_for_line(
    snapshot: &TerminalSnapshot,
    range: Range<usize>,
    context: Option<&oxideterm_terminal_emulator::TerminalLogicalContext>,
    persistent: (&[TerminalLinkRange], usize),
    archive: fn(&str) -> bool,
) -> Vec<TerminalLinkRange> {
    let text = LinkText::new(snapshot, range, context);
    detect_path_ranges(&text, persistent, archive)
}

pub fn detect_osc8_ranges(
    row: usize,
    terminal_row: &oxideterm_terminal_emulator::TerminalRow,
) -> Vec<TerminalLinkRange> {
    if !terminal_row.hints.may_have_links() {
        return Vec::new();
    }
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
            && !cell.is_padding()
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
        while col < terminal_row.cells.len()
            && terminal_row.cells[col].hyperlink() == Some(uri)
            && terminal_row.cells[col].hyperlink_id() == cell.hyperlink_id()
        {
            observe(col);
            col += 1;
        }

        ranges.push(TerminalLinkRange {
            row,
            start_col,
            end_col: col,
            target: uri.into(),
            kind: terminal_link_kind_for_target(uri),
            explicit: true,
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

pub(crate) fn trim_target(text: &str) -> &str {
    text.trim_end_matches(['.', ',', ':', ';', '!', '?', ')', ']'])
}

pub(crate) fn trim_url_end(text: &str) -> &str {
    let text = text.trim_end_matches(['.', ',', ':', ';', '!', '?']);
    if !text.ends_with([')', ']']) {
        return text;
    }

    // Count only delimiters inside the URL, not surrounding prose or Markdown.
    let mut parens = 0;
    let mut brackets = 0;
    let mut end = 0;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b'(' => parens += 1,
            b'[' => brackets += 1,
            b')' if parens > 0 => parens -= 1,
            b']' if brackets > 0 => brackets -= 1,
            b'.' | b',' | b':' | b';' | b'!' | b'?' | b')' | b']' => continue,
            _ => {}
        }
        end = index + 1;
    }
    &text[..end]
}

fn detect_url_ranges(
    line: &LinkText<'_>,
    existing: &[TerminalLinkRange],
) -> Vec<TerminalLinkRange> {
    let text = line.text();
    let mut ranges = Vec::new();
    for range in http_url_ranges(text) {
        line.append_target(
            &mut ranges,
            (existing, 0),
            range.start,
            &text[range],
            TerminalLinkKind::Url,
        );
    }
    ranges
}

pub(crate) fn http_url_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut index = 0;
    std::iter::from_fn(move || {
        while let Some(offset) = text[index..].find("http") {
            let start = index + offset;
            let rest = &text[start..];
            let len = if rest.starts_with("https://") {
                8
            } else if rest.starts_with("http://") {
                7
            } else {
                index = start + 4;
                continue;
            };
            let mut tail = &rest[len..];
            // Only a valid IPv6 host may bypass the usual square-bracket boundary.
            if let Some(host) = tail.strip_prefix('[')
                && let Some(end) = host.find(is_link_terminator)
                && host[end..].starts_with(']')
                && host[..end].parse::<std::net::Ipv6Addr>().is_ok()
            {
                tail = &host[end + 1..];
            }
            index = tail
                .find(is_link_terminator)
                .map_or(text.len(), |n| text.len() - tail.len() + n);
            let url = trim_url_end(&text[start..index]);
            if url.len() <= len {
                continue;
            }
            // A remote port must be a nonzero decimal u16. Parsing alone also accepts '+'.
            if rest[len..].starts_with('[') {
                let suffix = &url[rest.len() - tail.len()..];
                let authority = suffix.split(['/', '?', '#']).next().unwrap_or_default();
                if !authority.is_empty()
                    && !authority.strip_prefix(':').is_some_and(|port| {
                        port.bytes().all(|b| b.is_ascii_digit())
                            && port.parse::<std::num::NonZeroU16>().is_ok()
                    })
                {
                    continue;
                }
            }
            return Some(start..start + url.len());
        }
        None
    })
}

fn detect_path_ranges(
    line: &LinkText<'_>,
    existing: (&[TerminalLinkRange], usize),
    is_archive_path: fn(&str) -> bool,
) -> Vec<TerminalLinkRange> {
    let text = line.text();
    let mut ranges = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            break;
        };
        let start = text.len() - rest.len();
        let quoted_end = matches!(first, '\'' | '"')
            .then(|| {
                let body = &rest[1..];
                let end = body.find(first)?;
                is_archive_path(&body[..end]).then_some(end + 2)
            })
            .flatten();
        let len =
            quoted_end.unwrap_or_else(|| rest.find(char::is_whitespace).unwrap_or(rest.len()));
        let token = trim_target(&rest[..len]);
        rest = &rest[len..];
        if token.is_empty() || (quoted_end.is_none() && !is_path_like(token, is_archive_path)) {
            continue;
        }
        line.append_target(&mut ranges, existing, start, token, TerminalLinkKind::Path);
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
