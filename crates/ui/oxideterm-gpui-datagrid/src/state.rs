use crate::{CellCoord, DataGridSnapshot, DataGridSort, SelectionRange};
use gpui::{ListAlignment, ListState, SharedString, px};
use oxideterm_gpui_ui::virtual_list::{TauriVirtualListSpec, tauri_virtual_list_state};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

pub struct ColumnResizeDrag {
    col: usize,
    origin_x: f32,
    origin_width: f32,
}

pub struct DataGridState {
    pub snapshot: Arc<DataGridSnapshot>,
    pub column_widths: Vec<f32>,
    pub hidden_columns: BTreeSet<SharedString>,
    hidden_widths: HashMap<usize, f32>,
    pub list_state: ListState,
    pub scroll_x: f32,
    /// Width of the scrolling strip, excluding the frozen gutter.
    pub viewport_width: f32,
    pub selection: Option<SelectionRange>,
    pub drag_selecting: bool,
    pub active_resize: Option<ColumnResizeDrag>,
    pub sort: Option<DataGridSort>,
    pub(crate) spec: TauriVirtualListSpec,
}

impl DataGridState {
    pub fn new(snapshot: Arc<DataGridSnapshot>, row_height: f32) -> Self {
        let spec = TauriVirtualListSpec::new(px(row_height), 4);
        let list_state = tauri_virtual_list_state(snapshot.rows.len(), ListAlignment::Top, spec)
            .with_uniform_item_height(spec.row_height);
        Self {
            hidden_columns: BTreeSet::new(),
            hidden_widths: HashMap::new(),
            column_widths: snapshot
                .columns
                .iter()
                .map(|c| c.width.clamp(c.min_width, c.max_width))
                .collect(),
            list_state,
            scroll_x: 0.0,
            viewport_width: 0.0,
            selection: None,
            drag_selecting: false,
            active_resize: None,
            sort: snapshot.sort.clone(),
            snapshot,
            spec,
        }
    }

    pub fn set_snapshot(&mut self, snapshot: Arc<DataGridSnapshot>) {
        if Arc::ptr_eq(&self.snapshot, &snapshot) {
            return;
        }
        self.finish_resize();
        self.drag_selecting = false;
        self.restore_widths();
        let resized: HashMap<_, _> = self
            .snapshot
            .columns
            .iter()
            .zip(&self.column_widths)
            .filter(|(col, width)| **width != col.width.clamp(col.min_width, col.max_width))
            .map(|(col, width)| (&col.key, *width))
            .collect();
        self.column_widths = snapshot
            .columns
            .iter()
            .map(|col| {
                resized
                    .get(&col.key)
                    .copied()
                    .unwrap_or(col.width)
                    .clamp(col.min_width, col.max_width)
            })
            .collect();

        let old = self.snapshot.rows.len();
        let rows = snapshot.rows.len();
        let mut anchor = self.list_state.logical_scroll_top();
        if let Some(Some(key)) = self.snapshot.row_keys.get(anchor.item_ix)
            && let Some(index) = snapshot
                .row_keys
                .iter()
                .position(|k| k.as_ref() == Some(key))
        {
            anchor.item_ix = index;
        }
        // Splice inserts rows without height hints. Seed the whole list once on
        // growth; removing a suffix can keep the remaining measurements.
        if rows > old {
            self.list_state
                .reset_with_uniform_height(rows, self.spec.row_height);
        } else if rows < old {
            self.list_state.splice(rows..old, 0);
        }
        anchor.item_ix = anchor.item_ix.min(rows.saturating_sub(1));
        self.list_state.scroll_to(anchor);
        self.selection = self
            .selection
            .and_then(|range| range.clamped(rows, snapshot.columns.len()));
        self.sort = snapshot.sort.clone();
        self.snapshot = snapshot;
        self.apply_visibility();
    }

    pub fn set_hidden_columns(&mut self, hidden: BTreeSet<SharedString>) {
        self.finish_resize();
        self.drag_selecting = false;
        self.restore_widths();
        self.hidden_columns = hidden;
        self.apply_visibility();
    }

    fn restore_widths(&mut self) {
        for (col, width) in self.hidden_widths.drain() {
            self.column_widths[col] = width;
        }
    }

