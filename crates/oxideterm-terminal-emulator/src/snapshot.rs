use std::{collections::HashMap, sync::Arc};

use alacritty_terminal::vte::ansi::CursorShape as AlacCursorShape;
use alacritty_terminal::{term::color::COUNT, vte::ansi::Rgb};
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
pub struct TerminalPaneViewport {
    pub id: u64,
    pub columns: std::ops::Range<usize>,
    pub rows: std::ops::Range<usize>,
}

#[derive(Clone, Debug)]
pub struct TerminalSnapshot {
    pub generation: u64,
    pub cols: usize,
    pub rows: usize,
    pub cursor_col: usize,
    pub width_mode: crate::CharacterWidthMode,
    /// Input boundary before glyph alignment, including the pending wrap at the right margin.
    pub input_cursor_col: usize,
    pub auto_wrap: bool,
    pub active_pane: Option<TerminalPaneViewport>,
    pub cursor_row: usize,
    pub cursor_shape: TerminalCursorShape,
    pub display_offset: usize,
    pub scrollback_lines: usize,
    pub lines: Vec<TerminalRow>,
    /// Cache provenance for raw emulator rows; composed or synthetic snapshots have none.
    #[doc(hidden)]
    pub row_reuse: Option<Arc<TerminalSnapshotRowReuse>>,
    pub logical_context: Vec<Arc<TerminalLogicalContext>>,
    pub images: Vec<TerminalImageSnapshot>,
}

#[derive(Debug)]
pub struct TerminalSnapshotRowReuse {
    pub(crate) palette: crate::TerminalPalette,
    pub(crate) overrides: [Option<Rgb>; COUNT],
    pub(crate) revisions: Vec<u64>,
}

/// Immutable text captured under the same emulator lock as the visible rows.
/// Only wrapped lines need off-screen context; rendering still uses viewport coordinates.
pub struct TerminalLogicalContext {
    pub text: Arc<zeroize::Zeroizing<String>>,
    pub signature: u64,
    pub cols: usize,
    pub members: Arc<Vec<TerminalLogicalMember>>,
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

#[derive(Debug)]
pub struct TerminalLogicalContextRow {
    pub source_id: usize,
    /// UTF-8 offsets in the full logical text, paired with physical columns.
    pub columns: Arc<Vec<(usize, usize)>>,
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
    pub fn logical_context_for_row(&self, row: usize) -> Option<&TerminalLogicalContext> {
        let source = self.lines.get(row)?.source_id;
        if source == 0 {
            return None;
        }
        self.logical_context
            .iter()
            .find(|context| context.rows.iter().any(|row| row.source_id == source))
            .map(AsRef::as_ref)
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalImageSnapshot {
    pub id: TerminalImageId,
    pub protocol: TerminalImageProtocol,
    pub row: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub z_index: i32,
    pub placeholder: bool,
    pub kitty: Option<oxideterm_terminal_graphics::KittyPlacement>,
    pub sixel: Option<oxideterm_terminal_graphics::SixelPlacement>,
    pub clipped_rows: usize,
    pub version: u64,
    pub data: Option<Arc<TerminalImageData>>,
}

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
        TerminalCell {
            ch,
            wide: false,
            fg: TerminalColor::rgb(0xe6, 0xe8, 0xeb),
            bg: TerminalColor::rgb(0x0d, 0x0f, 0x12),
            style_origin: TerminalStyleOrigin::default(),
            attrs: TerminalAttrs::default(),
            extra: None,
            cursor: false,
        }
    }

    #[test]
    fn terminal_snapshot_reuses_only_equal_row_cell_buffers() {
        let mut previous_row = TerminalRow {
            line_id: 1,
            source_id: 0,
            absolute_line: 0,
            cells: Arc::new(vec![test_cell('a')]),
            wrapped: false,
            pane_spans: Vec::new(),
            wide_wrap_padding: false,
            active_input: false,
            signature: 0,
        };
        previous_row.refresh_signature();

        let previous = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: 1,
            rows: 1,
            cursor_col: 0,
            width_mode: crate::CharacterWidthMode::Codepoint,
            input_cursor_col: 0,
            auto_wrap: true,
            active_pane: None,
            cursor_row: 0,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 0,
            lines: vec![previous_row],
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
            pane_spans: Vec::new(),
            wide_wrap_padding: false,
            active_input: false,
            signature: 0,
        };
        first_row.refresh_signature();
        let mut second_row = TerminalRow {
            line_id: 2,
            source_id: 0,
            absolute_line: 0,
            cells: Arc::new(vec![test_cell('b')]),
            wrapped: false,
            pane_spans: Vec::new(),
            wide_wrap_padding: false,
            active_input: false,
            signature: 0,
        };
        second_row.refresh_signature();
        let previous = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: 1,
            rows: 2,
            cursor_col: 0,
            width_mode: crate::CharacterWidthMode::Codepoint,
            input_cursor_col: 0,
            auto_wrap: true,
            active_pane: None,
            cursor_row: 1,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 1,
            scrollback_lines: 1,
            lines: vec![first_row, second_row],
            images: Vec::new(),
        };

        let mut moved_row = TerminalRow {
            line_id: 2,
            source_id: 0,
            absolute_line: -1,
            cells: Arc::new(vec![test_cell('b')]),
            wrapped: false,
            pane_spans: Vec::new(),
            wide_wrap_padding: false,
            active_input: false,
            signature: 0,
        };
        moved_row.refresh_signature();
        let mut new_bottom_row = TerminalRow {
            line_id: 3,
            source_id: 0,
            absolute_line: 1,
            cells: Arc::new(vec![test_cell('c')]),
            wrapped: false,
            pane_spans: Vec::new(),
            wide_wrap_padding: false,
            active_input: false,
            signature: 0,
        };
        new_bottom_row.refresh_signature();
        let mut next = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 0,
            cols: 1,
            rows: 2,
            cursor_col: 0,
            width_mode: crate::CharacterWidthMode::Codepoint,
            input_cursor_col: 0,
            auto_wrap: true,
            active_pane: None,
            cursor_row: 1,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 1,
            lines: vec![moved_row, new_bottom_row],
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
