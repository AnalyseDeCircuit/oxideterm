use crate::DataGridSnapshot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellCoord {
    pub row: usize,
    pub col: usize,
}

impl CellCoord {
    fn clamped(self, rows: usize, cols: usize) -> Option<Self> {
        Some(Self {
            row: self.row.min(rows.checked_sub(1)?),
            col: self.col.min(cols.checked_sub(1)?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRange {
    pub anchor: CellCoord,
    pub focus: CellCoord,
}

impl SelectionRange {
    pub fn normalized(self) -> (CellCoord, CellCoord) {
        let (a, b) = (self.anchor, self.focus);
        (
            CellCoord {
                row: a.row.min(b.row),
                col: a.col.min(b.col),
            },
            CellCoord {
                row: a.row.max(b.row),
                col: a.col.max(b.col),
            },
        )
    }

    pub fn contains(self, row: usize, col: usize) -> bool {
        let (start, end) = self.normalized();
        (start.row..=end.row).contains(&row) && (start.col..=end.col).contains(&col)
    }

    pub fn dimensions(self) -> (usize, usize) {
        let (start, end) = self.normalized();
        (end.row - start.row + 1, end.col - start.col + 1)
    }

    pub fn cell_count(self) -> usize {
        let (rows, cols) = self.dimensions();
        rows.saturating_mul(cols)
    }

    pub(crate) fn clamped(self, rows: usize, cols: usize) -> Option<Self> {
        Some(Self {
            anchor: self.anchor.clamped(rows, cols)?,
            focus: self.focus.clamped(rows, cols)?,
        })
    }
}

pub fn move_focus(
    from: CellCoord,
    dy: isize,
    dx: isize,
    rows: usize,
    cols: usize,
) -> Option<CellCoord> {
    CellCoord {
        row: from.row.saturating_add_signed(dy),
        col: from.col.saturating_add_signed(dx),
    }
    .clamped(rows, cols)
}

pub fn extend_selection(
    range: SelectionRange,
    focus: CellCoord,
    rows: usize,
    cols: usize,
) -> Option<SelectionRange> {
    SelectionRange { focus, ..range }.clamped(rows, cols)
}

pub fn select_all(rows: usize, cols: usize) -> Option<SelectionRange> {
    Some(SelectionRange {
        anchor: CellCoord::default(),
        focus: CellCoord {
            row: rows.checked_sub(1)?,
            col: cols.checked_sub(1)?,
        },
    })
}

pub fn format_selection_for_clipboard(
    snapshot: &DataGridSnapshot,
    range: SelectionRange,
) -> String {
    let Some(range) = range.clamped(snapshot.rows.len(), snapshot.columns.len()) else {
        return String::new();
    };
    let (start, end) = range.normalized();
    let mut output = String::new();
    for row in start.row..=end.row {
        if row != start.row {
            output.push('\n');
        }
        for col in start.col..=end.col {
            if col != start.col {
                output.push('\t');
            }
            let value = snapshot.rows[row]
                .get(col)
                .map_or("NULL", |cell| cell.copy_text());
            if start != end && value.contains(['\t', '\n', '\r', '"']) {
                output.push('"');
                output.push_str(&value.replace('"', "\"\""));
                output.push('"');
            } else {
                output.push_str(value);
            }
        }
    }
    output
}
