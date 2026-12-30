use crate::{
    CellCoord, DataGridAlign, DataGridCellKind, DataGridEvent, DataGridSnapshot,
    DataGridSortDirection, DataGridState, SelectionRange, extend_selection, model::single_line,
    selection::format_columns,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_editor::line_edit::{FieldEvent, LineField};
use oxideterm_gpui_ui::{
    TauriTableMetrics, icons::LucideIcon, scroll::Scrollbar, surface, tooltip,
    typography::tabular_nums_features, virtual_list::tauri_virtual_list,
};
use oxideterm_theme::ThemeTokens;
use std::{cell::OnceCell, collections::BTreeSet, ops::Range, sync::Arc};

const ROW_NUMBER_GUTTER_WIDTH: f32 = 48.0;
const RESIZE_HANDLE_WIDTH: f32 = 8.0;
const HEADER_TYPE_BADGE_MIN_COL_WIDTH: f32 = 116.0;
const HORIZONTAL_SCROLLBAR_HEIGHT: f32 = 10.0;
const HORIZONTAL_SCROLLBAR_THUMB_MIN_WIDTH: f32 = 36.0;
const FOOTER_HEIGHT: f32 = 28.0;

fn short_data_type(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed
        .split('(')
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_ascii_lowercase();
    let normalized = base.as_str();
    match normalized {
        "integer" | "int" | "int2" | "int4" | "int8" | "tinyint" | "smallint" | "mediumint"
        | "bigint" | "unsigned big int" | "signed" => "int".to_string(),
        "real" | "double" | "double precision" | "float" | "float4" | "float8" => {
            "float".to_string()
        }
        "numeric" | "decimal" => "dec".to_string(),
        "boolean" | "bool" => "bool".to_string(),
        "text" | "clob" | "mediumtext" | "longtext" | "tinytext" => "text".to_string(),
        "varchar" | "nvarchar" | "character varying" | "varying character" | "char"
        | "character" | "nchar" | "native character" => "varchar".to_string(),
        "blob" | "bytea" | "binary" | "varbinary" => "blob".to_string(),
        "json" | "jsonb" => "json".to_string(),
        "timestamp"
        | "timestamp with time zone"
        | "timestamp without time zone"
        | "timestamptz"
        | "datetime"
        | "time" => "time".to_string(),
        "date" => "date".to_string(),
        "uuid" => "uuid".to_string(),
        _ if normalized.contains("int") => "int".to_string(),
        _ if normalized.contains("char") || normalized.contains("clob") => "text".to_string(),
        _ if normalized.contains("time") => "time".to_string(),
        _ if normalized.contains("bool") => "bool".to_string(),
        _ if normalized.contains("json") => "json".to_string(),
        _ if normalized.contains("blob") || normalized.contains("bin") => "blob".to_string(),
        _ if normalized.contains("dec") || normalized.contains("num") => "dec".to_string(),
        _ if normalized.contains("floa")
            || normalized.contains("doub")
            || normalized.contains("real") =>
        {
            "float".to_string()
        }
        _ => normalized.to_string(),
    }
}

/// Host-supplied localized readouts; `selected` accepts a `{{count}}` placeholder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataGridLabels {
    pub counts: SharedString,
    pub selected: SharedString,
}

struct InlineCellEdit {
    coord: CellCoord,
    changed: bool,
    field: Entity<LineField>,
    _sub: Subscription,
    _blur: Subscription,
}

// The editor represents SQL NULL with an empty field. Opening and accepting
// it without typing must not create an empty string or an undo checkpoint.
fn edited_value(
    cell: &crate::DataGridCell,
    text: &str,
    as_null: bool,
    changed: bool,
) -> Option<Option<SharedString>> {
    if as_null {
        return (cell.kind != DataGridCellKind::Null).then_some(None);
    }
    (cell.raw.as_deref().unwrap_or_default() != text
        || (changed && cell.kind == DataGridCellKind::Null))
        .then(|| Some(text.to_owned().into()))
}

struct HeaderMeta {
    ty: Option<SharedString>,
    tooltip: Option<SharedString>,
    fk_tip: Option<SharedString>,
}

pub struct DataGridView {
    state: DataGridState,
    tokens: ThemeTokens,
    mono_font: SharedString,
    height: Option<f32>,
    labels: DataGridLabels,
    focus_handle: FocusHandle,
    hovered_divider: Option<usize>,
    thumb_drag: Option<(f32, f32)>,
    editing: Option<InlineCellEdit>,
    show_footer: bool,
    headers: Vec<OnceCell<HeaderMeta>>,
    drag_origin: Option<CellCoord>,
    drag_point: Option<Point<Pixels>>,
    drag_frame: bool,
    sorting: bool,
    host_copy: bool,
    context_menu: bool,
    history: bool,
    cells: std::cell::RefCell<std::collections::HashMap<(usize, usize), crate::DataGridCell>>,
    copying: Option<Task<()>>,
}

impl Focusable for DataGridView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<DataGridEvent> for DataGridView {}

impl DataGridView {
    pub fn new(
        snapshot: Arc<DataGridSnapshot>,
        tokens: ThemeTokens,
        mono_font: SharedString,
        height: Option<f32>,
        labels: DataGridLabels,
        cx: &mut Context<Self>,
    ) -> Self {
        let row_height = TauriTableMetrics::from_tokens(&tokens).row_min_height;
        Self {
            headers: (0..snapshot.columns.len())
                .map(|_| OnceCell::new())
                .collect(),
            drag_origin: None,
            drag_point: None,
            drag_frame: false,
            sorting: false,
            host_copy: false,
            context_menu: false,
            history: false,
            cells: Default::default(),
            copying: None,
            state: DataGridState::new(snapshot, row_height),
            tokens,
            mono_font,
            height,
            labels,
            focus_handle: cx.focus_handle(),
            hovered_divider: None,
            thumb_drag: None,
            editing: None,
            show_footer: true,
        }
    }

    pub fn with_footer(mut self, show: bool) -> Self {
        self.show_footer = show;
        self
    }

    /// The owner can resolve values omitted from this display snapshot.
    pub fn with_host_copy(mut self) -> Self {
        self.host_copy = true;
        self
    }

    pub fn with_context_menu(mut self) -> Self {
        self.context_menu = true;
        self
    }

    pub fn with_history(mut self) -> Self {
        self.history = true;
        self
    }

    /// Leave the committed page visible, but don't start an edit against rows
    /// that the host is about to reorder.
    pub fn begin_sort(&mut self) {
        self.sorting = true;
    }

    pub fn finish_sort(&mut self, applied: bool, cx: &mut Context<Self>) {
        self.sorting = false;
        if applied {
            self.clear_selection(cx);
            self.state.list_state.scroll_to(ListOffset::default());
        }
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self.state.selection = None;
        self.state.drag_selecting = false;
        self.drag_origin = None;
        cx.notify();
    }

