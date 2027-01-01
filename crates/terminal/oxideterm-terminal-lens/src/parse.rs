use crate::{
    ColumnAlign, KeyValueEntry, KeyValueSection, LensCell, LensColumn, LensNode, LensTable,
    LensTone, MAX_LENS_ROWS, PathTarget, SummaryBadge,
};

/// Column starts are character offsets. Only whitespace boundaries are used
/// to slice a row: a wide glyph or an overflowing field cannot split a token.
#[derive(Debug)]
pub struct HeaderTable {
    headers: Vec<String>,
    starts: Vec<usize>,
    tabular: bool,
}

impl HeaderTable {
    pub fn parse(line: &str) -> Option<Self> {
        let mut headers = Vec::new();
        let mut starts = Vec::new();
        let tabular = line.contains('\t');
        let mut rest = line;
        let mut offset = 0;
        while !rest.is_empty() {
            let trimmed = rest.trim_start();
            offset += rest[..rest.len() - trimmed.len()].chars().count();
            if trimmed.is_empty() {
                break;
            }
            let end = if tabular {
                trimmed.find('\t')
            } else {
                trimmed.find("  ")
            }
            .unwrap_or(trimmed.len());
            let label = &trimmed[..end];
            starts.push(offset);
            headers.push(label.trim_end().to_owned());
            offset += label.chars().count();
            rest = &trimmed[end..];
        }
        (headers.len() >= 2).then_some(Self {
            headers,
            starts,
            tabular,
        })
    }

    pub fn headers(&self) -> &[String] {
        &self.headers
    }

    pub fn row<'a>(&self, line: &'a str) -> Vec<&'a str> {
        if self.tabular {
            let mut fields: Vec<_> = line
                .splitn(self.headers.len(), '\t')
                .map(str::trim)
                .collect();
            fields.resize(self.headers.len(), "");
            return fields;
        }
        let mut gaps = Vec::new();
        let mut start = 0;
        let mut wide = 0;
        let mut chars = line.char_indices().enumerate().peekable();
        while let Some((pos, (byte, ch))) = chars.next() {
            if !ch.is_whitespace() {
                continue;
            }
            while chars.peek().is_some_and(|(_, (_, c))| c.is_whitespace()) {
                chars.next();
            }
            let Some(&(end, (after, _))) = chars.peek() else {
                break;
            };
            if byte == 0 {
                start = after;
                continue;
            }
            let padded = end - pos > 1 || ch == '\t';
            wide += usize::from(padded);
            gaps.push((pos, end, byte, after, padded));
        }
        let mut fields = Vec::with_capacity(self.headers.len());
        for (pos, end, byte, after, padded) in gaps {
            let Some(&next) = self.starts.get(fields.len() + 1) else {
                break;
            };
            // Prefer real padding to a single space inside a multi-word
            // value. A long value can consume all but one padding space.
            if padded {
                wide -= 1;
            } else if end < next || wide >= self.headers.len() - fields.len() - 1 {
                continue;
            }
            fields.push(&line[start..byte]);
            start = after;
            // A gap spanning another column can represent an omitted value
            // (notably PORTS). Don't infer blanks from an overlong token.
            while let Some(&following) = self.starts.get(fields.len() + 1) {
                if pos > self.starts[fields.len()]
                    || end + 1 < following
                    || wide >= self.headers.len() - fields.len() - 1
                {
                    break;
                }
                fields.push("");
            }
        }
        fields.push(line[start..].trim());
        fields.resize(self.headers.len(), "");
        fields
    }
}

pub fn resolve_path_target(
    raw: &str,
    cwd: Option<&str>,
    line: Option<u32>,
    col: Option<u32>,
) -> Option<PathTarget> {
    if raw.trim().is_empty() {
        return None;
    }
    // Paths belong to the command's host. Do not canonicalize through the
    // local filesystem or collapse ".." across possible symbolic links.
    let path = if raw == "~" || raw.starts_with("~/") || raw.starts_with('/') {
        raw.to_owned()
    } else if let Some(base) = cwd.filter(|s| !s.is_empty()) {
        format!("{}/{raw}", base.trim_end_matches('/'))
    } else {
        raw.to_owned()
    };
    let mut normalized = String::new();
    if path.starts_with('/') {
        normalized.push('/');
    }
    for part in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if !normalized.is_empty() && !normalized.ends_with('/') {
            normalized.push('/');
        }
        normalized.push_str(part);
    }
    if normalized.is_empty() {
        normalized.push('.');
    }
    Some(PathTarget {
        path: normalized,
        line,
        col,
    })
}

