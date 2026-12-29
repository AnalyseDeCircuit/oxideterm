use oxideterm_terminal_engine::damage::{self, FrameBasis, FrameUpdate, Request, ViewportShift};
#[cfg(test)]
use oxideterm_terminal_engine::grid::Scroll;
use std::sync::Arc;

use oxideterm_terminal_engine::screen::color::Colors;
use oxideterm_terminal_engine::{
    event::EventListener,
    grid::Dimensions,
    index::{Column, Line},
    screen::{Term, cell::Flags},
};

use crate::{
    TerminalAttrs, TerminalCell, TerminalColor, TerminalCursorShape, TerminalGraphicsState,
    TerminalPalette, TerminalRow, TerminalSize, TerminalSnapshot, TerminalStyleOrigin,
    graphics::resolve_sixel_backgrounds,
    palette::{attrs_from_flags, style_colors_for_cell, style_origin_for_cell},
};

pub fn snapshot_from_term<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
) -> TerminalSnapshot {
    snapshot_from_term_with_display_offset(
        term,
        size,
        graphics,
        palette,
        term.grid().display_offset(),
        size.rows,
        None,
    )
}

pub fn snapshot_consuming_damage<T: EventListener>(
    term: &mut Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
) -> TerminalSnapshot {
    damage::capture_full(term, |term| {
        snapshot_from_term(term, size, graphics, palette)
    })
}

pub fn incremental_snapshot_from_term<T: EventListener>(
    term: &mut Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    previous: &TerminalSnapshot,
) -> TerminalSnapshot {
    update_snapshot(
        term,
        size,
        graphics,
        palette,
        SnapshotSource::Shared(previous),
        Request::Output,
    )
}

/// A redraw may retire its old viewport after selection and damage validation.
/// Read-only captures (including history and tmux panes) always keep their rows.
pub enum SnapshotSource<'a> {
    Shared(&'a TerminalSnapshot),
    Retiring(&'a mut TerminalSnapshot),
}

impl SnapshotSource<'_> {
    pub fn previous(&self) -> &TerminalSnapshot {
        match self {
            Self::Shared(snapshot) => snapshot,
            Self::Retiring(snapshot) => snapshot,
        }
    }
}

pub fn render_snapshot_from_term<T: EventListener>(
    term: &mut Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    source: SnapshotSource<'_>,
) -> TerminalSnapshot {
    update_snapshot(term, size, graphics, palette, source, Request::Output)
}

pub fn scroll_snapshot_from_term<T: EventListener>(
    term: &mut Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    delta: i32,
    previous: &TerminalSnapshot,
) -> TerminalSnapshot {
    update_snapshot(
        term,
        size,
        graphics,
        palette,
        SnapshotSource::Shared(previous),
        Request::Scroll(delta),
    )
}