    pub fn set_hidden_columns(&mut self, hidden: BTreeSet<SharedString>, cx: &mut Context<Self>) {
        if self.state.hidden_columns == hidden {
            return;
        }
        let previous = self.state.selection.map(|s| s.focus);
        if let Some(active) = &self.editing
            && self
                .state
                .snapshot
                .columns
                .get(active.coord.col)
                .is_some_and(|col| hidden.contains(&col.key))
        {
            self.editing = None;
        }
        self.copying = None;
        self.hovered_divider = None;
        self.thumb_drag = None;
        self.drag_origin = None;
        self.state.set_hidden_columns(hidden);
        let focus = self.state.selection.map(|s| s.focus);
        if previous != focus {
            if let Some(focus) = focus {
                self.publish_focus(previous, focus, cx);
            } else {
                cx.emit(DataGridEvent::SelectionCleared);
            }
        }
        cx.notify();
    }

    /// Only the pending values changed; retain measurements and unaffected cells.
    pub fn refresh_source(
        &mut self,
        source: Arc<dyn crate::DataGridSource>,
        changed: impl Fn(usize) -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(snapshot) = Arc::get_mut(&mut self.state.snapshot) else {
            return false;
        };
        if snapshot.source.is_none() || source.row_count() != snapshot.row_count() {
            return false;
        }
        if let Some(edit) = &self.editing
            && changed(edit.coord.row)
        {
            self.editing = None;
        }
        self.cells.get_mut().retain(|&(row, _), _| !changed(row));
        snapshot.source = Some(source);
        cx.notify();
        true
    }

    fn cached_cell(&self, row: usize, col: usize) -> Option<crate::DataGridCell> {
        let snapshot = &self.state.snapshot;
        if snapshot.source.is_none() {
            return snapshot.cell(row, col);
        }
        let mut cells = self.cells.borrow_mut();
        if let Some(cell) = cells.get(&(row, col)) {
            return Some(cell.clone());
        }
        let cell = snapshot.cell(row, col)?;
        cells.insert((row, col), cell.clone());
        Some(cell)
    }

    pub fn update_definition(
        &mut self,
        snapshot: Arc<DataGridSnapshot>,
        tokens: ThemeTokens,
        mono_font: SharedString,
        height: Option<f32>,
        labels: DataGridLabels,
        cx: &mut Context<Self>,
    ) {
        self.install_snapshot(snapshot, tokens, mono_font, height, labels, false, cx);
    }

    /// Reformat staged cells without changing the identity or order of rows.
    pub fn refresh_rows(
        &mut self,
        snapshot: Arc<DataGridSnapshot>,
        tokens: ThemeTokens,
        mono_font: SharedString,
        labels: DataGridLabels,
        cx: &mut Context<Self>,
    ) {
        self.install_snapshot(snapshot, tokens, mono_font, self.height, labels, true, cx);
    }

    fn install_snapshot(
        &mut self,
        snapshot: Arc<DataGridSnapshot>,
        tokens: ThemeTokens,
        mono_font: SharedString,
        height: Option<f32>,
        labels: DataGridLabels,
        same_rows: bool,
        cx: &mut Context<Self>,
    ) {
        if Arc::ptr_eq(&self.state.snapshot, &snapshot)
            && self.tokens == tokens
            && self.mono_font == mono_font
            && self.labels == labels
            && self.height == height
        {
            return;
        }
        if !Arc::ptr_eq(&self.state.snapshot, &snapshot) {
            self.editing = None;
            self.copying = None;
            self.drag_origin = None;
            self.cells.get_mut().clear();
            self.headers = (0..snapshot.columns.len())
                .map(|_| OnceCell::new())
                .collect();
            self.state.replace_snapshot(snapshot, same_rows);
        } else if let Some(edit) = &self.editing {
            edit.field.update(cx, |field, cx| {
                field.environment(tokens, String::new(), cx);
            });
        }
        self.state.finish_resize();
        self.state
            .set_row_height(TauriTableMetrics::from_tokens(&tokens).row_min_height);
        self.tokens = tokens;
        self.mono_font = mono_font;
        self.height = height;
        self.labels = labels;
        self.hovered_divider = None;
        self.thumb_drag = None;
        cx.notify();
    }

