use std::collections::VecDeque;
use std::ops::Range;

// Only an incomplete scalar may cross a page boundary. Invalid sequences before it
// are consumed on this page instead of accumulating the rest of the file.
fn complete_prefix(bytes: &[u8]) -> usize {
    for i in (bytes.len().saturating_sub(3)..bytes.len()).rev() {
        if bytes[i] & 0xc0 != 0x80 {
            if std::str::from_utf8(&bytes[i..]).is_err_and(|e| e.error_len().is_none()) {
                return i;
            }
            break;
        }
    }
    bytes.len()
}

pub fn append_local_preview_chunk(
    lines: &mut Vec<String>,
    carry_text: &mut String,
    carry_bytes: &mut Vec<u8>,
    data: Vec<u8>,
    eof: bool,
) {
    let mut bytes = if carry_bytes.is_empty() {
        data
    } else {
        let mut bytes = std::mem::take(carry_bytes);
        bytes.extend(data);
        bytes
    };
    if !eof {
        let end = complete_prefix(&bytes);
        carry_bytes.extend_from_slice(&bytes[end..]);
        bytes.truncate(end);
    }
    append_local_preview_text(lines, carry_text, &String::from_utf8_lossy(&bytes), eof);
}

pub fn append_local_preview_text(
    lines: &mut Vec<String>,
    carry: &mut String,
    mut text: &str,
    eof: bool,
) {
    while let Some((line, rest)) = text.split_once('\n') {
        carry.push_str(line);
        lines.push(std::mem::take(carry));
        text = rest;
    }
    carry.push_str(text);
    if eof {
        lines.push(std::mem::take(carry));
    }
}

#[derive(Default, Debug)]
pub struct VisualRows(Vec<(u32, u32, u32)>);
impl VisualRows {
    pub fn new(text: &str, width: usize) -> Self {
        Self::with_line_count(text, width).0
    }

    fn with_line_count(text: &str, width: usize) -> (Self, usize) {
        let mut result = Self::default();
        let mut base = 0;
        let mut newlines = 0;
        for (i, line) in text.split('\n').enumerate() {
            newlines = i;
            let mut start = 0;
            let mut number = (i + 1) as u32;
            for (index, (pos, _)) in line.char_indices().enumerate() {
                if index > 0 && index % width.max(1) == 0 {
                    result
                        .0
                        .push(((base + start) as u32, (base + pos) as u32, number));
                    number = 0;
                    start = pos;
                }
            }
            result
                .0
                .push(((base + start) as u32, (base + line.len()) as u32, number));
            base += line.len() + 1;
        }
        (result, newlines)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn row<'a>(&self, text: &'a str, index: usize) -> (Option<usize>, &'a str) {
        let (start, end, n) = self.0[index];
        (
            (n != 0).then_some(n as usize),
            &text[start as usize..end as usize],
        )
    }
}

pub struct PreparedPage {
    text: String,
    rows: VisualRows,
    size: u64,
    newlines: usize,
    eof: bool,
}

#[derive(Default, Debug)]
pub struct PreviewPages {
    index: Vec<PageOffset>,
    cache: VecDeque<(usize, String, VisualRows)>,
    rows: usize,
    bytes: u64,
    line: usize,
    continued: bool,
    eof: bool,
}
#[derive(Debug)]
struct PageOffset {
    byte: u64,
    row: usize,
    line: usize,
    continued: bool,
}