fn update_snapshot<T: EventListener>(
    term: &mut Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    source: SnapshotSource<'_>,
    request: Request,
) -> TerminalSnapshot {
    let previous = source.previous();
    let basis = FrameBasis {
        cols: previous.cols,
        rows: previous.rows,
        line_count: previous.lines.len(),
        display_offset: previous.display_offset,
        scrollback_lines: previous.scrollback_lines,
    };
    let reuse = previous.row_reuse.as_deref().filter(|source| {
        source.reverse_video
            == term
                .mode()
                .contains(oxideterm_terminal_engine::screen::TermMode::REVERSE_VIDEO)
            && source.palette == *palette
            && source.overrides == *term.colors()
    });
    let unchanged = |term: &Term<T>, row: usize, original: usize| {
        let Some(source) = reuse else { return false };
        let Some(old) = previous.lines.get(original) else {
            return false;
        };
        let offset = previous.display_offset as i32;
        if old.source_id == 0 || old.absolute_line != i64::from(original as i32 - offset) {
            return false;
        }
        let current = &term.grid()[Line(row as i32 - offset)];
        old.source_id == current.identity()
            && source.revisions.get(original) == Some(&current.revision())
    };
    let update = damage::take_update(
        term,
        size,
        basis,
        request,
        |term, index| !unchanged(term, index, index),
        |term, damage| crate::selection::selection_overwritten(term, previous, damage),
    );
    let scrollback_lines = term.grid().history_size();
    let display_offset = term.grid().display_offset().min(scrollback_lines);
    // No partial frame may inherit colors or cells from an incompatible baseline.
    let dirty_rows = match if reuse.is_some() {
        update
    } else {
        FrameUpdate::Full
    } {
        FrameUpdate::Full => {
            return snapshot_from_term_with_display_offset(
                term,
                size,
                graphics,
                palette,
                display_offset,
                size.rows,
                Some(previous),
            );
        }
        FrameUpdate::ScrollUp { lines } => {
            return snapshot_from_term_after_scroll_up(
                term,
                size,
                graphics,
                palette,
                scrollback_lines,
                lines,
                previous,
                |row, original| unchanged(term, row, original),
            );
        }
        FrameUpdate::Viewport(shift) => {
            return viewport_snapshot(term, size, graphics, palette, previous, shift, |original| {
                // Scrolling the viewport changes the visual index, not the grid line.
                unchanged(term, original, original)
            });
        }
        FrameUpdate::Rows(rows) => rows,
    };
    // Move the viewport only for in-place output edits. Deferred renders,
    // scrolling and resets must leave the published source intact.
    let mut revisions = None;
    let (lines, previous): (_, &TerminalSnapshot) = match source {
        SnapshotSource::Retiring(previous) if !dirty_rows.is_empty() => {
            if let Some(metadata) = previous.row_reuse.as_mut().and_then(Arc::get_mut) {
                revisions = Some(std::mem::take(&mut metadata.revisions));
            }
            (std::mem::take(&mut previous.lines), previous)
        }
        SnapshotSource::Shared(old) => (old.lines.clone(), old),
        SnapshotSource::Retiring(old) => (old.lines.clone(), old),
    };
    let reuse = previous.row_reuse.as_deref();
    let mut snapshot = TerminalSnapshot {
        generation: previous.generation,
        cols: size.cols,
        rows: size.rows,
        cursor_row: previous.cursor_row,
        cursor_col: previous.cursor_col,
        mouse_cursor: term.mouse_cursor(),
        cursor_shape: previous.cursor_shape,
        lines,
        display_offset,
        scrollback_lines,
        row_reuse: None,
        logical_context: Vec::new(),
        images: Vec::new(),
    };
    let grapheme_width = term
        .mode()
        .contains(oxideterm_terminal_engine::screen::TermMode::GRAPHEME_CLUSTER);
    if dirty_rows.is_empty()
        && reuse.is_some_and(|source| {
            source.history == history_stamp(term) && source.grapheme_width == grapheme_width
        })
    {
        snapshot.row_reuse = previous.row_reuse.clone();
        snapshot.logical_context = previous.logical_context.clone();
        let cursor = term.renderable_content().cursor;
        let next_row = (cursor.point.line.0 + display_offset as i32).max(0) as usize;
        let next_col = cursor.point.column.0;
        let old_active = snapshot.cursor_row < size.rows && snapshot.cursor_col < size.cols;
        let new_active = next_row < size.rows && next_col < size.cols;
        if next_row != snapshot.cursor_row || old_active != new_active {
            let old = if old_active {
                active_input_row_range(&snapshot.lines, snapshot.cursor_row)
            } else {
                0..0
            };
            let new = if new_active {
                active_input_row_range(&snapshot.lines, next_row)
            } else {
                0..0
            };
            if old != new {
                for row in old {
                    snapshot.lines[row].set_active_input(false);
                }
                for row in new {
                    snapshot.lines[row].set_active_input(true);
                }
            }
            let absolute = (scrollback_lines as i64 + i64::from(cursor.point.line.0)) as usize;
            for context in &mut snapshot.logical_context {
                let active = (context.start_line..=context.end_line).contains(&absolute);
                if active != context.active_input {
                    Arc::make_mut(context).active_input = active;
                }
            }
        }
        snapshot.cursor_row = next_row;
        snapshot.cursor_col = next_col;
        snapshot.cursor_shape = cursor.shape.into();
        // Graphics can change independently of text, even if only an image
        // deletion was received.
        snapshot.images = graphics.view().visible_images_in(
            display_offset,
            size.rows,
            size.cols,
            term.visible_graphics_page(),
        );
        resolve_sixel_backgrounds(&mut snapshot.images, palette, term.colors());
        return snapshot;
    }
    let cursor = term.renderable_content().cursor;
    let next_row = (cursor.point.line.0 + display_offset as i32).max(0) as usize;
    let next_col = cursor.point.column.0;
    let history = history_stamp(term);
    let old = reuse.expect("row updates require a compatible frame");
    let local = display_offset == 0
        && old.history.0 == history.0
        && old.history.1 == history.1
        && old.prefix == term.grid().history_prefix_stamp()
        && !dirty_rows.is_empty();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    if local {
        // A cursor transition also changes prompt/path styling. Include both
        // active lines even when neither contains a modified cell.
        let mut include = |row: usize| {
            if row < size.rows {
                ranges.push(row..row + 1);
            }
        };
        for damage in &dirty_rows {
            include(damage.line);
        }
        if next_row != snapshot.cursor_row
            || (next_col < size.cols) != (snapshot.cursor_col < size.cols)
        {
            include(snapshot.cursor_row);
            include(next_row);
        }
        ranges.sort_unstable_by_key(|r| r.start);
        let joined = |i: usize| {
            snapshot.lines[i].wrapped
                || term.grid()[Line(i as i32)]
                    .last()
                    .is_some_and(|c| c.flags.contains(Flags::WRAPLINE))
        };
        let mut count = 0;
        for index in 0..ranges.len() {
            let mut span = ranges[index].clone();
            if count > 0 && span.start < ranges[count - 1].end {
                continue;
            }
            while span.start > 0 && joined(span.start - 1) {
                span.start -= 1;
            }
            while span.end < size.rows && joined(span.end - 1) {
                span.end += 1;
            }
            if count > 0 && span.start <= ranges[count - 1].end {
                ranges[count - 1].end = span.end;
            } else {
                ranges[count] = span;
                count += 1;
            }
        }
        ranges.truncate(count);
    }
    let edit = snapshot.lines.begin_edit(&ranges);
    let mut blank_cells = None;
    for damage in dirty_rows {
        let row = damage.line;
        let source = &term.grid()[Line(row as i32 - display_offset as i32)];
        let target = &mut snapshot.lines[row];
        // Cover the partner cells of wide glyphs at both cuts. The row's
        // width and wrap bit are part of the signature's fixed header.
        let left = damage.left.saturating_sub(2);
        let end = damage.right.saturating_add(3).min(size.cols);
        if target.source_id != 0
            && source.rendition() == 0
            && target.hints.rendition() == 0
            && !term
                .mode()
                .contains(oxideterm_terminal_engine::screen::TermMode::REVERSE_VIDEO)
            && target.source_id == source.identity()
            && target.absolute_line == row as i64 - display_offset as i64
            && left < end
            && (end - left < size.cols / 2 || Arc::get_mut(&mut target.cells).is_some())
            && target.cells.len() == size.cols
            && source.len() == size.cols
            && target.wrapped
                == source
                    .last()
                    .is_some_and(|c| c.flags.contains(Flags::WRAPLINE))
        {
            target.replace_columns(left..end, |cells| {
                let mut destinations = cells.iter_mut();
                visit_styled_cells(
                    (left..end).map(|i| source.cell(Column(i))),
                    palette,
                    term.colors(),
                    |cell| *destinations.next().unwrap() = cell,
                );
            });
            target.set_output_millis(source.output_millis());
        } else {
            let mut next =
                snapshot_row_from_term(term, size, palette, display_offset, row, &mut blank_cells);
            next.line_id = target.line_id;
            *target = next;
        }
    }
    if local {
        snapshot.cursor_row = next_row;
        snapshot.cursor_col = next_col;
        snapshot.cursor_shape = cursor.shape.into();
        let active = if next_row < size.rows && next_col < size.cols {
            active_input_row_range(&snapshot.lines, next_row)
        } else {
            0..0
        };
        let mut revisions = revisions.unwrap_or_else(|| old.revisions.clone());
        for index in ranges.iter().cloned().flatten() {
            let row = &mut snapshot.lines[index];
            row.set_active_input(active.contains(&index));
            revisions[index] = if row.source_id == 0 {
                0
            } else {
                term.grid()[Line(index as i32)].revision()
            };
        }
        snapshot.row_reuse = Some(Arc::new(crate::snapshot::TerminalSnapshotRowReuse {
            grapheme_width,
            reverse_video: old.reverse_video,
            history,
            revisions,
            prefix: old.prefix,
            history_len: old.history_len,
            palette: old.palette,
            overrides: old.overrides,
        }));
        crate::logical_context::capture_edits(term, &mut snapshot, previous, &ranges);
        snapshot.images = graphics.view().visible_images_in(
            display_offset,
            size.rows,
            size.cols,
            term.visible_graphics_page(),
        );
        resolve_sixel_backgrounds(&mut snapshot.images, palette, term.colors());
        if let Some(edit) = edit {
            snapshot
                .lines
                .finish_edit(edit, previous.context_signature(), ranges);
        }
    } else {
        refresh_snapshot_metadata(
            &mut snapshot,
            term,
            size,
            graphics,
            palette,
            display_offset,
            Some(previous),
        );
    }
    snapshot
}