    pub fn start_editing_cell(
        &mut self,
        row: usize,
        col: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let coord = CellCoord { row, col };
        self.begin_inline_edit(coord, window, cx);
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn can_edit_cell(&self, row: usize, col: usize) -> bool {
        !self.sorting
            && !self.state.is_column_hidden(col)
            && self.state.snapshot.editable(row, col)
            && self
                .cached_cell(row, col)
                .is_some_and(|c| c.kind != DataGridCellKind::Binary)
    }

    fn begin_inline_edit(&mut self, coord: CellCoord, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_cell(coord.row, coord.col) {
            return;
        }
        let Some(cell) = self.cached_cell(coord.row, coord.col) else {
            return;
        };
        let initial = cell.raw.clone().unwrap_or_default();
        if self.state.selection.is_none_or(|s| s.focus != coord) {
            self.select(coord, false, cx);
        }
        self.state.list_state.scroll_to_reveal_item(coord.row);
        self.state.ensure_cell_visible_x(coord.col);
        let tokens = self.tokens;
        let field = cx.new(|cx| {
            let mut f = LineField::new(tokens, String::new(), true, cx).preserve_line_breaks();
            if !initial.is_empty() {
                f.reset(initial.as_ref(), true, cx);
            }
            f
        });
        let sub = cx.subscribe_in(
            &field,
            window,
            |this, source, event: &FieldEvent, window, cx| {
                let Some(edit) = this.editing.as_mut().filter(|e| &e.field == source) else {
                    return;
                };
                match event {
                    FieldEvent::Submit => this.commit_inline_edit(false, window, cx),
                    FieldEvent::Cancel => this.cancel_inline_edit(window, cx),
                    FieldEvent::Changed => edit.changed = true,
                }
            },
        );
        let field_focus = field.read(cx).focus_handle(cx);
        let id = field.entity_id();
        let blur = cx.on_blur(&field_focus, window, move |this, _, cx| {
            if this
                .editing
                .as_ref()
                .is_some_and(|edit| edit.field.entity_id() == id)
            {
                this.editing = None;
                cx.notify();
            }
        });
        window.focus(&field_focus, cx);
        self.editing = Some(InlineCellEdit {
            coord,
            changed: false,
            field,
            _sub: sub,
            _blur: blur,
        });
        cx.notify();
    }

    fn commit_inline_edit(&mut self, as_null: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.editing.take() else {
            return;
        };
        window.focus(&self.focus_handle, cx);
        cx.notify();
        if !self.state.snapshot.editable(edit.coord.row, edit.coord.col) {
            return;
        }
        let Some(cell) = self.cached_cell(edit.coord.row, edit.coord.col) else {
            return;
        };
        let Some(value) = edited_value(&cell, edit.field.read(cx).text(), as_null, edit.changed)
        else {
            return;
        };
        cx.emit(DataGridEvent::CellEdited {
            row: edit.coord.row,
            col: edit.coord.col,
            value,
        });
    }

    fn cancel_inline_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn gutter_width(&self) -> f32 {
        if self.state.snapshot.show_row_numbers {
            ROW_NUMBER_GUTTER_WIDTH
        } else {
            0.0
        }
    }

    fn select(&mut self, focus: CellCoord, extend: bool, cx: &mut Context<Self>) {
        let state = &mut self.state;
        let previous = state.selection;
        let single = SelectionRange {
            anchor: focus,
            focus,
        };
        state.selection = if extend {
            extend_selection(
                previous.unwrap_or(single),
                focus,
                state.snapshot.row_count(),
                state.snapshot.columns.len(),
            )
        } else {
            Some(single)
        };
        self.publish_focus(previous.map(|s| s.focus), focus, cx);
        cx.notify();
    }

    fn publish_focus(&self, previous: Option<CellCoord>, focus: CellCoord, cx: &mut Context<Self>) {
        if previous.is_none_or(|old| old.row != focus.row) {
            cx.emit(DataGridEvent::RowSelected {
                row: focus.row,
                key: self
                    .state
                    .snapshot
                    .row_keys
                    .get(focus.row)
                    .cloned()
                    .flatten(),
            });
        }
        cx.emit(DataGridEvent::CellSelected {
            row: focus.row,
            col: focus.col,
        });
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        self.copying = None;
        let Some(range) = self.state.selection else {
            return;
        };
        let (start, end) = range.normalized();
        let rows = start.row..=end.row;
        let columns = self.state.selected_columns(range);
        if columns.is_empty() {
            return;
        }
        let snapshot = &self.state.snapshot;
        if start.row == end.row
            && columns.len() == 1
            && let Some(cell) = self.cached_cell(start.row, columns[0])
            && (cell.kind != DataGridCellKind::Binary || !self.host_copy)
            && cell.copy_text().len() <= 64 * 1024
        {
            crate::GridCopyTicket::begin(cx);
            cx.write_to_clipboard(ClipboardItem::new_string(cell.copy_text().to_owned()));
            return;
        }
        let columns = columns.to_vec();
        if self.host_copy {
            cx.emit(DataGridEvent::CopyRequested { rows, columns });
            return;
        }
        let snapshot = snapshot.clone();
        let ticket = crate::GridCopyTicket::begin(cx);
        self.copying = Some(cx.spawn(async move |weak, cx| {
            let text = cx
                .background_executor()
                .spawn(async move { format_columns(&snapshot, rows, &columns) })
                .await;
            let _ = weak.update(cx, |_, cx| {
                if ticket.current(cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            });
        }));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorting || self.editing.is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.state.drag_selecting {
            if let (Some(origin), Some(range)) = (self.drag_origin, &mut self.state.selection) {
                range.focus = origin;
            }
            self.end_drag(cx);
            cx.stop_propagation();
            return;
        }
        let mods = event.keystroke.modifiers;
        let rows = self.state.snapshot.row_count();
        let cols = self.state.snapshot.columns.len();
        if mods.alt || rows == 0 || cols == 0 {
            return;
        }
        if mods.control || mods.platform {
            if matches!(key, "z" | "y") && !self.state.snapshot.columns.iter().any(|c| c.editable) {
                return;
            }
            match key {
                "a" => {
                    let previous = self.state.selection.map(|s| s.focus);
                    self.state.selection = self.state.select_all_visible();
                    if let Some(selection) = self.state.selection {
                        self.publish_focus(previous, selection.focus, cx);
                    }
                    cx.notify();
                }
                "c" => self.copy_selection(cx),
                "z" if self.history && mods.shift => cx.emit(DataGridEvent::RedoRequested),
                "z" if self.history => cx.emit(DataGridEvent::UndoRequested),
                "y" if self.history && mods.control => cx.emit(DataGridEvent::RedoRequested),
                _ => return,
            }
        } else {
            let visible = self.state.visible_columns();
            if visible.is_empty() {
                return;
            }
            let from = self.state.selection.map(|s| s.focus).unwrap_or(CellCoord {
                row: 0,
                col: visible[0],
            });
            if matches!(key, "enter" | "f2") && self.can_edit_cell(from.row, from.col) {
                self.begin_inline_edit(from, window, cx);
                cx.stop_propagation();
                return;
            }
            let page = (self.state.list_state.viewport_bounds().size.height
                / self.state.spec.row_height)
                .floor()
                .max(1.0) as isize;
            let first_visible = visible[0];
            let last_visible = *visible.last().unwrap();
            let (dy, dx) = match key {
                "up" | "arrowup" => (-1, 0),
                "down" | "arrowdown" => (1, 0),
                "left" | "arrowleft" => (0, -1),
                "right" | "arrowright" => (0, 1),
                "home" => (0, -(visible.len() as isize)),
                "end" => (0, visible.len() as isize),
                "pageup" | "page_up" => (-page, 0),
                "pagedown" | "page_down" => (page, 0),
                "tab" if mods.shift && from.col == first_visible && from.row > 0 => {
                    (-1, visible.len() as isize)
                }
                "tab" if mods.shift => (0, -1),
                "tab" if from.col == last_visible && from.row + 1 < rows => {
                    (1, -(visible.len() as isize))
                }
                "tab" => (0, 1),
                _ => return,
            };
            let Some(focus) = self.state.move_focus(from, dy, dx) else {
                return;
            };
            if key == "tab" && focus == from && self.state.selection.is_some() {
                if mods.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                if !self.focus_handle.is_focused(window) {
                    cx.stop_propagation();
                }
                return;
            }
            self.select(focus, mods.shift && key != "tab", cx);
            self.state.list_state.scroll_to_reveal_item(focus.row);
            self.state.ensure_cell_visible_x(focus.col);
        }
        cx.stop_propagation();
    }

    fn cell_at(&self, point: Point<Pixels>) -> Option<CellCoord> {
        let list = &self.state.list_state;
        let bounds = list.viewport_bounds();
        if !bounds.contains(&point) {
            return None;
        }
        let rel_x = f32::from(point.x - bounds.left()) - self.gutter_width();
        let col = self.state.hit_test(rel_x)?;
        let top = list.logical_scroll_top();
        let delta_rows =
            ((point.y - bounds.top() + top.offset_in_item) / self.state.spec.row_height).floor();
        if delta_rows < 0.0 {
            return None;
        }
        let row = top.item_ix + delta_rows as usize;
        (row < self.state.snapshot.row_count()).then_some(CellCoord { row, col })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorting {
            return;
        }
        if self.editing.is_some() {
            self.cancel_inline_edit(window, cx);
        }
        window.focus(&self.focus_handle, cx);
        if let Some(focus) = self.cell_at(event.position) {
            self.state.drag_selecting = true;
            self.drag_origin = Some(focus);
            self.drag_point = None;
            self.select(focus, event.modifiers.shift, cx);
            let CellCoord { row, col } = focus;
            if event.click_count == 2
                && let Some(cell) = self.cached_cell(row, col)
            {
                let column = &self.state.snapshot.columns[col];
                if self.can_edit_cell(row, col) {
                    self.state.drag_selecting = false;
                    self.drag_origin = None;
                    self.begin_inline_edit(focus, window, cx);
                } else {
                    cx.emit(DataGridEvent::CellActivated {
                        row,
                        col,
                        column_key: column.key.clone(),
                        cell: cell.clone(),
                    });
                }
            }
        }
        cx.stop_propagation();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.drag_point = None;
        let had_active_drag = self.state.active_resize.is_some()
            || self.thumb_drag.is_some()
            || self.state.drag_selecting;
        if let Some(origin) = self.drag_origin.take()
            && let Some(range) = self.state.selection
            && range.focus != origin
        {
            self.publish_focus(Some(origin), range.focus, cx);
        }
        self.state.finish_resize();
        self.state.drag_selecting = false;
        self.hovered_divider = None;
        self.thumb_drag = None;
        if had_active_drag {
            cx.notify();
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        let x = f32::from(event.position.x);
        if self.state.active_resize.is_some() {
            self.state.update_resize(x);
            cx.notify();
        } else if let Some((origin, scroll)) = self.thumb_drag {
            let (travel, _) = self.thumb_geometry();
            if travel > 0.0 {
                self.state
                    .set_scroll_x(scroll + (x - origin) * self.state.max_scroll_x() / travel);
                cx.notify();
            }
        } else if self.state.drag_selecting {
            self.drag_point = Some(event.position);
            self.track_drag(false, window, cx);
        }
    }

    fn schedule_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag_frame || !self.state.drag_selecting {
            return;
        }
        self.drag_frame = true;
        let owner = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = owner.update(cx, |grid, cx| {
                grid.drag_frame = false;
                if !grid.state.drag_selecting {
                    return;
                }
                if !window.is_window_active() || !grid.focus_handle.is_focused(window) {
                    grid.end_drag(cx);
                    return;
                }
                grid.track_drag(true, window, cx);
            });
        });
    }

