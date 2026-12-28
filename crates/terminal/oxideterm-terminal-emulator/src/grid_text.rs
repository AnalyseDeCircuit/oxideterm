use oxideterm_terminal_engine::{
    event::EventListener,
    grid::Dimensions,
    index::Line,
    screen::{Term, cell::Flags},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalRetainedBounds {
    pub scrollback_lines: usize,
    pub rows: usize,
    pub cols: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridTextExtractMode {
    Simple,
    Lines,
    Block,
}

/// Inclusive endpoints in live grid coordinates, ordered by line.
#[derive(Clone, Copy, Debug)]
pub struct GridTextExtractRequest {
    pub start_line: i32,
    pub start_col: usize,
    pub end_line: i32,
    pub end_col: usize,
    pub mode: GridTextExtractMode,
    pub max_bytes: Option<usize>,
}

impl GridTextExtractRequest {
    /// Resolve both edges under the same grid lock as extraction.
    pub fn retained(max_bytes: Option<usize>) -> Self {
        Self {
            start_line: i32::MIN,
            start_col: 0,
            end_line: i32::MAX,
            end_col: usize::MAX,
            mode: GridTextExtractMode::Simple,
            max_bytes,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GridTextExtractResult {
    Extracted(String),
    TooLarge { max_bytes: usize },
}

pub fn retained_grid_bounds_from_term<T: EventListener>(term: &Term<T>) -> TerminalRetainedBounds {
    let grid = term.grid();
    TerminalRetainedBounds {
        scrollback_lines: grid.history_size(),
        rows: grid.screen_lines(),
        cols: grid.columns(),
    }
}

pub fn extract_grid_text_from_term<T: EventListener>(
    term: &Term<T>,
    request: GridTextExtractRequest,
) -> GridTextExtractResult {
    extract_visible_grid_text(term, request, &[])
}

/// Skip folded physical lines before reading any cells. Endpoints stay in
/// the original grid, including both columns of a rectangular selection.
pub fn extract_visible_grid_text<T: EventListener>(
    term: &Term<T>,
    request: GridTextExtractRequest,
    hidden: &[std::ops::Range<i32>],
) -> GridTextExtractResult {
    let bounds = retained_grid_bounds_from_term(term);
    if bounds.rows == 0 || bounds.cols == 0 {
        return GridTextExtractResult::Extracted(String::new());
    }
    let mut start = request.start_line.max(-(bounds.scrollback_lines as i32));
    let mut end = request.end_line.min(bounds.rows as i32 - 1);
    for range in hidden {
        if range.contains(&start) {
            start = range.end;
        }
    }
    for range in hidden.iter().rev() {
        if range.contains(&end) {
            end = range.start.saturating_sub(1);
        }
    }
    if start > end {
        return GridTextExtractResult::Extracted(String::new());
    }
    let block = request.mode == GridTextExtractMode::Block;
    let max_bytes = request.max_bytes.unwrap_or(usize::MAX);
    let mut text = String::new();
    let mut line = start;
    let mut gaps = hidden.iter().peekable();
    while line <= end {
        while gaps.peek().is_some_and(|r| r.end <= line) {
            gaps.next();
        }
        if let Some(range) = gaps.peek().filter(|r| r.contains(&line)) {
            line = range.end;
            continue;
        }
        let row = &term.grid()[Line(line)];
        let from = if block {
            request.start_col.min(request.end_col)
        } else if line == request.start_line {
            request.start_col
        } else {
            0
        };
        let to = if block {
            request.start_col.max(request.end_col).saturating_add(1)
        } else if line == request.end_line {
            request.end_col.saturating_add(1)
        } else {
            bounds.cols
        };
        let wrapped = !block
            && line < end
            && !gaps.peek().is_some_and(|r| r.start == line + 1)
            && to >= bounds.cols
            && row
                .last()
                .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE));
        let mut keep = text.len();
        let mut excess_padding = false;
        for cell in row.iter().take(to).skip(from) {
            if cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
            ) {
                continue;
            }
            let base = if cell.c == '\0' { ' ' } else { cell.c };
            for ch in std::iter::once(base).chain(cell.zerowidth().into_iter().flatten().copied()) {
                // Hard-line padding only counts against the budget if more text follows.
                let padding = !wrapped && ch.is_whitespace();
                if excess_padding || ch.len_utf8() > max_bytes - text.len() {
                    if !padding {
                        return GridTextExtractResult::TooLarge { max_bytes };
                    }
                    excess_padding = true;
                    continue;
                }
                text.push(ch);
                if !padding {
                    keep = text.len();
                }
            }
        }
        text.truncate(keep);
        if !wrapped && (line < end || request.mode == GridTextExtractMode::Lines) {
            if text.len() == max_bytes {
                return GridTextExtractResult::TooLarge { max_bytes };
            }
            text.push('\n');
        }
        line += 1;
    }
    GridTextExtractResult::Extracted(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TerminalSize;
    use GridTextExtractResult::{Extracted, TooLarge};
    use oxideterm_terminal_engine::{TerminalParser, event::VoidListener, screen::Config};

    fn terminal(cols: usize, rows: usize, text: &str) -> Term<VoidListener> {
        let size = TerminalSize {
            cols,
            rows,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        TerminalParser::new().advance(&mut term, text.as_bytes());
        term
    }

    #[test]
    fn wrapped_grid_text_respects_selection_shape_and_utf8_budget() {
        let term = terminal(4, 2, "abc界e\u{301} ");
        let extract = |request| extract_grid_text_from_term(&term, request);
        let all = GridTextExtractRequest::retained(Some(9));
        assert_eq!(extract(all), Extracted("abc界e\u{301}".into()));
        assert_eq!(
            extract(GridTextExtractRequest::retained(Some(8))),
            TooLarge { max_bytes: 8 }
        );
        let lines = GridTextExtractRequest {
            mode: GridTextExtractMode::Lines,
            ..all
        };
        assert_eq!(extract(lines), TooLarge { max_bytes: 9 });
        assert_eq!(
            extract(GridTextExtractRequest {
                max_bytes: None,
                ..lines
            }),
            Extracted("abc界e\u{301}\n".into())
        );
        assert_eq!(
            extract(GridTextExtractRequest {
                mode: GridTextExtractMode::Block,
                start_col: 3,
                end_col: 1,
                ..all
            }),
            Extracted("bc\ne\u{301}".into())
        );
    }

    #[test]
    fn retained_text_uses_only_the_active_grid_including_a_single_cell() {
        let all = GridTextExtractRequest::retained(None);
        let term = terminal(1, 1, "x");
        assert_eq!(
            extract_grid_text_from_term(&term, all),
            Extracted("x".into())
        );
        let mut term = terminal(4, 1, "old\r\nlive");
        assert_eq!(
            extract_grid_text_from_term(&term, all),
            Extracted("old\nlive".into())
        );
        TerminalParser::new().advance(&mut term, b"\x1b[?1049h\x1b[Halt");
        assert_eq!(
            extract_grid_text_from_term(&term, all),
            Extracted("alt".into())
        );
    }
}