fn snapshot_from_term_after_scroll_up<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    scrollback_lines: usize,
    scroll_up: usize,
    previous: &TerminalSnapshot,
    unchanged: impl Fn(usize, usize) -> bool,
) -> TerminalSnapshot {
    let mut lines = Vec::with_capacity(size.rows);
    let mut blank_cells = None;
    for row in 0..size.rows {
        let previous_row = row + scroll_up;
        // Even a clean row may belong to another line if the previous snapshot
        // was taken between the scroll and the next damage acknowledgement.
        if unchanged(row, previous_row) {
            let mut retained = previous.lines[previous_row].clone();
            retained.absolute_line = row as i64;
            lines.push(retained);
            continue;
        }

        let mut next_row = snapshot_row_from_term(term, size, palette, 0, row, &mut blank_cells);
        if let Some(old) = previous.lines.get(previous_row)
            && old.source_id != 0
            && old.source_id == next_row.source_id
        {
            next_row.line_id = old.line_id;
        }
        lines.push(next_row);
    }
    let mut snapshot = TerminalSnapshot {
        generation: previous.generation,
        cols: size.cols,
        rows: size.rows,
        display_offset: 0,
        scrollback_lines,
        lines: lines.into(),
        cursor_row: previous.cursor_row,
        cursor_col: previous.cursor_col,
        mouse_cursor: term.mouse_cursor(),
        cursor_shape: previous.cursor_shape,
        images: Vec::new(),
        logical_context: Vec::new(),
        row_reuse: None,
    };
    refresh_snapshot_metadata(
        &mut snapshot,
        term,
        size,
        graphics,
        palette,
        0,
        Some(previous),
    );
    snapshot
}