    fn track_drag(&mut self, advance: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(pointer), Some(origin)) = (self.drag_point, self.drag_origin) else {
            return;
        };
        let list = &self.state.list_state;
        let bounds = list.viewport_bounds();
        let left = f32::from(bounds.left()) + self.gutter_width();
        let top = f32::from(bounds.top());
        let width = f32::from(bounds.right()) - left;
        let height = f32::from(bounds.size.height);
        if width < 1. || height < 1. {
            return;
        }
        let x = f32::from(pointer.x) - left;
        let y = f32::from(pointer.y) - top;
        let focus = self.state.selection.map_or(origin, |s| s.focus);
        // Entering a narrow edge band accelerates only along axes the user
        // actually extended. A stationary click in the last row never scrolls.
        let speed = |pos: f32, extent: f32, extended: bool| {
            let edge = if extended {
                12_f32.min(extent / 4.)
            } else {
                0.
            };
            ((pos - edge).min(0.) + (pos - extent + edge).max(0.)).clamp(-60., 60.) * 0.5
        };
        let sx = self.state.scroll_x;
        let sy = -f32::from(list.scroll_px_offset_for_scrollbar().y);
        let dx = (sx + speed(x, width, focus.col != origin.col))
            .clamp(0., self.state.max_scroll_x())
            - sx;
        let dy = (sy + speed(y, height, focus.row != origin.row))
            .clamp(0., f32::from(list.max_offset_for_scrollbar().y).max(0.))
            - sy;
        if dx.abs() > 0.01 || dy.abs() > 0.01 {
            if advance {
                list.scroll_by(px(dy));
                self.state.scroll_x_by(dx);
                cx.notify();
            }
            self.schedule_drag(window, cx);
        }
        let end_x = width.min(self.state.total_content_width() - self.state.scroll_x);
        let end_y = height.min(
            self.state.snapshot.row_count() as f32 * f32::from(self.state.spec.row_height)
                + f32::from(self.state.list_state.scroll_px_offset_for_scrollbar().y),
        );
        if end_x < 1. || end_y < 1. {
            return;
        }
        let target = point(
            px(left + x.clamp(0., end_x - 0.5)),
            px(top + y.clamp(0., end_y - 0.5)),
        );
        if let Some(coord) = self.cell_at(target)
            && let Some(range) = &mut self.state.selection
            && range.focus != coord
        {
            range.focus = coord;
            cx.notify();
        }
    }

    fn pan(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta_for_viewport(
            self.state.spec.row_height,
            self.state.list_state.viewport_bounds().size,
        );
        let shift_vertical = event.modifiers.shift && delta.y != px(0.0);
        let amount = if shift_vertical { delta.y } else { delta.x };
        if amount != px(0.0) && self.state.max_scroll_x() > 0.0 {
            self.state.scroll_x_by(-f32::from(amount));
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn thumb_geometry(&self) -> (f32, f32) {
        let width = self.state.viewport_width;
        let total = self.state.total_content_width().max(1.0);
        let length = (width * width / total)
            .max(HORIZONTAL_SCROLLBAR_THUMB_MIN_WIDTH)
            .min(width);
        ((width - length).max(0.0), length)
    }

    fn horizontal_scrollbar(&self, cx: &Context<Self>) -> Div {
        let (travel, length) = self.thumb_geometry();
        let max_scroll = self.state.max_scroll_x().max(1.0);
        let start = travel * (self.state.scroll_x / max_scroll);
        let ui = self.tokens.ui;
        let dragging = self.thumb_drag.is_some();
        let track_bg = surface::color_with_alpha(ui.text, if ui.is_light() { 0x06 } else { 0x08 });
        let thumb_idle =
            surface::color_with_alpha(ui.text, if ui.is_light() { 0x38 } else { 0x42 });
        let thumb_hover =
            surface::color_with_alpha(ui.text, if ui.is_light() { 0x5c } else { 0x6b });
        let thumb_active =
            surface::color_with_alpha(ui.text, if ui.is_light() { 0x73 } else { 0x85 });

        div()
            .w_full()
            .flex()
            .flex_none()
            .h(px(HORIZONTAL_SCROLLBAR_HEIGHT))
            .border_t_1()
            .border_color(surface::hairline_divider_color(&self.tokens, false))
            .bg(track_bg)
            .when(self.state.snapshot.show_row_numbers, |bar| {
                bar.child(
                    div()
                        .w(px(ROW_NUMBER_GUTTER_WIDTH))
                        .flex_none()
                        .h_full()
                        .border_r_1()
                        .border_color(surface::hairline_divider_color(&self.tokens, false)),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            let bounds = this.state.list_state.viewport_bounds();
                            let rel_x =
                                f32::from(event.position.x - bounds.left()) - this.gutter_width();
                            let (travel, length) = this.thumb_geometry();
                            if travel > 0.0 {
                                let target_start = (rel_x - length * 0.5).clamp(0.0, travel);
                                this.state.set_scroll_x(
                                    target_start / travel * this.state.max_scroll_x(),
                                );
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(start))
                            .top(px(2.0))
                            .bottom(px(2.0))
                            .w(px(length))
                            .rounded_full()
                            .bg(if dragging { thumb_active } else { thumb_idle })
                            .hover(move |style| style.bg(thumb_hover))
                            .cursor(if dragging {
                                CursorStyle::ClosedHand
                            } else {
                                CursorStyle::OpenHand
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                    window.focus(&this.focus_handle, cx);
                                    this.thumb_drag =
                                        Some((f32::from(event.position.x), this.state.scroll_x));
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    ),
            )
    }

    fn toggle_sort(&mut self, col: usize, cx: &mut Context<Self>) {
        let Some(column) = self.state.snapshot.columns.get(col) else {
            return;
        };
        if self.sorting || self.state.active_resize.is_some() || !column.sortable {
            return;
        }
        let next = self.state.sort_request(&column.key);
        cx.emit(DataGridEvent::SortChanged(next));
    }

    fn header_cell(&self, col: usize, cx: &Context<Self>) -> Div {
        let column = &self.state.snapshot.columns[col];
        let ui = self.tokens.ui;
        let sort_dir = self
            .state
            .sort
            .as_ref()
            .filter(|s| s.column == column.key)
            .map(|s| s.direction);
        let sort_icon = sort_dir.map(|dir| match dir {
            DataGridSortDirection::Asc => LucideIcon::ArrowUp,
            DataGridSortDirection::Desc => LucideIcon::ArrowDown,
        });
        let is_selected_col = self.state.selection.is_some_and(|range| {
            let (start, end) = range.normalized();
            (start.col..=end.col).contains(&col)
        });
        let hover_bg = surface::control_soft_hover_color(&self.tokens);
        let divider = surface::hairline_divider_color(&self.tokens, false);

        let header_bg = if sort_dir.is_some() {
            Some(surface::color_with_alpha(
                ui.accent,
                if ui.is_light() { 0x10 } else { 0x14 },
            ))
        } else if is_selected_col {
            Some(surface::color_with_alpha(
                ui.accent,
                if ui.is_light() { 0x09 } else { 0x0c },
            ))
        } else {
            None
        };

        let label_color = if sort_dir.is_some() || is_selected_col {
            rgb(ui.text_heading)
        } else {
            rgb(ui.text_secondary)
        };

        let col_width = self.state.column_widths[col];
        let show_type_badge = col_width >= HEADER_TYPE_BADGE_MIN_COL_WIDTH;
        let has_fk = column.is_foreign_key || column.fk_target.is_some();
        let show_unique_tag = column.is_unique && !column.is_primary_key && !has_fk;
        let meta = self.headers[col].get_or_init(|| {
            let short_type = column
                .data_type
                .as_deref()
                .map(short_data_type)
                .filter(|ty| !ty.is_empty());
            let header_tooltip = {
                let mut meta = Vec::new();
                if let Some(ty) = column
                    .data_type
                    .as_deref()
                    .map(str::trim)
                    .filter(|ty| !ty.is_empty())
                {
                    meta.push(ty.to_owned());
                }
                if column.is_primary_key {
                    meta.push("PK".to_owned());
                }
                if let Some(fk) = column
                    .fk_display
                    .as_deref()
                    .or(column.fk_target.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    meta.push(format!("FK → {fk}"));
                } else if has_fk {
                    meta.push("FK".to_owned());
                }
                if column.is_unique && !column.is_primary_key {
                    meta.push("UNIQUE".to_owned());
                }
                if column.not_null {
                    meta.push("NOT NULL".to_owned());
                }
                (!meta.is_empty()).then(|| format!("{} · {}", column.label, meta.join(" · ")))
            };
            HeaderMeta {
                ty: short_type.map(Into::into),
                tooltip: header_tooltip.map(Into::into),
                fk_tip: column.fk_target.as_ref().map(|t| format!("→ {t}").into()),
            }
        });
        let short_type = meta.ty.clone();
        let header_tooltip = meta.tooltip.clone();
        let tooltip_tokens = self.tokens;

        let title_group = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(4.0))
            .when(column.align == DataGridAlign::Left, |el| el.flex_1())
            .when(column.is_primary_key, |el| {
                el.child(
                    svg()
                        .path(LucideIcon::KeyRound.path())
                        .size(px(11.0))
                        .flex_none()
                        .text_color(rgb(ui.warning)),
                )
            })
            .when(has_fk, |el| {
                el.child(
                    svg()
                        .path(LucideIcon::Link2.path())
                        .size(px(11.0))
                        .flex_none()
                        .text_color(rgb(ui.accent)),
                )
            })
            .when(show_unique_tag, |el| {
                el.child(
                    div()
                        .flex_none()
                        .px(px(3.0))
                        .rounded(px(2.5))
                        .bg(surface::color_with_alpha(
                            ui.accent,
                            if ui.is_light() { 0x12 } else { 0x1c },
                        ))
                        .font_family(self.mono_font.clone())
                        .text_size(px(8.5))
                        .line_height(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(ui.accent))
                        .child("UQ"),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(label_color)
                    .child(column.label.clone()),
            )
            .when(show_type_badge, |el| {
                el.when_some(short_type, |el, ty| {
                    el.child(
                        div()
                            .flex_none()
                            .h(px(15.0))
                            .max_w(px(52.0))
                            .px(px(4.0))
                            .rounded(px(3.0))
                            .bg(surface::color_with_alpha(
                                ui.text_muted,
                                if ui.is_light() { 0x12 } else { 0x18 },
                            ))
                            .flex()
                            .items_center()
                            .font_family(self.mono_font.clone())
                            .text_size(px(9.5))
                            .line_height(px(12.0))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(surface::color_with_alpha(ui.text_muted, 0xc8))
                            .child(div().min_w_0().truncate().child(ty)),
                    )
                })
            });

        let label_area = div()
            .id(("datagrid-header-label", col))
            .flex()
            .items_center()
            .min_w_0()
            .flex_1()
            .h_full()
            .gap(px(5.0))
            .pl(px(10.0))
            .pr(px(2.0))
            .when(column.align == DataGridAlign::Right, |el| el.justify_end())
            .when(column.align == DataGridAlign::Center, |el| {
                el.justify_center()
            })
            .when_some(header_tooltip, |el, tip| {
                el.tooltip(move |_, cx| {
                    tooltip::tooltip_view(tooltip_tokens, tip.to_string(), None, cx)
                })
            })
            .when(self.context_menu, |el| {
                el.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        cx.emit(DataGridEvent::HeaderContextMenu {
                            col,
                            position: event.position,
                        });
                        cx.stop_propagation();
                    }),
                )
            })
            .when(column.sortable, |el| {
                el.cursor_pointer()
                    .hover(move |style| style.text_color(rgb(ui.text_heading)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            this.toggle_sort(col, cx);
                            cx.stop_propagation();
                        }),
                    )
            })
            .child(title_group)
            .when_some(sort_icon, |el, icon| {
                el.child(
                    svg()
                        .path(icon.path())
                        .size(px(12.0))
                        .flex_none()
                        .text_color(rgb(ui.accent)),
                )
            });

        // The hit area stays wide; the viewport paints the actual guide.
        let resize_handle = div()
            .id(("datagrid-resize-handle", col))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if this.state.active_resize.is_some() {
                    return;
                }
                if *hovered {
                    this.hovered_divider = Some(col);
                } else if this.hovered_divider == Some(col) {
                    this.hovered_divider = None;
                } else {
                    return;
                }
                cx.notify();
            }))
            .w(px(RESIZE_HANDLE_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .justify_end()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if this.editing.is_none() {
                        window.focus(&this.focus_handle, cx);
                    }
                    this.hovered_divider = None;
                    if event.click_count == 2 {
                        this.state.finish_resize();
                        this.state.reset_column_width(col);
                    } else {
                        this.state.begin_resize(col, f32::from(event.position.x));
                    }
                    window.prevent_default();
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(div().h_full().w(px(1.)).bg(divider));

        div()
            .flex()
            .flex_none()
            .h_full()
            .w(px(self.state.column_widths[col]))
            .when_some(header_bg, |cell, bg| cell.bg(bg))
            // Hover covers the resize hit zone too; sorting still belongs only to the label.
            .when(column.sortable, |cell| {
                cell.hover(move |style| style.bg(hover_bg))
            })
            .child(label_area)
            .child(resize_handle)
    }

    fn cell(&self, row: usize, col: usize, cx: &Context<Self>) -> AnyElement {
        use DataGridCellKind::*;
        let ui = self.tokens.ui;
        let state = &self.state;
        let column = &state.snapshot.columns[col];
        let cell = self.cached_cell(row, col);
        let cell = cell.as_ref();
        let kind = cell.map_or(Null, |c| c.kind);
        let text = cell.map_or_else(|| SharedString::from("NULL"), |c| c.display.clone());
        let col_align = column.align;
        let divider = surface::hairline_divider_color(&self.tokens, false);
        let selected = state.selection.is_some_and(|s| s.contains(row, col));
        let active = state
            .selection
            .is_some_and(|s| s.focus == CellCoord { row, col });
        let selected_bg =
            surface::color_with_alpha(ui.accent, if ui.is_light() { 0x1a } else { 0x24 });

        if let Some(edit) = &self.editing
            && edit.coord == (CellCoord { row, col })
        {
            return div()
                .relative()
                .flex()
                .items_center()
                .flex_none()
                .h_full()
                .w(px(state.column_widths[col]))
                .pl(px(6.0))
                .pr(px(4.0))
                .gap(px(4.0))
                .overflow_hidden()
                .border_r_1()
                .border_b_1()
                .border_color(divider)
                .bg(rgb(ui.bg_elevated))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().flex_1().min_w_0().h_full().child(edit.field.clone()))
                .child(
                    div()
                        .id(("datagrid-inline-null", (row as u64) << 16 | col as u64))
                        .flex_none()
                        .h(px(18.0))
                        .px(px(5.0))
                        .rounded(px(3.0))
                        .bg(surface::color_with_alpha(
                            ui.warning,
                            if ui.is_light() { 0x18 } else { 0x22 },
                        ))
                        .hover(move |s| {
                            s.bg(surface::color_with_alpha(
                                ui.warning,
                                if ui.is_light() { 0x2a } else { 0x36 },
                            ))
                        })
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .font_family(self.mono_font.clone())
                        .text_size(px(9.5))
                        .line_height(px(12.0))
                        .text_color(rgb(ui.warning))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.commit_inline_edit(true, window, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child("NULL"),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(rgb(ui.accent)),
                )
                .into_any_element();
        }

        let content: AnyElement = match kind {
            Null => div()
                .flex()
                .items_center()
                .w_full()
                .when(col_align == DataGridAlign::Right, |el| el.justify_end())
                .when(col_align == DataGridAlign::Center, |el| el.justify_center())
                .child(
                    div()
                        .h(px(18.0))
                        .flex()
                        .items_center()
                        .px(px(5.0))
                        .rounded(px(4.0))
                        .bg(surface::color_with_alpha(
                            ui.text_muted,
                            if ui.is_light() { 0x18 } else { 0x1e },
                        ))
                        .font_family(self.mono_font.clone())
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .italic()
                        .text_color(rgb(ui.text_muted))
                        .child(text),
                )
                .into_any_element(),
            Binary => div()
                .flex()
                .items_center()
                .w_full()
                .min_w_0()
                .when(col_align == DataGridAlign::Right, |el| el.justify_end())
                .when(col_align == DataGridAlign::Center, |el| el.justify_center())
                .child(
                    div()
                        .h(px(18.0))
                        .max_w_full()
                        .flex()
                        .items_center()
                        .px(px(5.0))
                        .rounded(px(4.0))
                        .bg(surface::color_with_alpha(
                            ui.info,
                            if ui.is_light() { 0x14 } else { 0x1c },
                        ))
                        .font_family(self.mono_font.clone())
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .text_color(rgb(ui.info))
                        .child(div().min_w_0().truncate().child(text)),
                )
                .into_any_element(),
            Bool => {
                let is_true = text.as_ref() == "true";
                let mut el = div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .font_family(self.mono_font.clone())
                    .text_color(rgb(if is_true { ui.success } else { ui.text_muted }))
                    .child(text);
                el = match col_align {
                    DataGridAlign::Left => el,
                    DataGridAlign::Center => el.text_center(),
                    DataGridAlign::Right => el.text_right(),
                };
                el.into_any_element()
            }
            Int | Float | Decimal | Timestamp | Json => {
                let color = match kind {
                    Timestamp | Json => ui.text_secondary,
                    _ => ui.text,
                };
                let mut el = div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .font_family(self.mono_font.clone())
                    .font_features(tabular_nums_features())
                    .text_color(rgb(color))
                    .child(text);
                el = match col_align {
                    DataGridAlign::Left => el,
                    DataGridAlign::Center => el.text_center(),
                    DataGridAlign::Right => el.text_right(),
                };
                el.into_any_element()
            }
            Text => {
                let mut el = div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(ui.text))
                    .child(text);
                el = match col_align {
                    DataGridAlign::Left => el,
                    DataGridAlign::Center => el.text_center(),
                    DataGridAlign::Right => el.text_right(),
                };
                el.into_any_element()
            }
        };

        let fk_jump = self.headers[col]
            .get()
            .and_then(|h| h.fk_tip.clone())
            .filter(|_| kind != Null)
            .and_then(|tip| {
                let cell_clone = cell?.clone();
                let column_key = column.key.clone();

                let tooltip_tokens = self.tokens;
                let fk_hover =
                    surface::color_with_alpha(ui.accent, if ui.is_light() { 0x1e } else { 0x2b });
                Some(
                    div()
                        .id(("datagrid-fk-jump", (row as u64) << 16 | col as u64))
                        .flex_none()
                        .size(px(18.0))
                        .rounded(px(3.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .bg(surface::color_with_alpha(
                            ui.accent,
                            if ui.is_light() { 0x10 } else { 0x16 },
                        ))
                        .hover(move |s| s.bg(fk_hover))
                        .tooltip(move |_, cx| {
                            tooltip::tooltip_view(tooltip_tokens, tip.to_string(), None, cx)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(DataGridEvent::ForeignKeyJump {
                                    row,
                                    col,
                                    column_key: column_key.clone(),
                                    cell: cell_clone.clone(),
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            svg()
                                .path(LucideIcon::ExternalLink.path())
                                .size(px(10.5))
                                .text_color(rgb(ui.accent)),
                        ),
                )
            });

        div()
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .h_full()
            .w(px(state.column_widths[col]))
            .px(px(10.0))
            .gap(px(4.0))
            .overflow_hidden()
            .border_r_1()
            .border_b_1()
            .border_color(divider)
            .when(selected, |el| el.bg(selected_bg))
            .when(self.context_menu, |el| {
                el.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        if !selected {
                            this.select(CellCoord { row, col }, false, cx);
                        }
                        cx.emit(DataGridEvent::CellContextMenu {
                            row,
                            col,
                            position: event.position,
                        });
                        cx.stop_propagation();
                    }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(content),
            )
            .when_some(fk_jump, |el, btn| el.child(btn))
            // Paint the active focus ring as an inset overlay so cell text never
            // shifts by 1px when moving the selection cursor across cells.
            .when(active, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_1()
                        .border_color(rgb(ui.accent)),
                )
            })
            .into_any_element()
    }

    // Both header and body strips skip the exact same off-screen columns while
    // keeping the row-number gutter pinned at the left edge.
    fn strip(&self, row: Option<usize>, visible: Range<usize>, x: f32, cx: &Context<Self>) -> Div {
        let ui = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let metrics = TauriTableMetrics::from_tokens(&self.tokens);
        let divider = surface::hairline_divider_color(&self.tokens, false);
        let header_bg = if modern {
            surface::control_soft_fill_color(&self.tokens)
        } else {
            rgb(ui.bg_sunken).into()
        };
        let gutter_bg = if modern {
            surface::color_with_alpha(ui.text, if ui.is_light() { 0x05 } else { 0x07 })
        } else {
            rgb(ui.bg_sunken).into()
        };
        let row_is_selected = row.is_some_and(|r| {
            self.state.selection.is_some_and(|range| {
                let (start, end) = range.normalized();
                (start.row..=end.row).contains(&r)
            })
        });
        let zebra_bg = row
            .filter(|r| r % 2 == 1)
            .map(|_| surface::color_with_alpha(ui.text, if ui.is_light() { 0x04 } else { 0x05 }));
        let row_hover_bg =
            surface::color_with_alpha(ui.text, if ui.is_light() { 0x07 } else { 0x09 });

        let mut strip = div().absolute().left(px(x)).top_0().h_full().flex();
        for &col in &self.state.visible_columns()[visible] {
            strip = strip.child(match row {
                Some(row) => self.cell(row, col, cx),
                None => self.header_cell(col, cx).into_any_element(),
            });
        }

        let gutter = self.state.snapshot.show_row_numbers.then(|| {
            let gutter_cell_bg = if row.is_none() {
                header_bg
            } else if row_is_selected {
                surface::color_with_alpha(ui.accent, if ui.is_light() { 0x12 } else { 0x18 })
            } else {
                gutter_bg
            };
            div()
                .flex()
                .items_center()
                .justify_end()
                .pr(px(10.0))
                .flex_none()
                .h_full()
                .w(px(ROW_NUMBER_GUTTER_WIDTH))
                .bg(gutter_cell_bg)
                .border_r_1()
                .when(row.is_some(), |el| el.border_b_1())
                .border_color(divider)
                .text_size(px(11.0))
                .font_family(self.mono_font.clone())
                .font_features(tabular_nums_features())
                .text_color(if row_is_selected {
                    rgb(ui.accent)
                } else {
                    surface::color_with_alpha(ui.text_muted, 0xc8).into()
                })
                .child(row.map_or_else(|| "#".to_owned(), |i| (i + 1).to_string()))
        });

        let mut line = div()
            .flex()
            .w_full()
            .flex_none()
            .overflow_hidden()
            .children(gutter)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(strip),
            );

        if row.is_none() {
            line = line
                .h(px(metrics.header_min_height))
                .bg(header_bg)
                .border_b_1()
                .border_color(surface::chrome_seam_color(&self.tokens, false))
                .font_weight(if modern {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                });
        } else {
            line = line
                .h(self.state.spec.row_height)
                .when_some(zebra_bg, |el, bg| el.bg(bg))
                .hover(move |style| style.bg(row_hover_bg))
                // Consume Shift+wheel before the vertical virtual list swallows it.
                .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                    if event.modifiers.shift {
                        this.pan(event, cx);
                    }
                }));
        }
        line
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let ui = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let footer_bg = if modern {
            surface::control_soft_fill_color(&self.tokens)
        } else {
            rgb(ui.bg_sunken).into()
        };
        let copy_hover = surface::control_soft_hover_color(&self.tokens);

        div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(FOOTER_HEIGHT))
            .overflow_hidden()
            .px(px(10.0))
            .gap(px(10.0))
            .border_t_1()
            .border_color(surface::hairline_divider_color(&self.tokens, false))
            .bg(footer_bg)
            .text_size(px(11.0))
            .text_color(rgb(ui.text_muted))
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .child(self.labels.counts.clone()),
            )
            .when_some(self.state.selection, |line, range| {
                let CellCoord { row, col } = range.focus;
                let rows = range.dimensions().0;
                let cols = self.state.selected_columns(range).len();
                let summary = if rows == 1 && cols == 1 {
                    format!("R{} · C{}", row + 1, col + 1)
                } else {
                    self.labels
                        .selected
                        .replace("{{count}}", &format!("{rows}×{cols}"))
                };
                let cell = self.cached_cell(row, col);
                let cell = cell.as_ref();
                let kind_label = cell.map(|c| match c.kind {
                    DataGridCellKind::Null => "null",
                    DataGridCellKind::Bool => "bool",
                    DataGridCellKind::Int => "int",
                    DataGridCellKind::Float => "float",
                    DataGridCellKind::Decimal => "decimal",
                    DataGridCellKind::Text => "text",
                    DataGridCellKind::Json => "json",
                    DataGridCellKind::Binary => "blob",
                    DataGridCellKind::Timestamp => "time",
                });
                let preview = cell
                    .and_then(|c| c.raw.as_ref())
                    .map(|raw| single_line(raw, 2048))
                    .unwrap_or_else(|| cell.map_or_else(|| "NULL".into(), |c| c.display.clone()));
                let is_null = cell.is_none_or(|c| c.kind == DataGridCellKind::Null);

                line.child(
                    div()
                        .flex_none()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(surface::color_with_alpha(
                            ui.accent,
                            if ui.is_light() { 0x16 } else { 0x20 },
                        ))
                        .font_family(self.mono_font.clone())
                        .text_size(px(10.5))
                        .text_color(rgb(ui.accent))
                        .whitespace_nowrap()
                        .child(summary),
                )
                .when_some(kind_label, |el, label| {
                    el.child(
                        div()
                            .flex_none()
                            .font_family(self.mono_font.clone())
                            .text_size(px(10.5))
                            .text_color(surface::color_with_alpha(ui.text_muted, 0xb8))
                            .child(label),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(self.mono_font.clone())
                        .when(is_null, |el| el.italic().text_color(rgb(ui.text_muted)))
                        .when(!is_null, |el| el.text_color(rgb(ui.text)))
                        .child(preview),
                )
                .child(
                    div()
                        .id("datagrid-copy-selection")
                        .flex_none()
                        .w(px(22.0))
                        .h(px(20.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |style| style.bg(copy_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus_handle, cx);
                                this.copy_selection(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            svg()
                                .path(LucideIcon::Copy.path())
                                .size(px(12.0))
                                .text_color(rgb(ui.text_muted)),
                        ),
                )
            })
    }

    fn paint_resize_guide(&self, col: usize, bounds: Bounds<Pixels>, window: &mut Window) {
        let state = &self.state;
        let Some(offset) = state.column_x_offset(col) else {
            return;
        };
        let dragging = state.active_resize.is_some();
        let viewport_left = bounds.left() + px(self.gutter_width());
        let left = viewport_left + px(offset - state.scroll_x);
        let right = left + px(state.column_widths[col]);
        let start = left.max(viewport_left);
        let end = right.min(bounds.right());
        if end <= start {
            return;
        }

        let ui = self.tokens.ui;
        if dragging {
            let tint =
                surface::color_with_alpha(ui.accent, if ui.is_light() { 0x09 } else { 0x0c });
            let list = &state.list_state;
            let top = list.logical_scroll_top();
            let row_y = |row: usize| {
                list.viewport_bounds().top() - top.offset_in_item
                    + state.spec.row_height * (row as f32 - top.item_ix as f32)
            };

            // At most two holes, regardless of how many virtual rows are selected.
            let selection = state.selection.and_then(|range| {
                let (a, b) = range.normalized();
                (a.col..=b.col).contains(&col).then_some((a.row, b.row))
            });
            let editor = self
                .editing
                .as_ref()
                .filter(|edit| edit.coord.col == col)
                .map(|edit| (edit.coord.row, edit.coord.row));
            let mut holes = [selection, editor];
            holes.sort_unstable();
            let mut y = bounds.top();
            for (first, last) in holes.into_iter().flatten() {
                let until = row_y(first).min(bounds.bottom());
                if until > y {
                    window.paint_quad(fill(
                        Bounds::from_corners(point(start, y), point(end, until)),
                        tint,
                    ));
                }
                y = y.max(row_y(last + 1));
            }
            if y < bounds.bottom() {
                window.paint_quad(fill(
                    Bounds::from_corners(point(start, y), point(end, bounds.bottom())),
                    tint,
                ));
            }
        }

        let thickness = px(if dragging { 2. } else { 1. });
        let line_left = (right - thickness).max(start);
        if end > line_left {
            let color = surface::color_with_alpha(ui.accent, if dragging { 0xff } else { 0x99 });
            window.paint_quad(fill(
                Bounds::from_corners(point(line_left, bounds.top()), point(end, bounds.bottom())),
                color,
            ));
        }
    }

    fn viewport_probe(&self, scrollbar: bool, cx: &Context<Self>) -> impl IntoElement {
        let bottom = if scrollbar {
            HORIZONTAL_SCROLLBAR_HEIGHT
        } else {
            0.
        } + if self.show_footer { FOOTER_HEIGHT } else { 0. };
        let guide = self
            .state
            .active_resize
            .as_ref()
            .map(|drag| drag.col)
            .or(self.hovered_divider);
        let owner = cx.weak_entity();
        let gutter = self.gutter_width();
        let width = self.state.viewport_width;
        let dragging = self.state.active_resize.is_some()
            || self.thumb_drag.is_some()
            || self.state.drag_selecting;
        let on_move = cx.listener(Self::drag);
        let on_wheel = cx.listener(|this, event: &ScrollEvent, window, cx| {
            if this.state.drag_selecting {
                this.drag_point = Some(event.position);
                this.schedule_drag(window, cx);
            }
        });
        let on_up = cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx));

        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if let Some(col) = guide
                    && let Some(grid) = owner.upgrade()
                {
                    grid.read(cx).paint_resize_guide(col, bounds, window);
                }
                let measured = (f32::from(bounds.size.width) - gutter).max(0.0);
                if (measured - width).abs() > 0.5 {
                    window.on_next_frame(move |_, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.state.viewport_width = measured;
                            this.state.set_scroll_x(this.state.scroll_x);
                            cx.notify();
                        });
                    });
                }
                if dragging {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            on_move(event, window, cx);
                        }
                    });
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            on_wheel(event, window, cx);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            on_up(event, window, cx);
                        }
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(px(bottom))
    }
}

