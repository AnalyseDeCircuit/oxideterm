use std::{collections::HashMap, sync::Arc};

use oxideterm_terminal_engine::attributes::CursorShape as AlacCursorShape;
use oxideterm_terminal_engine::{attributes::NamedColor, screen::color};
pub use oxideterm_terminal_graphics::{
    GraphicsOptions, KittyFileTransmissionControl, KittyFileTransmissionPrompt,
    TerminalImageAnimationState, TerminalImageData, TerminalImageFrame, TerminalImageId,
    TerminalImageProtocol,
};
pub use oxideterm_terminal_model::{
    TerminalAttrs, TerminalCell, TerminalColor, TerminalRow, TerminalStyleOrigin,
    TerminalUnderlineStyle,
};

#[derive(Clone, Debug)]
pub struct TerminalSnapshot {
    pub generation: u64,
    pub cols: usize,
    pub rows: usize,
    pub cursor_col: usize,
    pub cursor_row: usize,
    pub mouse_cursor: Option<&'static str>,
    pub cursor_shape: TerminalCursorShape,
    pub display_offset: usize,
    pub scrollback_lines: usize,
    pub lines: SnapshotRows,
    /// Cache provenance for raw emulator rows; composed or synthetic snapshots have none.
    #[doc(hidden)]
    pub row_reuse: Option<Arc<TerminalSnapshotRowReuse>>,
    pub logical_context: Vec<Arc<TerminalLogicalContext>>,
    pub images: Vec<TerminalImageSnapshot>,
}

/// Copy-on-write at both viewport and cell granularity. A paint-only
/// snapshot owns a single reference, not one reference per row.
#[derive(Clone, Debug, Default)]
pub struct SnapshotRows(Arc<RowStorage>);

#[derive(Clone, Debug, Default)]
struct RowStorage {
    rows: Vec<TerminalRow>,
    layout: std::sync::OnceLock<(std::ops::Range<usize>, u64)>,
    // One predecessor digest, never a chain of frames or cell buffers.
    edit: Option<LayoutEdit>,
    replacement: bool,
}

#[derive(Clone, Debug)]
pub struct LayoutEdit {
    pub previous_rows: u64,
    pub previous_context: u64,
    pub ranges: Arc<[std::ops::Range<usize>]>,
}

impl SnapshotRows {
    /// Only fully identified, disjoint source sets prove a cold viewport.
    /// Overlapping numeric ranges conservatively take the normal reuse path.
    pub fn disjoint_sources(&self, previous: &Self) -> bool {
        let bounds = |rows: &Self| {
            rows.iter().try_fold((usize::MAX, 0), |(lo, hi), row| {
                (row.source_id != 0).then_some((lo.min(row.source_id), hi.max(row.source_id)))
            })
        };
        !self.is_empty()
            && !previous.is_empty()
            && matches!((bounds(self), bounds(previous)), (Some((a, b)), Some((c, d))) if a > d || c > b)
    }

    pub fn mark_replacement(&mut self) {
        if let Some(rows) = Arc::get_mut(&mut self.0) {
            rows.replacement = true;
        }
    }

    pub fn is_replacement(&self) -> bool {
        self.0.replacement
    }

