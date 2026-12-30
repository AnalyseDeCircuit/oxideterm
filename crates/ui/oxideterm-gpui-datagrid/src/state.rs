use crate::{CellCoord, DataGridSnapshot, DataGridSort, SelectionRange};
use gpui::{ListAlignment, ListState, SharedString, px};
use oxideterm_gpui_ui::virtual_list::{TauriVirtualListSpec, tauri_virtual_list_state};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

pub struct ColumnResizeDrag {
    pub(crate) col: usize,
    origin_x: f32,
    origin_width: f32,
}

type ColumnId = (SharedString, usize);

fn column_ids(snapshot: &DataGridSnapshot) -> Vec<ColumnId> {
    let mut counts = HashMap::new();
    snapshot
        .columns
        .iter()
        .map(|c| {
            let n = counts.entry(&c.key).or_insert(0);
            let id = (c.key.clone(), *n);
            *n += 1;
            id
        })
        .collect()
}

pub struct DataGridState {
    pub snapshot: Arc<DataGridSnapshot>,
    pub column_widths: Vec<f32>,
    pub hidden_columns: BTreeSet<SharedString>,
    ids: Vec<ColumnId>,
    resized: HashMap<ColumnId, f32>,
    visible: Vec<usize>,
    positions: Vec<usize>,
    offsets: Vec<f32>,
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
        let list_state = tauri_virtual_list_state(snapshot.row_count(), ListAlignment::Top, spec)
            .with_uniform_item_height(spec.row_height);
        let mut state = Self {
            hidden_columns: BTreeSet::new(),
            ids: column_ids(&snapshot),
            resized: HashMap::new(),
            column_widths: Vec::new(),
            visible: Vec::new(),
            positions: Vec::new(),
            offsets: Vec::new(),
            list_state,
            scroll_x: 0.0,
            viewport_width: 0.0,
            selection: None,
            drag_selecting: false,
            active_resize: None,
            sort: snapshot.sort.clone(),
            snapshot,
            spec,
        };
        state.apply_visibility();
        state
    }

    pub fn set_snapshot(&mut self, snapshot: Arc<DataGridSnapshot>) {
        if Arc::ptr_eq(&self.snapshot, &snapshot) {
            return;
        }
        self.replace_snapshot(snapshot, false);
    }

    pub(crate) fn replace_snapshot(
        &mut self,
        mut snapshot: Arc<DataGridSnapshot>,
        same_rows: bool,
    ) {
        self.finish_resize();
        self.drag_selecting = false;
        let ids = column_ids(&snapshot);
        // SQL estimates widths from the first few records. A new order changes
        // that sample, not the column layout. Never modify a shared plugin snapshot.
        if same_rows
            && self.ids == ids
            && let Some(next) = Arc::get_mut(&mut snapshot)
        {
            for (col, previous) in next.columns.iter_mut().zip(&self.snapshot.columns) {
                col.width = previous.width;
            }
        }
        let old = self.snapshot.row_count();
        let rows = snapshot.row_count();
        let mut anchor = self.list_state.logical_scroll_top();
        let scroll_key = self.snapshot.row_key(anchor.item_ix);
        let preserve = same_rows && ids == self.ids && old == rows;
        let range = self.selection.filter(|_| !preserve);
        let keys = [
            range.and_then(|s| self.snapshot.row_key(s.focus.row)),
            range.and_then(|s| self.snapshot.row_key(s.anchor.row)),
        ];
        let mut positions = [None; 2];
        let mut old_hits = [0usize; 2];
        let mut new_hits = [0usize; 2];
        let mut same_order = old == rows && ids == self.ids;
        let mut scroll = None;
        // One pass resolves both selection endpoints, duplicate keys and the scroll anchor.
        if keys[0].is_some() || scroll_key.is_some() {
            for i in 0..old.max(rows) {
                let before = self.snapshot.row_key(i);
                let after = snapshot.row_key(i);
                if scroll.is_none() && scroll_key.is_some() && scroll_key == after {
                    scroll = Some(i);
                }
                if range.is_none() && scroll.is_some() {
                    break;
                }
                same_order &= before == after;
                for (j, key) in keys.iter().enumerate() {
                    if key.is_none() {
                        continue;
                    }
                    old_hits[j] += usize::from(*key == before);
                    if *key == after {
                        positions[j] = Some(i);
                        new_hits[j] += 1;
                    }
                }
            }
        }
        if let Some(index) = scroll {
            anchor.item_ix = index;
        }
        if !preserve {
            self.selection = range.and_then(|range| {
                let remap = |coord: CellCoord, j: usize| {
                    if keys[j]?.is_null() || old_hits[j] != 1 || new_hits[j] != 1 {
                        return None;
                    }
                    let id = self.ids.get(coord.col)?;
                    let col = ids.iter().position(|item| item == id)?;
                    Some(CellCoord {
                        row: positions[j]?,
                        col,
                    })
                };
                let focus = remap(range.focus, 0)?;
                let start = remap(range.anchor, 1)?;
                // Never expand a rectangle to unrelated rows after sorting.
                Some(SelectionRange {
                    anchor: if same_order { start } else { focus },
                    focus,
                })
            });
        }
        if !ids.is_empty() && !self.resized.is_empty() {
            let live = ids.iter().collect::<std::collections::HashSet<_>>();
            self.resized.retain(|id, _| live.contains(id));
        }
        self.ids = ids;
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

        self.sort = snapshot.sort.clone();
        self.snapshot = snapshot;
        self.apply_visibility();
    }

    pub fn set_hidden_columns(&mut self, hidden: BTreeSet<SharedString>) {
        if self.hidden_columns == hidden {
            return;
        }
        self.finish_resize();
        self.drag_selecting = false;
        self.hidden_columns = hidden;
        self.apply_visibility();
    }

    pub(crate) fn reset_widths(&mut self) {
        self.resized.clear();
        self.apply_visibility();
    }

    fn apply_visibility(&mut self) {
        self.visible.clear();
        self.positions.clear();
        self.column_widths.clear();
        self.offsets.clear();
        self.offsets.push(0.);
        let mut x = 0.;
        for (i, col) in self.snapshot.columns.iter().enumerate() {
            // A hidden column points at the insertion position of its next neighbour.
            self.positions.push(self.visible.len());
            if self.hidden_columns.contains(&col.key) {
                self.column_widths.push(0.);
                continue;
            }
            let w = self
                .resized
                .get(&self.ids[i])
                .copied()
                .unwrap_or(col.width)
                .clamp(col.min_width, col.max_width);
            self.column_widths.push(w);
            self.visible.push(i);
            x += w;
            self.offsets.push(x);
        }
        self.selection = self.selection.and_then(|mut range| {
            let remaining = self.selected_columns(range);
            let (first, last) = (*remaining.first()?, *remaining.last()?);
            if range.anchor.col <= range.focus.col {
                range.anchor.col = first;
                range.focus.col = last;
            } else {
                range.anchor.col = last;
                range.focus.col = first;
            }
            Some(range)
        });
        self.set_scroll_x(self.scroll_x);
    }

    fn update_width(&mut self, col: usize, width: f32) {
        if self.is_column_hidden(col) || self.column_widths[col] == width {
            return;
        }
        self.column_widths[col] = width;
        for i in self.positions[col]..self.visible.len() {
            self.offsets[i + 1] = self.offsets[i] + self.column_widths[self.visible[i]];
        }
        self.set_scroll_x(self.scroll_x);
    }

    pub fn is_column_hidden(&self, col: usize) -> bool {
        self.positions
            .get(col)
            .is_some_and(|&pos| self.visible.get(pos) != Some(&col))
    }

    pub fn visible_column_indices(&self) -> Vec<usize> {
        self.visible.clone()
    }

    pub(crate) fn visible_columns(&self) -> &[usize] {
        &self.visible
    }

    pub(crate) fn selected_columns(&self, range: SelectionRange) -> &[usize] {
        let (start, end) = range.normalized();
        let a = self.visible.partition_point(|&c| c < start.col);
        let b = self.visible.partition_point(|&c| c <= end.col);
        &self.visible[a..b]
    }

    pub(crate) fn select_all_visible(&self) -> Option<SelectionRange> {
        Some(SelectionRange {
            anchor: CellCoord {
                row: 0,
                col: *self.visible.first()?,
            },
            focus: CellCoord {
                row: self.snapshot.row_count().checked_sub(1)?,
                col: *self.visible.last()?,
            },
        })
    }

    pub(crate) fn viewport_columns(&self, width: f32) -> (std::ops::Range<usize>, f32) {
        let start = self.offsets[1..].partition_point(|&end| end <= self.scroll_x);
        let end =
            self.offsets[..self.visible.len()].partition_point(|&x| x < self.scroll_x + width);
        (start..end.max(start), self.offsets[start] - self.scroll_x)
    }

    /// x is relative to the scrolling viewport, excluding the frozen gutter.
    pub fn hit_test(&self, x: f32) -> Option<usize> {
        if x < 0.0 || (self.viewport_width > 0.0 && x >= self.viewport_width) {
            return None;
        }
        let i = self.offsets[1..].partition_point(|&end| end <= x + self.scroll_x);
        self.visible.get(i).copied()
    }

    pub fn column_x_offset(&self, col: usize) -> Option<f32> {
        let pos = *self.positions.get(col)?;
        (self.visible.get(pos) == Some(&col)).then(|| self.offsets[pos])
    }

    pub fn move_focus(&self, from: CellCoord, dy: isize, dx: isize) -> Option<CellCoord> {
        let pos = *self.positions.get(from.col)?;
        let dx = if self.is_column_hidden(from.col) && dx > 0 {
            dx - 1
        } else {
            dx
        };
        let mut next = crate::move_focus(
            CellCoord { col: pos, ..from },
            dy,
            dx,
            self.snapshot.row_count(),
            self.visible.len(),
        )?;
        next.col = self.visible[next.col];
        Some(next)
    }

    pub(crate) fn set_row_height(&mut self, height: f32) {
        if self.spec.row_height != px(height) {
            let anchor = self.list_state.logical_scroll_top();
            self.spec.row_height = px(height);
            self.list_state
                .reset_with_uniform_height(self.snapshot.row_count(), px(height));
            self.list_state.scroll_to(anchor);
        }
    }

    /// Only a snapshot from the owner acknowledges a sort request.
    pub(crate) fn sort_request(&self, key: &SharedString) -> Option<DataGridSort> {
        let current = self
            .sort
            .as_ref()
            .filter(|s| s.column == *key)
            .map(|s| s.direction);
        crate::DataGridSortDirection::next(current).map(|direction| DataGridSort {
            column: key.clone(),
            direction,
        })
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
            let width = (drag.origin_width + (pointer_x - drag.origin_x))
                .clamp(column.min_width, column.max_width);
            let col = drag.col;
            self.resized.insert(self.ids[col].clone(), width);
            self.update_width(col, width);
        }
    }

    pub fn finish_resize(&mut self) {
        self.active_resize = None;
    }

    pub(crate) fn fit_width(&mut self, col: usize, width: f32) {
        let column = &self.snapshot.columns[col];
        let width = width.clamp(column.min_width, column.max_width);
        self.resized.insert(self.ids[col].clone(), width);
        self.update_width(col, width);
    }

    pub fn reset_column_width(&mut self, col: usize) {
        if let Some(column) = self.snapshot.columns.get(col) {
            let width = column.width.clamp(column.min_width, column.max_width);
            self.resized.remove(&self.ids[col]);
            self.update_width(col, width);
        }
    }

    pub fn total_content_width(&self) -> f32 {
        self.offsets.last().copied().unwrap_or_default()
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