fn viewport_snapshot<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    previous: &TerminalSnapshot,
    shift: ViewportShift,
    unchanged: impl Fn(usize) -> bool,
) -> TerminalSnapshot {
    let scrollback_lines = term.grid().history_size();
    let display_offset = term.grid().display_offset().min(scrollback_lines);
    let mut blank_cells = None;
    let lines = (0..size.rows)
        .map(|row| {
            shift
                .reusable_source(row)
                .filter(|&original| unchanged(original))
                .and_then(|previous_row| previous.lines.get(previous_row))
                .cloned()
                .unwrap_or_else(|| {
                    snapshot_row_from_term(
                        term,
                        size,
                        palette,
                        display_offset,
                        row,
                        &mut blank_cells,
                    )
                })
        })
        .collect::<Vec<_>>();

    let mut snapshot = TerminalSnapshot {
        row_reuse: None,
        logical_context: Vec::new(),
        generation: 0,
        cols: size.cols,
        rows: size.rows,
        cursor_col: previous.cursor_col,
        cursor_row: previous.cursor_row,
        mouse_cursor: term.mouse_cursor(),
        cursor_shape: previous.cursor_shape,
        display_offset,
        scrollback_lines,
        lines: lines.into(),
        images: Vec::new(),
    };
    refresh_snapshot_metadata(
        &mut snapshot,
        term,
        size,
        graphics,
        palette,
        display_offset,
        Some(previous),
    );
    snapshot
}

