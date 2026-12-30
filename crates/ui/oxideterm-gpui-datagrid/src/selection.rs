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
    let Some(range) = range.clamped(snapshot.row_count(), snapshot.columns.len()) else {
        return String::new();
    };
    let (start, end) = range.normalized();
    format_columns(
        snapshot,
        start.row..=end.row,
        &(start.col..=end.col).collect::<Vec<_>>(),
    )
}

pub(crate) fn format_columns(
    snapshot: &DataGridSnapshot,
    rows: std::ops::RangeInclusive<usize>,
    columns: &[usize],
) -> String {
    let mut output = String::new();
    let multiple = rows.start() != rows.end() || columns.len() > 1;
    for (index, row) in rows.enumerate() {
        if index != 0 {
            output.push('\n');
        }
        for (i, &col) in columns.iter().enumerate() {
            if i != 0 {
                output.push('\t');
            }
            let cell = snapshot.cell(row, col);
            let value = cell.as_ref().map_or("NULL", |cell| cell.copy_text());
            append_tsv_field(&mut output, value, multiple);
        }
    }
    output
}

pub fn append_tsv_field(output: &mut String, value: &str, multiple: bool) {
    if !multiple || !value.contains(['\t', '\n', '\r', '"']) {
        output.push_str(value);
        return;
    }
    output.push('"');
    for piece in value.split_inclusive('"') {
        output.push_str(piece);
        if piece.ends_with('"') {
            output.push('"');
        }
    }
    output.push('"');
}