pub fn classify_status_tone(status: &str) -> LensTone {
    use LensTone::*;
    let status = status.trim().to_ascii_lowercase();
    let first = status.split_whitespace().next().unwrap_or("");
    match first {
        "up" if status.contains("(unhealthy)") || status.contains("(health: starting)") => Warning,
        "exited" if status.split_whitespace().nth(1) == Some("(0)") => Muted,
        "up" | "running" | "active" | "bound" | "ready" | "enabled" | "listening" | "listen"
        | "mounted" => Success,
        "estab" | "established" => Info,
        "pending" | "containercreating" | "terminating" | "restarting" | "paused"
        | "activating" | "deactivating" | "reloading" | "close-wait" | "time-wait" | "notready" => {
            Warning
        }
        s if s.starts_with("init:") => Warning,
        "exited" | "dead" | "crashloopbackoff" | "error" | "imagepullbackoff" | "errimagepull"
        | "oomkilled" | "failed" => Error,
        "created" | "completed" | "succeeded" | "inactive" | "disabled" | "static" | "masked" => {
            Muted
        }
        _ => Default,
    }
}

pub fn classify_percent_tone(pct: f32) -> LensTone {
    if pct >= 90.0 {
        LensTone::Error
    } else if pct >= 80.0 {
        LensTone::Warning
    } else {
        LensTone::Default
    }
}

pub(crate) fn percent_cell(value: &str) -> LensCell {
    match value.strip_suffix('%').and_then(|s| s.parse().ok()) {
        Some(pct) => badge(value, classify_percent_tone(pct)),
        None => text(value),
    }
}

pub(crate) fn text(value: &str) -> LensCell {
    LensCell::Text(value.into())
}

pub(crate) fn entry(key: &str, value: impl Into<String>) -> KeyValueEntry {
    KeyValueEntry {
        key: key.into(),
        value: value.into(),
        tone: LensTone::Default,
    }
}

pub(crate) fn metadata(entries: Vec<KeyValueEntry>) -> Option<LensNode> {
    (!entries.is_empty()).then_some(LensNode::KeyValue(vec![KeyValueSection {
        title: None,
        entries,
    }]))
}

pub(crate) fn summary(label: impl Into<String>, tone: LensTone) -> SummaryBadge {
    SummaryBadge {
        label: label.into(),
        tone,
    }
}

pub(crate) fn badge(value: &str, tone: LensTone) -> LensCell {
    LensCell::Badge {
        label: value.into(),
        tone,
    }
}

impl LensTable {
    pub(crate) fn new<'a>(
        labels: impl IntoIterator<Item = &'a str>,
        right: impl Fn(&str) -> bool,
    ) -> Self {
        let columns = labels
            .into_iter()
            .map(|label| LensColumn {
                id: label.to_ascii_lowercase().replace(' ', "_"),
                label: label.into(),
                align: if right(label) {
                    ColumnAlign::Right
                } else {
                    ColumnAlign::Left
                },
            })
            .collect();
        Self {
            columns,
            ..Self::default()
        }
    }

    fn at_limit(&mut self) -> bool {
        if self.rows.len() == MAX_LENS_ROWS {
            self.truncated_rows += 1;
            return true;
        }
        false
    }

    pub(crate) fn push_row(&mut self, row: impl IntoIterator<Item = LensCell>) {
        if !self.at_limit() {
            self.rows.push(row.into_iter().collect());
        }
    }

    pub(crate) fn push_fields(&mut self, fields: &[&str], cell: impl Fn(&str, &str) -> LensCell) {
        if self.at_limit() {
            return;
        }
        let row = self
            .columns
            .iter()
            .zip(fields)
            .map(|(column, value)| cell(&column.label, value))
            .collect();
        self.rows.push(row);
    }

    pub(crate) fn node(&self) -> Option<LensNode> {
        (!self.rows.is_empty()).then(|| LensNode::Table(self.clone()))
    }
}

// Right-aligned numbers do not start at their header offsets. For schemas
// with a free-form last field, preserve the remainder including inner spaces.
pub(crate) fn fields_with_tail(line: &str, count: usize) -> Option<Vec<&str>> {
    let mut rest = line.trim();
    let mut fields = Vec::with_capacity(count);
    for _ in 1..count {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    fields.push(rest);
    Some(fields)
}