pub fn snapshot_from_term_with_display_offset<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    display_offset: usize,
    rows: usize,
    previous: Option<&TerminalSnapshot>,
) -> TerminalSnapshot {
    let scrollback_lines = term.total_lines().saturating_sub(term.screen_lines());
    let display_offset = display_offset.min(scrollback_lines);
    let requested_rows = rows.max(1);
    let reusable = previous
        .filter(|previous| previous.cols == size.cols)
        .and_then(|previous| Some((previous, previous.row_reuse.as_ref()?)))
        .filter(|(_, source)| {
            source.reverse_video
                == term
                    .mode()
                    .contains(oxideterm_terminal_engine::screen::TermMode::REVERSE_VIDEO)
                && source.palette == *palette
                && source.overrides == *term.colors()
        });
    let mut blank_cells = None;
    let lines = (0..requested_rows)
        .map(|index| {
            let grid_line = index as i64 - display_offset as i64;
            // These snapshots are read-only: row revisions are independent of who last
            // consumed emulator damage, and survive movement through the viewport.
            if let Some((previous, source)) = reusable
                && let Ok(previous_index) =
                    usize::try_from(grid_line + previous.display_offset as i64)
                && let Some(row) = previous.lines.get(previous_index)
                && row.source_id != 0
                && row.absolute_line == grid_line
                && grid_line >= -(scrollback_lines as i64)
                && grid_line < term.screen_lines() as i64
            {
                let current = &term.grid()[Line(grid_line as i32)];
                if row.source_id == current.identity()
                    && source.revisions.get(previous_index) == Some(&current.revision())
                {
                    return row.clone();
                }
            }
            snapshot_row_from_term(term, size, palette, display_offset, index, &mut blank_cells)
        })
        .collect();

    let mut snapshot = TerminalSnapshot {
        row_reuse: None,
        logical_context: Vec::new(),
        generation: 0,
        cols: size.cols,
        rows: size.rows,
        cursor_col: 0,
        cursor_row: usize::MAX,
        mouse_cursor: term.mouse_cursor(),
        cursor_shape: TerminalCursorShape::Hidden,
        display_offset,
        scrollback_lines,
        lines,
        images: Vec::new(),
    };
    refresh_snapshot_metadata(
        &mut snapshot,
        term,
        size,
        graphics,
        palette,
        display_offset,
        previous,
    );
    snapshot
}

pub fn same_grid_history<T: EventListener>(term: &Term<T>, previous: &TerminalSnapshot) -> bool {
    previous.row_reuse.as_ref().is_some_and(|old| {
        old.history == history_stamp(term) && old.prefix == term.grid().history_prefix_stamp()
    }) && previous.scrollback_lines == term.grid().history_size()
        && previous.rows == term.screen_lines()
        && previous.cols == term.columns()
}

/// Read the gaps of a folded viewport under the same grid guard. The rows
/// are packed in request order; image positions remain relative to the
/// first physical row. This read never consumes or resets renderer damage.
pub fn snapshot_fold_gaps<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    previous: &TerminalSnapshot,
    gaps: &[std::ops::Range<usize>],
) -> Option<TerminalSnapshot> {
    let history = term.grid().history_size();
    let basis = previous.row_reuse.as_deref()?;
    if term
        .mode()
        .contains(oxideterm_terminal_engine::screen::TermMode::ALT_SCREEN)
        || previous.display_offset > history
        || previous.cols != size.cols
        || previous.rows != size.rows
        || !same_grid_history(term, previous)
        || previous.lines.len() > size.rows
        || basis.palette != *palette
        || basis.overrides != *term.colors()
        || basis.reverse_video
            != term
                .mode()
                .contains(oxideterm_terminal_engine::screen::TermMode::REVERSE_VIDEO)
    {
        return None;
    }
    // In-place edits need not move history. Reject a mixed frame even for
    // a prompt overwrite with unchanged dimensions and scrollback length.
    for (index, row) in previous.lines.iter().enumerate() {
        let grid_line = index as i32 - previous.display_offset as i32;
        let current = &term.grid()[Line(grid_line)];
        if current.identity() != row.source_id
            || basis.revisions.get(index) != Some(&current.revision())
        {
            return None;
        }
    }
    let origin = gaps.first()?.start.min(history);
    let mut result = TerminalSnapshot {
        lines: Default::default(),
        logical_context: Vec::new(),
        images: Vec::new(),
        display_offset: history - origin,
        row_reuse: None,
        ..*previous
    };
    let mut contexts = Vec::new();
    let mut blank = None;
    let mut end = origin;
    for gap in gaps {
        if gap.start < end
            || gap.is_empty()
            || gap.end > history + size.rows
            || gap.len()
                > size
                    .rows
                    .saturating_add(1)
                    .saturating_sub(result.lines.len())
        {
            return None;
        }
        end = gap.end;
        let window = gap.start - origin..gap.end - origin;
        crate::logical_context::capture_window(
            term,
            &result,
            Some(previous),
            window.clone(),
            &mut contexts,
        );
        for index in window {
            let mut row = snapshot_row_from_term(
                term,
                size,
                palette,
                result.display_offset,
                index,
                &mut blank,
            );
            let absolute = origin + index;
            row.set_active_input(
                absolute == history + term.grid().cursor.point.line.0 as usize
                    || contexts.last().is_some_and(|ctx| {
                        ctx.active_input && (ctx.start_line..=ctx.end_line).contains(&absolute)
                    }),
            );
            result.lines.push(row);
        }
    }
    result.logical_context = contexts;
    result.images = graphics.view().visible_images_in(
        result.display_offset,
        end - origin,
        size.cols,
        term.visible_graphics_page(),
    );
    resolve_sixel_backgrounds(&mut result.images, palette, term.colors());
    Some(result)
}