impl PreviewPages {
    pub fn rows(&self) -> usize {
        self.rows
    }
    pub fn eof(&self) -> bool {
        self.eof
    }
    fn page(&self, row: usize) -> usize {
        self.index
            .partition_point(|p| p.row <= row)
            .saturating_sub(1)
    }
    pub fn request(&self, range: Range<usize>) -> Option<u64> {
        if range.start < self.rows {
            for i in self.page(range.start)..=self.page(range.end.saturating_sub(1)) {
                if !self.cache.iter().any(|p| p.0 == i) {
                    return Some(self.index[i].byte);
                }
            }
        }
        (!self.eof && range.end >= self.rows).then_some(self.bytes)
    }
    pub fn row(&self, index: usize) -> Option<(Option<usize>, &str)> {
        if index >= self.rows {
            return None;
        }
        let i = self.page(index);
        let start = &self.index[i];
        let (_, text, rows) = self.cache.iter().find(|p| p.0 == i)?;
        let (mut number, line) = rows.row(text, index - start.row);
        if start.continued && index == start.row {
            number = None;
        }
        Some((number.map(|n| n + start.line), line))
    }
    pub fn insert(&mut self, offset: u64, bytes: Vec<u8>, eof: bool) -> Result<(), String> {
        self.insert_prepared(offset, Self::prepare(bytes, eof)?)
    }

    pub fn prepare(mut bytes: Vec<u8>, eof: bool) -> Result<PreparedPage, String> {
        // Re-read the short suffix at the next offset. Prefer complete physical
        // lines, but always advance on long lines without retaining their prefix.
        if !eof {
            let end = bytes
                .iter()
                .rposition(|&b| b == b'\n')
                .filter(|&i| i >= bytes.len() / 2)
                .map_or_else(|| complete_prefix(&bytes), |i| i + 1);
            if end == 0 {
                return Err("Incomplete preview read".into());
            }
            bytes.truncate(end);
        }
        let size = bytes.len() as u64;
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let (mut rows, newlines) = VisualRows::with_line_count(&text, 1024);
        if !eof && text.ends_with('\n') {
            rows.0.pop();
        }
        Ok(PreparedPage {
            text,
            rows,
            size,
            newlines,
            eof,
        })
    }

    pub fn insert_prepared(&mut self, offset: u64, page: PreparedPage) -> Result<(), String> {
        let PreparedPage {
            text,
            rows,
            size,
            newlines,
            eof,
        } = page;
        let i = if offset == self.bytes && !self.eof {
            self.index.push(PageOffset {
                byte: offset,
                row: self.rows,
                line: self.line,
                continued: self.continued,
            });
            self.bytes += size;
            self.rows += rows.len();
            self.line += newlines;
            self.continued = !text.ends_with('\n');
            self.eof = eof;
            self.index.len() - 1
        } else {
            let i = self
                .index
                .binary_search_by_key(&offset, |p| p.byte)
                .map_err(|_| "Invalid preview offset")?;
            let next = self.index.get(i + 1);
            if self.index[i].row + rows.len() != next.map_or(self.rows, |p| p.row)
                || offset + size != next.map_or(self.bytes, |p| p.byte)
            {
                return Err("File changed during preview".into());
            }
            i
        };
        // GPUI also measures row zero while scrolling deep in a uniform list.
        if self.cache.len() >= 12 {
            self.cache.remove(1);
        }
        self.cache.push_back((i, text, rows));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_pages_replay_evicted_rows_and_bound_split_scalars() {
        let mut pages = PreviewPages::default();
        let mut bytes = vec![b'x'; 2050];
        bytes.extend([0xff, 0xf0, 0x9f]);
        pages.insert(0, bytes, false).unwrap();
        assert_eq!(pages.row(2), Some((None, "xx�")));
        assert_eq!(pages.request(0..3), Some(2051));
        pages
            .insert(2051, "🚲\n".as_bytes().to_vec(), false)
            .unwrap();
        assert_eq!(pages.row(3), Some((None, "🚲")));
        for n in 0..15 {
            pages
                .insert(2056 + n * 2, b"a\n".to_vec(), n == 14)
                .unwrap();
        }
        assert_eq!(pages.request(3..4), Some(2051));
        pages
            .insert(2051, "🚲\n".as_bytes().to_vec(), false)
            .unwrap();
        assert_eq!(pages.row(3), Some((None, "🚲")));
        assert_eq!(pages.row(18), Some((Some(16), "a")));
        assert_eq!(pages.request(18..20), None);
    }
}