    fn digest(&self, rows: std::ops::Range<usize>) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        rows.fold(0, |digest, index| {
            let row = &self[index];
            let mut hash = DefaultHasher::new();
            index.hash(&mut hash);
            // Folded and unwrapped rows can keep their identity but move in the gutter.
            row.absolute_line.hash(&mut hash);
            row.source_id.hash(&mut hash);
            if row.source_id == 0 {
                row.line_id.hash(&mut hash);
            }
            row.signature.hash(&mut hash);
            row.wrapped.hash(&mut hash);
            row.active_input.hash(&mut hash);
            digest ^ hash.finish()
        })
    }

    pub(crate) fn begin_edit(&self, ranges: &[std::ops::Range<usize>]) -> Option<(u64, u64)> {
        let (visible, signature) = self.0.layout.get()?;
        let count: usize = ranges.iter().map(|range| range.len()).sum();
        if *visible != (0..self.len()) || count == 0 || count * 2 >= self.len() {
            return None;
        }
        Some((
            *signature,
            ranges
                .iter()
                .fold(*signature, |s, r| s ^ self.digest(r.clone())),
        ))
    }

    // The removed terms and replacement terms cover the same logical rows,
    // including both sides of a newly joined or split wrap boundary.
    pub(crate) fn finish_edit(
        &mut self,
        (previous_rows, unchanged): (u64, u64),
        previous_context: u64,
        ranges: Vec<std::ops::Range<usize>>,
    ) {
        let signature = ranges
            .iter()
            .fold(unchanged, |s, r| s ^ self.digest(r.clone()));
        let visible = 0..self.len();
        if let Some(storage) = Arc::get_mut(&mut self.0) {
            storage.layout = std::sync::OnceLock::from((visible, signature));
            storage.edit = Some(LayoutEdit {
                previous_rows,
                previous_context,
                ranges: ranges.into(),
            });
        }
    }

    pub fn layout_edit(&self, visible: &std::ops::Range<usize>) -> Option<&LayoutEdit> {
        if *visible != (0..self.len()) {
            return None;
        }
        self.0.edit.as_ref()
    }

    /// Cache only the first viewport, not every clip requested during scrolling.
    /// A mutable borrow invalidates the digest even on a synthetic snapshot.
    pub fn layout_signature(&self, visible: std::ops::Range<usize>) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let compute = || {
            let mut start = visible.start.min(self.len());
            let mut end = visible.end.min(self.len());
            while start > 0 && self[start - 1].wrapped {
                start -= 1;
            }
            while end > start && end < self.len() && self[end - 1].wrapped {
                end += 1;
            }
            let mut hash = DefaultHasher::new();
            (start, end).hash(&mut hash);
            hash.finish() ^ self.digest(start..end)
        };
        let (range, signature) = self.0.layout.get_or_init(|| (visible.clone(), compute()));
        if *range == visible {
            *signature
        } else {
            compute()
        }
    }
}

impl From<Vec<TerminalRow>> for SnapshotRows {
    fn from(rows: Vec<TerminalRow>) -> Self {
        Self(Arc::new(RowStorage {
            rows,
            layout: Default::default(),
            edit: None,
            replacement: false,
        }))
    }
}

impl FromIterator<TerminalRow> for SnapshotRows {
    fn from_iter<I: IntoIterator<Item = TerminalRow>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

impl std::ops::Deref for SnapshotRows {
    type Target = Vec<TerminalRow>;
    fn deref(&self) -> &Self::Target {
        &self.0.rows
    }
}

impl std::ops::DerefMut for SnapshotRows {
    fn deref_mut(&mut self) -> &mut Self::Target {
        let storage = Arc::make_mut(&mut self.0);
        storage.layout.take();
        storage.edit = None;
        storage.replacement = false;
        &mut storage.rows
    }
}

impl<'a> IntoIterator for &'a SnapshotRows {
    type Item = &'a TerminalRow;
    type IntoIter = std::slice::Iter<'a, TerminalRow>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut SnapshotRows {
    type Item = &'a mut TerminalRow;
    type IntoIter = std::slice::IterMut<'a, TerminalRow>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl IntoIterator for SnapshotRows {
    type Item = TerminalRow;
    type IntoIter = std::vec::IntoIter<TerminalRow>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.0).rows.into_iter()
    }
}

#[derive(Debug)]
pub struct TerminalSnapshotRowReuse {
    pub(crate) grapheme_width: bool,
    pub(crate) reverse_video: bool,
    pub(crate) history: (u64, u64, u64),
    pub(crate) prefix: (u64, u64, usize),
    pub(crate) history_len: usize,
    pub(crate) palette: crate::TerminalPalette,
    pub(crate) overrides: color::Colors,
    pub(crate) revisions: Vec<u64>,
}

/// Immutable text captured under the same emulator lock as the visible rows.
/// Only wrapped lines need off-screen context; rendering still uses viewport coordinates.
#[derive(Clone)]
pub struct TerminalLogicalContext {
    pub text: Arc<crate::TerminalLogicalText>,
    pub signature: u64,
    pub mapping_signature: u64,
    pub cols: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub active_input: bool,
    pub start_at_history_boundary: bool,
    pub rows: Vec<TerminalLogicalContextRow>,
}

#[derive(Debug, Clone)]
pub struct TerminalLogicalMember {
    pub source_id: usize,
    pub revision: u64,
    pub byte_start: usize,
}

#[derive(Clone, Debug)]
pub struct TerminalLogicalContextRow {
    pub source_id: usize,
    pub(crate) column_signature: u64,
    /// UTF-8 offsets in the full logical text, paired with physical columns.
    pub columns: Arc<Vec<(usize, usize)>>,
}