/// Hash while the newly produced cells are hot. Active input is a separate toggle.
fn snapshot_row_from_term<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
    palette: &TerminalPalette,
    display_offset: usize,
    row: usize,
    blank_cells: &mut Option<Arc<Vec<TerminalCell>>>,
) -> TerminalRow {
    let grid_line = row as i32 - display_offset as i32;
    let grid = term.grid();
    let source = (grid_line >= -(grid.history_size() as i32)
        && grid_line < term.screen_lines() as i32)
        .then(|| &grid[Line(grid_line)]);
    let overrides = term.colors();
    let mut scan = oxideterm_terminal_model::RowScan::default();
    let (cells, wrapped) =
        if let Some(content) = source.and_then(|line| line.plain_history_cells(size.cols)) {
            let blank = default_terminal_cell(palette, overrides);
            let mut normal = blank.clone();
            use oxideterm_terminal_engine::attributes::{Color, NamedColor};
            normal.fg = style_colors_for_cell(
                Color::Named(NamedColor::Foreground),
                Color::Named(NamedColor::Background),
                ' ',
                TerminalAttrs::default(),
                palette,
                overrides,
            )
            .0;
            let mut cells = Vec::with_capacity(size.cols);
            for (ch, wide) in content {
                let mut cell =
                    if normal.fg != blank.fg && crate::palette::is_terminal_decoration_glyph(ch) {
                        blank.clone()
                    } else {
                        normal.clone()
                    };
                cell.ch = ch;
                cell.wide = wide;
                scan.observe(cells.len(), &cell);
                cells.push(cell);
            }
            if cells.len() < size.cols {
                scan.observe(cells.len(), &blank);
            }
            cells.resize(size.cols, blank);
            (Arc::new(cells), false)
        } else if let Some(content) = source.and_then(|line| line.display_cells(size.cols)) {
            let mut cells = Vec::with_capacity(size.cols);
            let wrapped = visit_styled_cells(content, palette, overrides, |cell| {
                scan.observe(cells.len(), &cell);
                cells.push(cell);
            });
            if cells.len() < size.cols {
                let blank = default_terminal_cell(palette, overrides);
                scan.observe(cells.len(), &blank);
                cells.resize(size.cols, blank);
            }
            (Arc::new(cells), wrapped)
        } else {
            // Preserve row identity while sharing the frame's empty cell buffer.
            let cells = blank_cells.get_or_insert_with(|| {
                Arc::new(vec![default_terminal_cell(palette, overrides); size.cols])
            });
            (Arc::clone(cells), false)
        };
    let rendition = source.map_or(0, |line| line.rendition());
    let mut row = TerminalRow {
        line_id: 0,
        source_id: source.map_or(0, |line| line.identity()),
        absolute_line: i64::from(grid_line),
        wrapped,
        active_input: false,
        signature: 0,
        timestamp_signature: None,
        hints: Default::default(),
        cells,
    };
    row.hints = row.hints.with_rendition(rendition);
    if term
        .mode()
        .contains(oxideterm_terminal_engine::screen::TermMode::REVERSE_VIDEO)
    {
        for cell in row.cells_mut() {
            let fg = cell.fg;
            cell.fg = cell.bg;
            cell.bg = fg;
        }
        row.refresh_signature();
    } else {
        row.finish_scan(scan);
    }
    row.set_output_millis(source.and_then(|line| line.output_millis()));
    row
}

pub(crate) fn append_styled_cells<'a>(
    cells: &mut Vec<TerminalCell>,
    source: impl Iterator<Item = oxideterm_terminal_engine::screen::cell::CellRef<'a>>,
    palette: &TerminalPalette,
    overrides: &Colors,
) -> bool {
    visit_styled_cells(source, palette, overrides, |cell| cells.push(cell))
}