    fn apply_visibility(&mut self) {
        // Keep the width strip indexed by snapshot column for pointer hit testing.
        for col in 0..self.column_widths.len() {
            if self.is_column_hidden(col) {
                self.hidden_widths
                    .insert(col, std::mem::take(&mut self.column_widths[col]));
            }
        }
        self.selection = self.selection.and_then(|range| {
            Some(SelectionRange {
                anchor: self.move_focus(range.anchor, 0, 0)?,
                focus: self.move_focus(range.focus, 0, 0)?,
            })
        });
        self.set_scroll_x(self.scroll_x);
    }

    pub fn is_column_hidden(&self, col: usize) -> bool {
        self.snapshot
            .columns
            .get(col)
            .is_some_and(|column| self.hidden_columns.contains(&column.key))
    }

    pub fn visible_column_indices(&self) -> Vec<usize> {
        (0..self.snapshot.columns.len())
            .filter(|&col| !self.is_column_hidden(col))
            .collect()
    }

    /// x is relative to the scrolling viewport, excluding the frozen gutter.
    pub fn hit_test(&self, x: f32) -> Option<usize> {
        if x < 0.0 || (self.viewport_width > 0.0 && x >= self.viewport_width) {
            return None;
        }
        let mut remaining = x + self.scroll_x;
        self.column_widths.iter().position(|width| {
            remaining -= width;
            remaining < 0.0
        })
    }

    pub fn column_x_offset(&self, col: usize) -> Option<f32> {
        (col < self.column_widths.len() && !self.is_column_hidden(col))
            .then(|| self.column_widths[..col].iter().sum())
    }

    pub fn move_focus(&self, from: CellCoord, dy: isize, dx: isize) -> Option<CellCoord> {
        let rows = self.snapshot.rows.len();
        if self.hidden_columns.is_empty() {
            return crate::move_focus(from, dy, dx, rows, self.snapshot.columns.len());
        }
        let visible = self.visible_column_indices();
        let (pos, dx) = match visible.binary_search(&from.col) {
            Ok(index) => (index, dx),
            Err(index) if dx > 0 => (index, dx - 1),
            Err(index) => (index, dx),
        };
        let mut next =
            crate::move_focus(CellCoord { col: pos, ..from }, dy, dx, rows, visible.len())?;
        next.col = visible[next.col];
        Some(next)
    }

    pub(crate) fn set_row_height(&mut self, height: f32) {
        if self.spec.row_height != px(height) {
            let anchor = self.list_state.logical_scroll_top();
            self.spec.row_height = px(height);
            self.list_state
                .reset_with_uniform_height(self.snapshot.rows.len(), px(height));
            self.list_state.scroll_to(anchor);
        }
    }

    pub fn begin_resize(&mut self, col: usize, pointer_x: f32) {
        self.active_resize = self
            .column_widths
            .get(col)
            .filter(|_| !self.is_column_hidden(col))
            .map(|&origin_width| ColumnResizeDrag {
                col,
                origin_x: pointer_x,
                origin_width,
            });
    }

    pub fn update_resize(&mut self, pointer_x: f32) {
        if let Some(drag) = &self.active_resize {
            let column = &self.snapshot.columns[drag.col];
            self.column_widths[drag.col] = (drag.origin_width + (pointer_x - drag.origin_x))
                .clamp(column.min_width, column.max_width);
            self.set_scroll_x(self.scroll_x);
        }
    }

    pub fn finish_resize(&mut self) {
        self.active_resize = None;
    }

    pub fn reset_column_width(&mut self, col: usize) {
        if let Some(column) = self.snapshot.columns.get(col) {
            let width = column.width.clamp(column.min_width, column.max_width);
            if let Some(saved) = self.hidden_widths.get_mut(&col) {
                *saved = width;
            } else {
                self.column_widths[col] = width;
            }
            self.set_scroll_x(self.scroll_x);
        }
    }

    pub fn total_content_width(&self) -> f32 {
        self.column_widths.iter().sum()
    }

    pub fn max_scroll_x(&self) -> f32 {
        (self.total_content_width() - self.viewport_width).max(0.0)
    }

    pub fn scroll_x_by(&mut self, delta: f32) {
        self.set_scroll_x(self.scroll_x + delta);
    }

    pub fn set_scroll_x(&mut self, x: f32) {
        self.scroll_x = x.clamp(0.0, self.max_scroll_x());
    }

    pub fn ensure_cell_visible_x(&mut self, col: usize) {
        if let Some(left) = self.column_x_offset(col) {
            let width = self.column_widths[col];
            let right = left + width;
            if left < self.scroll_x || width > self.viewport_width {
                self.set_scroll_x(left);
            } else if right > self.scroll_x + self.viewport_width {
                self.set_scroll_x(right - self.viewport_width);
            }
        }
    }
}