impl TerminalLogicalContext {
    /// Folded and clipped views can start in the middle of a context.
    /// Verify identity before using the common aligned-row shortcut.
    pub fn columns_for(&self, offset: usize, source_id: usize) -> Option<&[(usize, usize)]> {
        self.rows
            .get(offset)
            .filter(|row| row.source_id == source_id)
            .or_else(|| self.rows.iter().find(|row| row.source_id == source_id))
            .map(|row| row.columns.as_slice())
    }
}

impl TerminalLogicalContextRow {
    pub fn mapping_signature(rows: &[Self]) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        for row in rows {
            row.source_id.hash(&mut hash);
            row.column_signature.hash(&mut hash);
        }
        hash.finish()
    }
}

impl std::fmt::Debug for TerminalLogicalContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalLogicalContext")
            .field("text", &"[redacted]")
            .field("rows", &self.rows.len())
            .finish()
    }
}

impl TerminalSnapshot {
    /// A composed viewport has no single negotiated terminal mode.
    pub fn grapheme_width(&self) -> Option<bool> {
        self.row_reuse.as_ref().map(|meta| meta.grapheme_width)
    }

    fn override_color(&self, slot: usize) -> Option<TerminalColor> {
        let source = self.row_reuse.as_ref()?;
        let colors = &source.overrides;
        if colors.dynamic(slot) {
            let (fg, bg) = crate::palette::default_colors(&source.palette, colors);
            return Some(
                if matches!(slot, color::CURSOR_TEXT | color::SELECTION_FOREGROUND) {
                    bg
                } else {
                    fg
                },
            );
        }
        colors[slot].map(|c| TerminalColor::rgb(c.r, c.g, c.b))
    }

    pub fn selection_background(&self) -> Option<TerminalColor> {
        self.override_color(color::SELECTION_BACKGROUND)
    }

    pub fn selection_foreground(&self) -> Option<TerminalColor> {
        self.override_color(color::SELECTION_FOREGROUND)
    }

    pub fn cursor_background_override(&self) -> Option<TerminalColor> {
        self.override_color(NamedColor::Cursor as usize)
    }

    pub fn cursor_text_override(&self) -> Option<TerminalColor> {
        self.override_color(color::CURSOR_TEXT)
    }

    /// Search covers retained history as well as the viewport. Synthetic
    /// snapshots cannot certify a content hit from visible cells alone.
    pub fn shares_content_with(&self, previous: &Self) -> bool {
        matches!((&self.row_reuse, &previous.row_reuse),
            (Some(next), Some(old)) if next.history == old.history)
    }

    /// The grid position is independent of blink phase and cursor shape.
    pub fn context_signature(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut key = DefaultHasher::new();
        for context in &self.logical_context {
            context.signature.hash(&mut key);
            context.active_input.hash(&mut key);
            context.mapping_signature.hash(&mut key);
        }
        key.finish()
    }

    pub fn cursor_at(&self, row: usize, col: usize) -> bool {
        self.cursor_row == row
            && self.cursor_col == col
            && self
                .lines
                .get(row)
                .is_some_and(|line| col < line.cells.len())
    }

    pub fn logical_context_for_row(&self, row: usize) -> Option<&TerminalLogicalContext> {
        self.logical_context_arc_for_row(row).map(Arc::as_ref)
    }

    pub fn logical_context_arc_for_row(&self, row: usize) -> Option<&Arc<TerminalLogicalContext>> {
        let source = self.lines.get(row)?.source_id;
        if source == 0 {
            return None;
        }
        self.logical_context
            .iter()
            .find(|context| context.rows.iter().any(|row| row.source_id == source))
    }

    pub fn with_generation(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }

    pub fn reuse_unchanged_rows_from(&mut self, previous: &Self) -> usize {
        let stable_positions = self.lines.len() == previous.lines.len()
            && self
                .lines
                .iter()
                .zip(&previous.lines)
                .all(|(row, previous_row)| row.line_id != 0 && row.line_id == previous_row.line_id);
        if stable_positions {
            return self
                .lines
                .iter_mut()
                .zip(&previous.lines)
                .filter_map(|(row, previous_row)| {
                    row.reuse_cells_from_if_equal(previous_row).then_some(())
                })
                .count();
        }

        // Stable line identities follow output rows as they move through the viewport. Raw
        // backend snapshots retain the grid-line fallback until the pane assigns identities.
        let previous_rows_by_id = previous
            .lines
            .iter()
            .filter(|row| row.line_id != 0)
            .map(|row| (row.line_id, row))
            .collect::<HashMap<_, _>>();
        let previous_rows_by_line = previous
            .lines
            .iter()
            .map(|row| (row.absolute_line, row))
            .collect::<HashMap<_, _>>();
        let mut reused_rows = 0;
        for row in &mut self.lines {
            let previous_row = if row.line_id != 0 {
                previous_rows_by_id.get(&row.line_id)
            } else {
                previous_rows_by_line.get(&row.absolute_line)
            };
            let Some(previous_row) = previous_row else {
                continue;
            };
            if row.reuse_cells_from_if_equal(previous_row) {
                reused_rows += 1;
            }
        }
        reused_rows
    }
}