fn visit_styled_cells<'a>(
    source: impl Iterator<Item = oxideterm_terminal_engine::screen::cell::CellRef<'a>>,
    palette: &TerminalPalette,
    overrides: &Colors,
    mut emit: impl FnMut(TerminalCell),
) -> bool {
    let mut recent_styles = [None, None];
    let mut next_style_slot = 0;
    let mut previous_extra = None;
    let mut wrapped = false;
    // Default trailing cells have fixed paint data, so skip color and metadata conversion.
    for cell in source {
        // A wrap flag makes the cell non-default, even on a wide-character spacer.
        wrapped |= cell.flags.contains(Flags::WRAPLINE);
        let leading_wide_spacer = cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER);
        let spacer = leading_wide_spacer || cell.flags.contains(Flags::WIDE_CHAR_SPACER);
        // Spacers keep their own colors so a wide glyph's background covers both cells.
        let ch = if spacer || cell.c == '\0' {
            ' '
        } else {
            cell.c
        };
        let attrs = attrs_from_flags(cell.flags);
        let effective_fg = if attrs.inverse() { cell.bg } else { cell.fg };
        let ((fg, bg), style_origin) = if crate::palette::is_app_chosen_exact_color(&effective_fg) {
            (
                style_colors_for_cell(cell.fg, cell.bg, ch, attrs, palette, overrides),
                style_origin_for_cell(cell.fg, cell.bg, attrs),
            )
        } else {
            // Decoration glyphs bypass contrast adjustment even inside the same ANSI style run.
            let style_key = (
                cell.fg,
                cell.bg,
                attrs,
                crate::palette::is_terminal_decoration_glyph(ch),
            );
            if let Some((_, colors, origin)) = recent_styles
                .iter()
                .flatten()
                .find(|(key, _, _)| *key == style_key)
            {
                (*colors, *origin)
            } else {
                let colors = style_colors_for_cell(cell.fg, cell.bg, ch, attrs, palette, overrides);
                let origin = style_origin_for_cell(cell.fg, cell.bg, attrs);
                recent_styles[next_style_slot] = Some((style_key, colors, origin));
                next_style_slot = (next_style_slot + 1) % recent_styles.len();
                (colors, origin)
            }
        };
        let (fg, style_origin) = if overrides.special_modes() != 0 {
            let flags = u8::from(attrs.bold())
                | (u8::from(attrs.underline()) << 1)
                | (u8::from(cell.effects() & 3 != 0) << 2)
                | (u8::from(attrs.inverse()) << 3)
                | (u8::from(attrs.italic()) << 4);
            let modes = overrides.special_modes() & flags;
            let color = (0..5).find_map(|i| {
                if modes & (1 << i) == 0 {
                    return None;
                }
                overrides[oxideterm_terminal_engine::screen::color::SPECIAL + i]
            });
            if let Some(c) = color {
                (
                    TerminalColor::rgb(c.r, c.g, c.b),
                    TerminalStyleOrigin::new(true, style_origin.background_explicit()),
                )
            } else {
                (fg, style_origin)
            }
        } else {
            (fg, style_origin)
        };
        let style_origin = if leading_wide_spacer {
            style_origin.with_leading_wide_spacer()
        } else {
            style_origin
        };
        let mut snapshot_cell =
            TerminalCell::new(ch, fg, bg, attrs, style_origin.with_effects(cell.effects()));
        snapshot_cell.wide = !spacer && cell.flags.contains(Flags::WIDE_CHAR);
        if spacer {
            emit(snapshot_cell);
            continue;
        }
        let zerowidth = cell.zerowidth().unwrap_or_default();
        let hyperlink = cell.hyperlink();
        let underline_color = cell
            .underline_color()
            .map(|color| crate::palette::color_to_rgb(color, palette, overrides));
        if !zerowidth.is_empty() || hyperlink.is_some() || underline_color.is_some() {
            if let Some((previous_zerowidth, previous_hyperlink, previous_underline_color, extra)) =
                &previous_extra
                && previous_zerowidth == &zerowidth
                && previous_hyperlink == &hyperlink
                && previous_underline_color == &underline_color
            {
                snapshot_cell.set_shared_extra(Arc::clone(extra));
            } else {
                snapshot_cell.set_extra_with_underline_color(
                    zerowidth.iter().copied().collect(),
                    hyperlink.as_ref().map(|link| link.uri().to_owned()),
                    underline_color,
                );
                if let Some(link) = &hyperlink {
                    snapshot_cell.set_hyperlink_id(link.id());
                }
                previous_extra = Some((
                    zerowidth,
                    hyperlink,
                    underline_color,
                    snapshot_cell.extra().unwrap().clone(),
                ));
            }
        }
        if let Some(sized) = cell.sized()
            && !cell.flags.contains(Flags::HIDDEN)
        {
            snapshot_cell.set_sized(sized.clone());
        } else if let Some(glyph) = cell.raster()
            && !cell.flags.contains(Flags::HIDDEN)
        {
            snapshot_cell.set_sized(crate::SizedCell {
                raster: Some(glyph.clone()),
                stretch: false,
                text: Arc::from(ch.to_string()),
                x: 0,
                y: 0,
                cols: 1,
                scale: 1,
                numerator: 0,
                denominator: 0,
                horizontal: 0,
                vertical: 0,
            });
        }
        emit(snapshot_cell);
    }
    wrapped
}