impl Render for DataGridView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let ui = tokens.ui;
        let modern = tokens.is_modern_shell();
        let state = &self.state;
        let width = if state.viewport_width > 0. {
            state.viewport_width
        } else {
            f32::from(window.viewport_size().width)
        };
        let (visible, x) = state.viewport_columns(width);
        // Bound formatted data to the viewport and a small vertical overscan.
        if !self.cells.get_mut().is_empty() {
            let top = state.list_state.logical_scroll_top().item_ix;
            let count = (state.list_state.viewport_bounds().size.height / state.spec.row_height)
                .ceil() as usize;
            let rows = top.saturating_sub(4)..top + count + 5;
            let cols = &state.visible_columns()[visible.clone()];
            self.cells
                .get_mut()
                .retain(|&(r, c), _| rows.contains(&r) && cols.binary_search(&c).is_ok());
        }
        let header = self.strip(None, visible.clone(), x, cx);

        let body = if state.snapshot.row_count() == 0 {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .size_full()
                .px(px(16.0))
                .text_color(rgb(ui.text_muted))
                .child(
                    svg()
                        .path(LucideIcon::Table.path())
                        .size(px(20.0))
                        .text_color(surface::color_with_alpha(ui.text_muted, 0x99)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(state.snapshot.empty_label.clone()),
                )
        } else {
            let view = cx.weak_entity();
            let list =
                tauri_virtual_list(state.list_state.clone(), state.spec, move |row, _, cx| {
                    view.update(cx, |this, cx| this.strip(Some(row), visible.clone(), x, cx))
                        .unwrap_or_else(|_| div())
                });
            div()
                .relative()
                .size_full()
                .child(list)
                .child(Scrollbar::for_list(&state.list_state))
        };

        let scrollbar = state.viewport_width > 0.0 && state.max_scroll_x() > 0.0;
        let embedded = self.height.is_some();
        let radius = if embedded { tokens.radii.sm } else { 0.0 };
        let surface_bg = if embedded {
            if modern { ui.bg_card } else { ui.bg_panel }
        } else {
            ui.bg
        };

        div()
            .id("data-grid")
            .track_focus(&self.focus_handle)
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .map(|el| {
                if let Some(height) = self.height {
                    el.h(px(height.clamp(96.0, 1600.0)))
                } else {
                    el.flex_1().h_full().min_h_0()
                }
            })
            .when(embedded, |el| {
                el.rounded(px(radius))
                    .when(radius > 0.0, |el| el.clip_rounded())
                    .border_1()
                    .border_color(surface::control_border_color(&tokens))
            })
            .bg(rgb(surface_bg))
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(rgb(ui.text))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(|this, event, _, cx| this.pan(event, cx)))
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body),
            )
            .when(scrollbar, |el| el.child(self.horizontal_scrollbar(cx)))
            .when(self.show_footer, |el| el.child(self.footer(cx)))
            .child(self.viewport_probe(scrollbar, cx))
    }
}