pub use oxideterm_terminal_engine::graphics::TerminalImageSnapshot;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum TerminalCursorShape {
    #[default]
    Block,
    Underline,
    Bar,
    Hollow,
    Hidden,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cell(ch: char) -> TerminalCell {
        TerminalCell::new(
            ch,
            TerminalColor::rgb(0xe6, 0xe8, 0xeb),
            TerminalColor::rgb(0x0d, 0x0f, 0x12),
            TerminalAttrs::default(),
            TerminalStyleOrigin::default(),
        )
    }

    #[test]
    fn terminal_snapshot_reuses_only_equal_row_cell_buffers() {
        let mut previous_row = TerminalRow {
            line_id: 1,
            source_id: 0,
            absolute_line: 0,
            cells: Arc::new(vec![test_cell('a')]),
            wrapped: false,
            active_input: false,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        previous_row.refresh_signature();

        let previous = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: 1,
            rows: 1,
            cursor_col: 0,
            cursor_row: 0,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 0,
            lines: vec![previous_row].into(),
            images: Vec::new(),
        };
        for (ch, expected_reused) in [('a', 1), ('b', 0)] {
            let mut next = previous.clone().with_generation(0);
            next.lines[0].cells = Arc::new(vec![test_cell(ch)]);
            next.lines[0].refresh_signature();

            assert_eq!(
                next.reuse_unchanged_rows_from(&previous),
                expected_reused,
                "{ch}"
            );
            assert_eq!(
                Arc::ptr_eq(&next.lines[0].cells, &previous.lines[0].cells),
                expected_reused == 1,
                "{ch}"
            );
            assert_eq!(next.lines[0].cells[0].ch, ch);
        }
    }

    #[test]
    fn terminal_snapshot_reuses_equal_rows_after_scroll_changes_viewport_index() {
        let mut first_row = TerminalRow {
            line_id: 1,
            source_id: 0,
            absolute_line: -1,
            cells: Arc::new(vec![test_cell('a')]),
            wrapped: false,
            active_input: false,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        first_row.refresh_signature();
        let mut second_row = TerminalRow {
            line_id: 2,
            source_id: 0,
            absolute_line: 0,
            cells: Arc::new(vec![test_cell('b')]),
            wrapped: false,
            active_input: false,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        second_row.refresh_signature();
        let previous = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: 1,
            rows: 2,
            cursor_col: 0,
            cursor_row: 1,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 1,
            scrollback_lines: 1,
            lines: vec![first_row, second_row].into(),
            images: Vec::new(),
        };

        let mut moved_row = TerminalRow {
            line_id: 2,
            source_id: 0,
            absolute_line: -1,
            cells: Arc::new(vec![test_cell('b')]),
            wrapped: false,
            active_input: false,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        moved_row.refresh_signature();
        let mut new_bottom_row = TerminalRow {
            line_id: 3,
            source_id: 0,
            absolute_line: 1,
            cells: Arc::new(vec![test_cell('c')]),
            wrapped: false,
            active_input: false,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        new_bottom_row.refresh_signature();
        let mut next = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 0,
            cols: 1,
            rows: 2,
            cursor_col: 0,
            cursor_row: 1,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 1,
            lines: vec![moved_row, new_bottom_row].into(),
            images: Vec::new(),
        };

        assert_eq!(next.reuse_unchanged_rows_from(&previous), 1);
        assert!(Arc::ptr_eq(&next.lines[0].cells, &previous.lines[1].cells));
        assert!(!Arc::ptr_eq(&next.lines[1].cells, &previous.lines[0].cells));
    }
}

impl From<AlacCursorShape> for TerminalCursorShape {
    fn from(value: AlacCursorShape) -> Self {
        match value {
            AlacCursorShape::Block => TerminalCursorShape::Block,
            AlacCursorShape::Underline => TerminalCursorShape::Underline,
            AlacCursorShape::Beam => TerminalCursorShape::Bar,
            AlacCursorShape::HollowBlock => TerminalCursorShape::Hollow,
            AlacCursorShape::Hidden => TerminalCursorShape::Hidden,
        }
    }
}