pub fn blank_snapshot_row(
    size: TerminalSize,
    display_offset: usize,
    row: usize,
    blank: TerminalCell,
) -> TerminalRow {
    let mut snapshot_row = TerminalRow {
        line_id: 0,
        source_id: 0,
        absolute_line: row as i64 - display_offset as i64,
        wrapped: false,
        active_input: false,
        signature: 0,
        timestamp_signature: None,
        hints: Default::default(),
        cells: Arc::new(vec![blank; size.cols]),
    };
    snapshot_row.refresh_signature();
    snapshot_row
}

/// Builds an empty cell painted with the emulator's current default colors.
pub fn default_terminal_cell(palette: &TerminalPalette, overrides: &Colors) -> TerminalCell {
    let (fg, bg) = crate::palette::default_colors(palette, overrides);
    TerminalCell::new(
        ' ',
        fg,
        bg,
        TerminalAttrs::default(),
        TerminalStyleOrigin::default(),
    )
}

fn history_stamp<T: EventListener>(term: &Term<T>) -> (u64, u64, u64) {
    (
        term.history_identity(),
        term.history_switches(),
        term.grid().history_revision(),
    )
}

fn refresh_snapshot_metadata<T: EventListener>(
    snapshot: &mut TerminalSnapshot,
    term: &Term<T>,
    size: TerminalSize,
    graphics: &TerminalGraphicsState,
    palette: &TerminalPalette,
    display_offset: usize,
    previous: Option<&TerminalSnapshot>,
) {
    crate::logical_context::capture(term, snapshot, previous);
    let content = term.renderable_content();
    let cursor_row = (content.cursor.point.line.0 + display_offset as i32).max(0) as usize;
    let cursor_col = content.cursor.point.column.0;
    let active_input_rows = if cursor_row < snapshot.lines.len() && cursor_col < size.cols {
        active_input_row_range(&snapshot.lines, cursor_row)
    } else {
        0..0
    };
    let revisions = snapshot
        .lines
        .iter_mut()
        .enumerate()
        .map(|(index, row)| {
            row.set_active_input(active_input_rows.contains(&index));
            if row.source_id == 0 {
                0
            } else {
                term.grid()[Line(row.absolute_line as i32)].revision()
            }
        })
        .collect();
    snapshot.cursor_col = cursor_col;
    snapshot.cursor_row = cursor_row;
    snapshot.cursor_shape = content.cursor.shape.into();
    snapshot.images = graphics.view().visible_images_in(
        display_offset,
        snapshot.lines.len(),
        size.cols,
        term.visible_graphics_page(),
    );
    resolve_sixel_backgrounds(&mut snapshot.images, palette, term.colors());
    snapshot.row_reuse = Some(Arc::new(crate::snapshot::TerminalSnapshotRowReuse {
        grapheme_width: term
            .mode()
            .contains(oxideterm_terminal_engine::screen::TermMode::GRAPHEME_CLUSTER),
        reverse_video: term
            .mode()
            .contains(oxideterm_terminal_engine::screen::TermMode::REVERSE_VIDEO),
        history: history_stamp(term),
        prefix: term.grid().history_prefix_stamp(),
        history_len: term.grid().history_size(),
        palette: *palette,
        overrides: *term.colors(),
        revisions,
    }));
}

fn active_input_row_range(rows: &[TerminalRow], cursor_row: usize) -> std::ops::Range<usize> {
    let mut start = cursor_row;
    while start > 0 && rows.get(start - 1).is_some_and(|row| row.wrapped) {
        start -= 1;
    }

    let mut end = cursor_row + 1;
    while end < rows.len() && rows.get(end - 1).is_some_and(|row| row.wrapped) {
        end += 1;
    }
    start..end
}

#[cfg(test)]
mod tests;
