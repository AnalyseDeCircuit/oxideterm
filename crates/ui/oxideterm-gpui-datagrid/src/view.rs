use crate::{
    CellCoord, DataGridAlign, DataGridCellKind, DataGridEvent, DataGridSnapshot,
    DataGridSortDirection, DataGridState, SelectionRange, extend_selection, model::single_line,
    selection::format_columns,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_editor::line_edit::{FieldEvent, LineField};
use oxideterm_gpui_ui::{
    icons::LucideIcon, scroll::Scrollbar, surface, tooltip, typography::tabular_nums_features,
    virtual_list::tauri_virtual_list,
};
use oxideterm_theme::ThemeTokens;
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeSet, HashMap},
    ops::Range,
    sync::Arc,
};

pub(crate) const GRID_HEADER_HEIGHT: f32 = 28.0;
pub(crate) const GRID_ROW_HEIGHT: f32 = 26.0;
const ROW_NUMBER_GUTTER_WIDTH: f32 = 42.0;
const RESIZE_HANDLE_WIDTH: f32 = 8.0;
const HEADER_TYPE_BADGE_MIN_COL_WIDTH: f32 = 104.0;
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
    invalid: bool,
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

// A single viewport listener serves every text cell. Keep the shaped layouts for
// hit testing, but never subscribe the view to changes of the character index.
#[derive(Default)]
struct CellPreview {
    layouts: RefCell<HashMap<(usize, usize), TextLayout>>,
    target: Option<CellCoord>,
    delay: Option<Task<()>>,
    tooltip: Option<AnyTooltip>,
    long_press: bool,
}

impl CellPreview {
    fn reset(&mut self, cx: &mut Context<DataGridView>) {
        self.target = None;
        self.delay = None;
        self.long_press = false;
        if self.tooltip.take().is_some() {
            cx.notify();
        }
    }
}

fn is_sensitive_column(key: &str, label: &str) -> bool {
    let field = format!("{key} {label}").to_lowercase();
    [
        "pass",
        "pwd",
        "token",
        "secret",
        "key",
        "credential",
        "auth",
        "cookie",
        "session",
        "signature",
        "email",
        "mail",
        "phone",
        "mobile",
        "tel",
        "address",
        "addr",
        "card",
        "ssn",
        "id_card",
        "密码",
        "密钥",
        "令牌",
        "邮箱",
        "手机",
        "电话",
        "地址",
        "身份证",
    ]
    .iter()
    .any(|part| field.contains(*part))
}

impl DataGridView {
    fn preview_at(&self, position: Point<Pixels>) -> Option<CellCoord> {
        if self.state.active_resize.is_some()
            || self.thumb_drag.is_some()
            || oxideterm_gpui_ui::privacy_mode_enabled()
        {
            return None;
        }
        let coord = self.cell_at(position)?;
        if self
            .editing
            .as_ref()
            .is_some_and(|edit| edit.coord == coord)
        {
            return None;
        }
        self.preview
            .layouts
            .borrow()
            .get(&(coord.row, coord.col))?
            .index_for_position(position)
            .ok()?;
        Some(coord)
    }

    fn show_preview(
        &mut self,
        coord: CellCoord,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let CellCoord { row, col } = coord;
        let Some(cell) = self.cached_cell(row, col) else {
            return false;
        };
        let Some(raw) = cell.raw else {
            return false;
        };
        let shortened = cell.display.ends_with('…')
            && raw != cell.display
            && raw.chars().count() >= cell.display.chars().count();
        if !shortened
            && self
                .preview
                .layouts
                .borrow()
                .get(&(row, col))
                .is_none_or(|layout| layout.text() == cell.display.as_ref())
        {
            return false;
        }
        let column = &self.state.snapshot.columns[col];
        let field = format!("{} {}", column.key, column.label).to_lowercase();
        if [
            "pass",
            "pwd",
            "token",
            "secret",
            "key",
            "credential",
            "auth",
            "cookie",
            "session",
            "signature",
            "密码",
            "密钥",
            "令牌",
        ]
        .iter()
        .any(|part| field.contains(*part))
            || !oxideterm_gpui_ui::find_sensitive_spans(&raw, true, true).is_empty()
        {
            return false;
        }
        let owner = cx.weak_entity();
        self.preview.tooltip = Some(AnyTooltip {
            view: tooltip::tooltip_view(self.tokens, raw.to_string(), None, cx),
            mouse_position: position,
            check_visible_and_update: std::rc::Rc::new(move |_, window, cx| {
                owner.upgrade().is_some_and(|owner| {
                    let grid = owner.read(cx);
                    grid.preview.target == Some(coord)
                        && grid.preview_at(window.mouse_position()) == Some(coord)
                })
            }),
        });
        cx.notify();
        true
    }

    fn track_preview(
        &mut self,
        target: Option<CellCoord>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview.target == target || self.preview.long_press {
            return;
        }
        self.preview.reset(cx);
        let Some(coord) = target else {
            return;
        };
        self.preview.target = Some(coord);
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(500));
        self.preview.delay = Some(cx.spawn_in(window, async move |owner, cx| {
            delay.await;
            let _ = cx.update(|window, cx| {
                let _ = owner.update(cx, |grid, cx| {
                    let point = window.mouse_position();
                    if window.is_window_active()
                        && grid.preview.target == Some(coord)
                        && grid.preview_at(point) == Some(coord)
                    {
                        grid.show_preview(coord, point, cx);
                    }
                });
            });
        }));
    }

    fn preview_handlers(owner: WeakEntity<Self>, hit: Hitbox, window: &mut Window) {
        let mouse = owner.clone();
        let hover = hit.id;
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let Some(grid) = mouse.upgrade() else {
                return;
            };
            let target = if event.pressed_button.is_none() && hover.is_hovered(w) {
                grid.read(cx).preview_at(event.position)
            } else {
                None
            };
            if target != grid.read(cx).preview.target {
                grid.update(cx, |this, cx| this.track_preview(target, w, cx));
            }
        });
        let touch = owner.clone();
        window.on_mouse_event(move |event: &LongPressEvent, phase, w, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let Some(grid) = touch.upgrade() else {
                return;
            };
            match event.phase {
                TouchPhase::Started if hit.is_hovered(w) && !w.default_prevented() => {
                    if let Some(coord) = grid.read(cx).preview_at(event.position) {
                        let shown = grid.update(cx, |this, cx| {
                            this.preview.reset(cx);
                            this.preview.target = Some(coord);
                            this.preview.long_press = this.show_preview(coord, event.position, cx);
                            this.preview.long_press
                        });
                        if shown {
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    }
                }
                TouchPhase::Ended | TouchPhase::Cancelled if grid.read(cx).preview.long_press => {
                    grid.update(cx, |this, cx| this.preview.reset(cx));
                    cx.stop_propagation();
                }
                _ => {}
            }
        });
        let click = owner.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, w, cx| {
            if phase == DispatchPhase::Capture
                && let Some(grid) = click.upgrade()
            {
                let pressed = hover
                    .is_hovered(w)
                    .then(|| grid.read(cx).preview_at(event.position))
                    .flatten();
                if pressed.is_some() || grid.read(cx).preview.target.is_some() {
                    grid.update(cx, |this, cx| {
                        this.preview.reset(cx);
                        // Suppress a new tooltip until the pointer leaves the pressed text.
                        this.preview.target = pressed;
                    });
                }
            }
        });
        window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && let Some(grid) = owner.upgrade()
                && grid.read(cx).preview.target.is_some()
            {
                grid.update(cx, |this, cx| this.preview.reset(cx));
            }
        });
    }
}

fn measure_cell_width(
    cell: &crate::DataGridCell,
    body: &Font,
    mono: &Font,
    size: f32,
    has_jump: bool,
    system: &WindowTextSystem,
) -> f32 {
    let (face, pt, pad) = match cell.kind {
        DataGridCellKind::Text => (body, size, 0.),
        DataGridCellKind::Null | DataGridCellKind::Binary => (mono, 10.5, 10.),
        _ => (mono, size, 0.),
    };
    let jump = if has_jump && cell.kind != DataGridCellKind::Null {
        22.
    } else {
        0.
    };
    oxideterm_gpui_ui::shaped_text_width(&cell.display, face.clone(), pt, system) + 21. + pad + jump
}

pub struct DataGridView {
    preview: CellPreview,
    fitting: HashMap<usize, (Arc<()>, Task<()>)>,
    state: DataGridState,
    tokens: ThemeTokens,
    mono_font: SharedString,
    height: Option<f32>,
    labels: DataGridLabels,
    focus_handle: FocusHandle,
    hovered_divider: Option<usize>,
    thumb_drag: Option<(f32, f32)>,
    editing: Option<InlineCellEdit>,
    edits_blocked: bool,
    show_footer: bool,
    headers: Vec<OnceCell<HeaderMeta>>,
    drag_origin: Option<CellCoord>,
    drag_point: Option<Point<Pixels>>,
    drag_frame: bool,
    sorting: bool,
    sort_delay: Option<Task<()>>,
    pending_sort: Option<String>,
    host_copy: bool,
    context_menu: bool,
    history: bool,
    cache_window: Option<(Range<usize>, Range<usize>)>,
    cells: RefCell<HashMap<usize, HashMap<usize, crate::DataGridCell>>>,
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
        let row_height = GRID_ROW_HEIGHT;
        Self {
            preview: Default::default(),
            fitting: Default::default(),
            headers: (0..snapshot.columns.len())
                .map(|_| OnceCell::new())
                .collect(),
            drag_origin: None,
            drag_point: None,
            drag_frame: false,
            sorting: false,
            sort_delay: None,
            pending_sort: None,
            host_copy: false,
            context_menu: false,
            history: false,
            cache_window: None,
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
            edits_blocked: false,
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
    pub fn begin_sort(&mut self, column: Option<String>, cx: &mut Context<Self>) {
        self.sorting = true;
        self.pending_sort = None;
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Micro,
        );
        let timer = cx.background_executor().timer(delay);
        self.sort_delay = Some(cx.spawn(async move |grid, cx| {
            timer.await;
            let _ = grid.update(cx, |this, cx| {
                this.pending_sort = column;
                cx.notify();
            });
        }));
    }

    pub fn finish_sort(&mut self, applied: bool, cx: &mut Context<Self>) {
        self.sorting = false;
        self.sort_delay = None;
        if self.pending_sort.take().is_some() {
            cx.notify();
        }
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
        self.preview.reset(cx);
        self.fitting.clear();
        self.cache_window = None;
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
            && (!source.editable(edit.coord.row, edit.coord.col)
                || snapshot.cell(edit.coord.row, edit.coord.col)
                    != source.cell(
                        edit.coord.row,
                        edit.coord.col,
                        &snapshot.columns[edit.coord.col],
                    ))
        {
            self.editing = None;
        }
        self.preview.reset(cx);
        self.fitting.clear();
        self.cells.get_mut().retain(|&row, _| !changed(row));
        self.preview
            .layouts
            .get_mut()
            .retain(|&(row, _), _| self.cells.get_mut().contains_key(&row));
        snapshot.source = Some(source);
        cx.notify();
        true
    }

    /// Reuse a visible cell's classification without formatting a cache miss.
    pub fn cached_text_kind(&self, row: usize, col: usize, text: &str) -> Option<DataGridCellKind> {
        let cells = self.cells.borrow();
        let cell = cells.get(&row)?.get(&col)?;
        (cell.raw.as_deref() == Some(text)).then_some(cell.kind)
    }

    fn cached_cell(&self, row: usize, col: usize) -> Option<crate::DataGridCell> {
        let snapshot = &self.state.snapshot;
        if snapshot.source.is_none() {
            return snapshot.cell(row, col);
        }
        let mut cells = self.cells.borrow_mut();
        if let Some(cell) = cells.get(&row).and_then(|line| line.get(&col)) {
            return Some(cell.clone());
        }
        let cell = snapshot.cell(row, col)?;
        if self
            .cache_window
            .as_ref()
            .is_some_and(|(rows, cols)| rows.contains(&row) && cols.contains(&col))
        {
            cells.entry(row).or_default().insert(col, cell.clone());
        }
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
        self.preview.reset(cx);
        self.fitting.clear();
        if !Arc::ptr_eq(&self.state.snapshot, &snapshot) {
            if !same_rows
                || self.editing.as_ref().is_some_and(|edit| {
                    let CellCoord { row, col } = edit.coord;
                    !snapshot.editable(row, col)
                        || self.state.snapshot.cell(row, col) != snapshot.cell(row, col)
                })
            {
                self.editing = None;
            }
            self.copying = None;
            self.drag_origin = None;
            self.cells.get_mut().clear();
            self.preview.layouts.get_mut().clear();
            self.headers = (0..snapshot.columns.len())
                .map(|_| OnceCell::new())
                .collect();
            self.state.replace_snapshot(snapshot, same_rows);
        }
        if let Some(edit) = &self.editing {
            edit.field.update(cx, |field, cx| {
                field.environment(tokens, String::new(), cx);
            });
        }
        self.state.finish_resize();
        self.state.set_row_height(GRID_ROW_HEIGHT);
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

    pub fn has_invalid_edit(&self) -> bool {
        self.editing.as_ref().is_some_and(|edit| edit.invalid)
    }

    pub fn set_edits_blocked(&mut self, blocked: bool) {
        self.edits_blocked = blocked;
    }

    pub fn can_edit_cell(&self, row: usize, col: usize) -> bool {
        let snapshot = &self.state.snapshot;
        let Some(column) = snapshot.columns.get(col) else {
            return false;
        };
        if self.sorting
            || self.edits_blocked
            || !column.editable
            || self.state.is_column_hidden(col)
        {
            return false;
        }
        match &snapshot.source {
            Some(source) => source.inline_editable(row, col, column),
            None => snapshot
                .rows
                .get(row)
                .and_then(|r| r.get(col))
                .is_some_and(|cell| cell.kind != DataGridCellKind::Binary),
        }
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
        let blur = cx.on_blur(&field_focus, window, move |_, window, cx| {
            // Let the field finish IME composition, without taking focus back from the click target.
            cx.defer_in(window, move |this, _, cx| {
                if this
                    .editing
                    .as_ref()
                    .is_some_and(|edit| edit.field.entity_id() == id)
                    && let Some(event) = this.take_inline_edit(false, cx)
                {
                    cx.emit(event);
                }
            });
        });
        window.focus(&field_focus, cx);
        self.editing = Some(InlineCellEdit {
            coord,
            changed: false,
            invalid: false,
            field,
            _sub: sub,
            _blur: blur,
        });
        cx.notify();
    }

    /// Hosts that save synchronously must include the draft before snapshotting their batch.
    pub fn take_inline_edit(
        &mut self,
        as_null: bool,
        cx: &mut Context<Self>,
    ) -> Option<DataGridEvent> {
        let edit = self.editing.as_ref()?;
        let coord = edit.coord;
        if edit.field.read(cx).composing()
            || !self.state.snapshot.editable(coord.row, coord.col)
            || (as_null && self.state.snapshot.columns[coord.col].not_null)
        {
            return None;
        }
        let cell = self.cached_cell(coord.row, coord.col)?;
        let value = edited_value(&cell, edit.field.read(cx).text(), as_null, edit.changed);
        if let Some(Some(text)) = &value
            && let Some(source) = &self.state.snapshot.source
            && !source.valid_text(coord.row, coord.col, text)
        {
            if let Some(edit) = self.editing.as_mut() {
                edit.invalid = true;
            }
            cx.emit(DataGridEvent::EditValidityChanged);
            cx.notify();
            return None;
        }
        if self.editing.take().is_some_and(|edit| edit.invalid) {
            cx.emit(DataGridEvent::EditValidityChanged);
        }
        cx.notify();
        value.map(|value| DataGridEvent::CellEdited {
            row: coord.row,
            col: coord.col,
            value,
        })
    }

    fn commit_inline_edit(&mut self, as_null: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(event) = self.take_inline_edit(as_null, cx) {
            cx.emit(event);
        }
        if self.editing.is_none() {
            window.focus(&self.focus_handle, cx);
        }
    }

    pub fn editing_outside(&self, point: Point<Pixels>) -> bool {
        self.editing.as_ref().is_some_and(|edit| {
            self.cell_at(point) != Some(edit.coord)
                && self.hovered_divider.is_none()
                && self.state.active_resize.is_none()
        })
    }

    fn step_editor(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.editing.as_ref() else {
            return;
        };
        let from = edit.coord;
        self.commit_inline_edit(false, window, cx);
        if self.editing.is_some() {
            return;
        }
        let visible = self.state.visible_columns();
        let Some(col) = visible.iter().position(|&col| col == from.col) else {
            return;
        };
        let mut index = from.row * visible.len() + col;
        let len = self.state.snapshot.row_count() * visible.len();
        while let Some(next) = index
            .checked_add_signed(if backwards { -1 } else { 1 })
            .filter(|&i| i < len)
        {
            index = next;
            let coord = CellCoord {
                row: index / visible.len(),
                col: visible[index % visible.len()],
            };
            if self.can_edit_cell(coord.row, coord.col) {
                // Apply the host's pending row update before mounting a sibling editor.
                cx.defer_in(window, move |this, w, cx| {
                    this.begin_inline_edit(coord, w, cx)
                });
                return;
            }
        }
        if backwards {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
    }

    fn cancel_inline_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.editing.take() {
            if edit.invalid {
                cx.emit(DataGridEvent::EditValidityChanged);
            }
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
                key: self.state.snapshot.row_key(focus.row).cloned(),
            });
        }
        cx.emit(DataGridEvent::CellSelected {
            row: focus.row,
            col: focus.col,
        });
    }

    pub fn selection_info(&self) -> Option<(CellCoord, usize, usize)> {
        let range = self.state.selection?;
        Some((
            range.focus,
            range.dimensions().0,
            self.state.selected_columns(range).len(),
        ))
    }

    fn select_range(&mut self, range: SelectionRange, cx: &mut Context<Self>) {
        let previous = self.state.selection.replace(range);
        self.publish_focus(previous.map(|s| s.focus), range.focus, cx);
        cx.notify();
    }

    fn select_rows(
        &mut self,
        row: Option<usize>,
        extend: bool,
        toggle: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(mut range) = self.state.select_all_visible() else {
            return;
        };
        if let Some(row) = row {
            range.anchor.row = self
                .state
                .selection
                .filter(|_| extend)
                .map_or(row, |s| s.anchor.row);
            range.focus.row = row;
            range.focus.col = range.anchor.col;
            range.anchor.col = *self.state.visible_columns().last().unwrap();
        }
        if toggle
            && !extend
            && self
                .state
                .selection
                .is_some_and(|s| s.normalized() == range.normalized())
        {
            self.clear_selection(cx);
            cx.emit(DataGridEvent::SelectionCleared);
            return;
        }
        self.select_range(range, cx);
    }

    pub fn select_column(&mut self, col: usize, extend: bool, cx: &mut Context<Self>) {
        let Some(mut range) = self.state.select_all_visible() else {
            return;
        };
        if self.state.is_column_hidden(col) || col >= self.state.snapshot.columns.len() {
            return;
        }
        range.anchor.col = self
            .state
            .selection
            .filter(|_| extend)
            .map_or(col, |s| s.anchor.col);
        range.focus.col = col;
        std::mem::swap(&mut range.anchor.row, &mut range.focus.row);
        if !extend
            && self
                .state
                .selection
                .is_some_and(|s| s.normalized() == range.normalized())
        {
            self.clear_selection(cx);
            cx.emit(DataGridEvent::SelectionCleared);
            return;
        }
        self.select_range(range, cx);
    }

    pub fn reset_widths(&mut self, cx: &mut Context<Self>) {
        self.preview.reset(cx);
        self.fitting.clear();
        self.state.reset_widths();
        cx.notify();
    }

    pub fn reset_width(&mut self, col: usize, cx: &mut Context<Self>) {
        self.preview.reset(cx);
        self.fitting.remove(&col);
        self.state.reset_column_width(col);
        cx.notify();
    }

    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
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
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if self.editing.is_some() {
            if key == "tab" && !mods.alt && !mods.control && !mods.platform {
                self.step_editor(mods.shift, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if key == "escape" && self.state.drag_selecting {
            if let (Some(origin), Some(range)) = (self.drag_origin, &mut self.state.selection) {
                range.focus = origin;
            }
            self.end_drag(cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape"
            && let Some(range) = self.state.selection
        {
            if range.anchor != range.focus {
                self.select(range.focus, false, cx);
                self.state.list_state.scroll_to_reveal_item(range.focus.row);
                self.state.ensure_cell_visible_x(range.focus.col);
            } else {
                self.clear_selection(cx);
                cx.emit(DataGridEvent::SelectionCleared);
            }
            cx.stop_propagation();
            return;
        }
        if self.sorting {
            return;
        }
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
                "a" => self.select_rows(None, false, false, cx),
                "c" if self.state.selection.is_some() => self.copy_selection(cx),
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
            let (dy, dx) = if self.state.selection.is_none()
                && !matches!(
                    key,
                    "home" | "end" | "pageup" | "page_up" | "pagedown" | "page_down"
                ) {
                (0, 0)
            } else {
                (dy, dx)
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
            self.commit_inline_edit(false, window, cx);
            if self.editing.is_some() {
                cx.stop_propagation();
                return;
            }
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

    fn fit_column(&mut self, col: usize, window: &Window, cx: &mut Context<Self>) {
        let snapshot = &self.state.snapshot;
        let column = &snapshot.columns[col];
        let size = self.tokens.metrics.ui_text_xs;
        let measure = |text: &str, face: Font, size: f32| {
            oxideterm_gpui_ui::shaped_text_width(text, face, size, window.text_system())
        };
        let body = window.text_style().font();
        let mut heading = body.clone();
        heading.weight = if self.tokens.is_modern_shell() {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        };
        let mono = font(self.mono_font.clone());
        let fk = column.is_foreign_key || column.fk_target.is_some();
        let mut width = measure(&column.label, heading, size) + 12. + RESIZE_HANDLE_WIDTH;
        if column.sortable {
            width += 17.;
        }
        if column.is_primary_key {
            width += 15.;
        }
        if fk {
            width += 15.;
        }
        if column.is_unique && !fk && !column.is_primary_key {
            width += measure("UQ", mono.clone(), 8.5) + 10.;
        }
        if let Some(ty) = self.headers[col].get().and_then(|h| h.ty.as_deref()) {
            width = (width + 4. + (measure(ty, mono.clone(), 9.5) + 8.).min(52.))
                .max(HEADER_TYPE_BADGE_MIN_COL_WIDTH);
        }
        let count = snapshot.row_count();
        let jump = column.fk_target.is_some();
        let max = column.max_width;
        // A typical long value reaches the cap immediately. Keep that path synchronous.
        let first = count.min(48);
        for row in 0..first {
            if width >= max {
                break;
            }
            if let Some(cell) = self.cached_cell(row, col) {
                width = width.max(measure_cell_width(
                    &cell,
                    &body,
                    &mono,
                    size,
                    jump,
                    window.text_system(),
                ));
            }
        }
        if first == count || width >= max {
            self.state.fit_width(col, width.ceil());
            return;
        }
        // Preserve exact sizing, but do not block input or fill the window's text cache.
        let column = column.clone();
        let source = snapshot.source.clone();
        let eager = source.is_none().then(|| snapshot.clone());
        let system = cx.text_system().clone();
        let ticket = Arc::new(());
        let pending = Arc::downgrade(&ticket);
        let task = cx.spawn(async move |grid, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    for start in (first..count).step_by(256) {
                        let text = WindowTextSystem::new(system.clone());
                        for row in start..(start + 256).min(count) {
                            if pending.strong_count() == 0 {
                                return None;
                            }
                            let cell = match &source {
                                Some(source) => source.cell(row, col, &column),
                                None => eager.as_ref()?.cell(row, col),
                            };
                            if let Some(cell) = cell {
                                width = width.max(measure_cell_width(
                                    &cell, &body, &mono, size, jump, &text,
                                ));
                                if width >= max {
                                    return Some(max);
                                }
                            }
                        }
                    }
                    Some(width.ceil())
                })
                .await;
            if let Some(width) = result {
                let _ = grid.update(cx, |grid, cx| {
                    grid.fitting.remove(&col);
                    grid.state.fit_width(col, width);
                    cx.notify();
                });
            }
        });
        self.fitting.insert(col, (ticket, task));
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
        let is_focus_col = self
            .state
            .selection
            .is_some_and(|range| range.focus.col == col);
        let hover_bg = surface::control_soft_hover_color(&self.tokens);
        let divider = surface::hairline_divider_color(&self.tokens, false);

        let header_bg = if is_focus_col {
            // Match active row-number gutter and text editor active line gutter (0xcc accent fill).
            Some(surface::color_with_alpha(ui.accent, 0xcc))
        } else if sort_dir.is_some() {
            Some(surface::color_with_alpha(
                ui.accent,
                if ui.is_light() { 0x10 } else { 0x14 },
            ))
        } else if is_selected_col {
            Some(surface::color_with_alpha(ui.accent, 0x0c))
        } else {
            None
        };

        let label_color = if is_focus_col {
            rgb(ui.bg)
        } else if sort_dir.is_some() || is_selected_col {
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
                        .text_color(rgb(if is_focus_col { ui.bg } else { ui.warning })),
                )
            })
            .when(has_fk, |el| {
                el.child(
                    svg()
                        .path(LucideIcon::Link2.path())
                        .size(px(11.0))
                        .flex_none()
                        .text_color(rgb(if is_focus_col { ui.bg } else { ui.accent })),
                )
            })
            .when(show_unique_tag, |el| {
                el.child(
                    div()
                        .flex_none()
                        .px(px(3.0))
                        .rounded(px(2.5))
                        .bg(if is_focus_col {
                            surface::color_with_alpha(ui.bg, 0x26)
                        } else {
                            surface::color_with_alpha(
                                ui.accent,
                                if ui.is_light() { 0x12 } else { 0x1c },
                            )
                        })
                        .font_family(self.mono_font.clone())
                        .text_size(px(8.5))
                        .line_height(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if is_focus_col { ui.bg } else { ui.accent }))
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
                            .bg(if is_focus_col {
                                surface::color_with_alpha(ui.bg, 0x26)
                            } else {
                                surface::color_with_alpha(
                                    ui.text_muted,
                                    if ui.is_light() { 0x12 } else { 0x18 },
                                )
                            })
                            .flex()
                            .items_center()
                            .font_family(self.mono_font.clone())
                            .text_size(px(9.5))
                            .line_height(px(12.0))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(if is_focus_col {
                                surface::color_with_alpha(ui.bg, 0xe8)
                            } else {
                                surface::color_with_alpha(ui.text_muted, 0xc8)
                            })
                            .child(div().min_w_0().truncate().child(ty)),
                    )
                })
            });

        let sort_group: SharedString = format!("grid-sort-{col}").into();
        let label_area = div()
            .group(sort_group.clone())
            .id(("datagrid-header-label", col))
            .flex()
            .items_center()
            .min_w_0()
            .flex_1()
            .h_full()
            .gap(px(5.0))
            .pl(px(8.0))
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
            .when(column.sortable || self.context_menu, |el| {
                let hover_text = if is_focus_col {
                    rgb(ui.bg)
                } else {
                    rgb(ui.text_heading)
                };
                el.cursor_pointer()
                    .hover(move |style| style.text_color(hover_text))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            if !this.sorting
                                && (event.modifiers.shift
                                    || event.modifiers.control
                                    || event.modifiers.platform
                                    || !this.state.snapshot.columns[col].sortable)
                            {
                                this.select_column(col, event.modifiers.shift, cx);
                            } else {
                                this.toggle_sort(col, cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
            })
            .child(title_group)
            .when(column.sortable || sort_icon.is_some(), |el| {
                let loading = self.pending_sort.as_deref() == Some(column.key.as_ref());
                let icon = if loading {
                    LucideIcon::LoaderCircle
                } else {
                    sort_icon.unwrap_or(LucideIcon::ArrowUpDown)
                };
                let svg = svg()
                    .path(icon.path())
                    .size(px(12.))
                    .flex_none()
                    .text_color(rgb(if is_focus_col {
                        ui.bg
                    } else if loading || sort_icon.is_some() {
                        ui.accent
                    } else {
                        ui.text_muted
                    }));
                if loading {
                    el.child(oxideterm_gpui_ui::motion::animated_spinner(
                        &self.tokens,
                        ("grid-sorting", col),
                        svg,
                    ))
                } else {
                    el.child(svg.when(sort_icon.is_none(), |icon| {
                        icon.opacity(0.).group_hover(sort_group, |s| s.opacity(1.))
                    }))
                }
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
                    this.fitting.remove(&col);
                    if event.click_count == 2 {
                        this.state.finish_resize();
                        this.fit_column(col, window, cx);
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
            .relative()
            .flex()
            .flex_none()
            .h_full()
            .w(px(self.state.column_widths[col]))
            .when_some(header_bg, |cell, bg| cell.bg(bg))
            // Hover covers the resize hit zone too; sorting still belongs only to the label.
            .when(column.sortable, |cell| {
                let cell_hover_bg = if is_focus_col {
                    surface::color_with_alpha(ui.accent, 0xdc)
                } else {
                    hover_bg
                };
                cell.hover(move |style| style.bg(cell_hover_bg))
            })
            .child(label_area)
            .child(resize_handle)
    }

    fn cell(&self, row: usize, col: usize, deleted: bool, cx: &Context<Self>) -> AnyElement {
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
        let multi_selection = state.selection.is_some_and(|s| s.anchor != s.focus);
        // Excel/Sheets style: in multi-cell selections, keep the active focus cell
        // visually lighter/clearer instead of drawing a second colliding border.
        let cell_selection_bg = if !selected {
            None
        } else if active && multi_selection {
            Some(surface::color_with_alpha(
                ui.bg,
                if ui.is_light() { 0x78 } else { 0x55 },
            ))
        } else if active {
            Some(surface::color_with_alpha(
                ui.accent,
                if ui.is_light() { 0x0e } else { 0x16 },
            ))
        } else {
            Some(surface::color_with_alpha(
                ui.accent,
                if ui.is_light() { 0x1a } else { 0x24 },
            ))
        };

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
                .when(!column.not_null, |line| {
                    line.child(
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
                })
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(rgb(if edit.invalid { ui.error } else { ui.accent })),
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
                let privacy = oxideterm_gpui_ui::privacy_mode_enabled();
                let display_text: SharedString = if privacy && kind == Json {
                    if is_sensitive_column(&column.key, &column.label) {
                        "••••••••".into()
                    } else {
                        oxideterm_gpui_ui::redact_sensitive_text(&text, true, true).into()
                    }
                } else if privacy && is_sensitive_column(&column.key, &column.label) {
                    "••••••••".into()
                } else {
                    text
                };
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
                    .child(display_text);
                el = match col_align {
                    DataGridAlign::Left => el,
                    DataGridAlign::Center => el.text_center(),
                    DataGridAlign::Right => el.text_right(),
                };
                el.into_any_element()
            }
            Text => {
                let privacy = oxideterm_gpui_ui::privacy_mode_enabled();
                let display_text: SharedString = if privacy {
                    if is_sensitive_column(&column.key, &column.label) {
                        "••••••••".into()
                    } else {
                        oxideterm_gpui_ui::redact_sensitive_text(&text, true, true).into()
                    }
                } else {
                    text
                };
                let value = cell
                    .and_then(|c| c.raw.as_ref())
                    .filter(|s| !s.is_empty() && s.len() <= 2048 && !privacy);
                let label = if value.is_some() {
                    let styled = StyledText::new(display_text);
                    self.preview
                        .layouts
                        .borrow_mut()
                        .insert((row, col), styled.layout().clone());
                    styled.into_any_element()
                } else {
                    display_text.into_any_element()
                };
                let mut el = div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(ui.text))
                    .child(label);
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
            .px(px(8.0))
            .gap(px(4.0))
            .overflow_hidden()
            .border_r_1()
            .border_b_1()
            .border_color(divider)
            .when_some(cell_selection_bg, |el, bg| el.bg(bg))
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
                    .when(deleted, |el| el.line_through().opacity(0.65))
                    .child(content),
            )
            .when_some(fk_jump, |el, btn| el.child(btn))
            .when(cell.is_some_and(|c| c.modified), |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .right(px(3.))
                        .size(px(4.))
                        .rounded_full()
                        .bg(rgb(ui.warning)),
                )
            })
            .into_any_element()
    }

    // Both header and body strips skip the exact same off-screen columns while
    // keeping the row-number gutter pinned at the left edge.
    fn strip(&self, row: Option<usize>, visible: Range<usize>, x: f32, cx: &Context<Self>) -> Div {
        let ui = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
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
        let row_is_focus = row.is_some_and(|r| {
            self.state
                .selection
                .is_some_and(|range| range.focus.row == r)
        });
        let deleted = row.is_some_and(|r| {
            self.state
                .snapshot
                .source
                .as_ref()
                .is_some_and(|source| source.deleted(r))
        });
        let zebra_bg = row
            .filter(|r| r % 2 == 1)
            .map(|_| surface::color_with_alpha(ui.text, if ui.is_light() { 0x04 } else { 0x05 }));
        let row_hover_bg =
            surface::color_with_alpha(ui.text, if ui.is_light() { 0x07 } else { 0x09 });

        let mut strip = div().absolute().left(px(x)).top_0().h_full().flex();
        for &col in &self.state.visible_columns()[visible] {
            strip = strip.child(match row {
                Some(row) => self.cell(row, col, deleted, cx),
                None => self.header_cell(col, cx).into_any_element(),
            });
        }

        let gutter = self.state.snapshot.show_row_numbers.then(|| {
            let gutter_cell_bg = if row.is_none() {
                header_bg
            } else if row_is_focus {
                // Match oxideterm-gpui-editor active line-number gutter (0xcc accent fill).
                surface::color_with_alpha(ui.accent, 0xcc)
            } else if row_is_selected {
                // Match oxideterm-gpui-editor selected line gutter (0x0c accent blend).
                gpui::ColorExt::blend(&gutter_bg, &surface::color_with_alpha(ui.accent, 0x0c))
            } else {
                gutter_bg
            };
            div()
                .relative()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if !this.sorting && this.editing.is_none() {
                            window.focus(&this.focus_handle, cx);
                            this.select_rows(row, event.modifiers.shift, true, cx);
                        }
                        cx.stop_propagation();
                    }),
                )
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
                .when(row_is_focus, |el| el.font_weight(FontWeight::SEMIBOLD))
                .text_color(if row_is_focus {
                    rgb(ui.bg).into()
                } else if row_is_selected {
                    rgb(ui.text).into()
                } else {
                    surface::color_with_alpha(ui.text_muted, 0xc8)
                })
                .when(deleted, |el| {
                    el.child(
                        svg()
                            .path(LucideIcon::Trash2.path())
                            .size(px(10.))
                            .mr(px(3.))
                            .text_color(if row_is_focus {
                                rgb(ui.bg)
                            } else {
                                rgb(ui.error)
                            }),
                    )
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
                .h(px(GRID_HEADER_HEIGHT))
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
                .when(deleted, |el| {
                    el.bg(surface::color_with_alpha(ui.error, 0x14))
                })
                .hover(move |style| {
                    style.bg(if deleted {
                        surface::color_with_alpha(ui.error, 0x20)
                    } else {
                        row_hover_bg
                    })
                })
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

    fn paint_selection(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let state = &self.state;
        let Some(range) = state.selection else {
            return;
        };
        // Inline cell editor renders its own 2px frame; avoid double-stroking it.
        if range.anchor == range.focus
            && self
                .editing
                .as_ref()
                .is_some_and(|edit| edit.coord == range.focus)
        {
            return;
        }
        let (a, b) = range.normalized();
        let (Some(x0), Some(x1)) = (state.column_x_offset(a.col), state.column_x_offset(b.col))
        else {
            return;
        };
        let list = &state.list_state;
        let top = list.logical_scroll_top();
        let viewport = list.viewport_bounds();
        let row_y = |row: usize| {
            viewport.top() - top.offset_in_item
                + state.spec.row_height * (row as f32 - top.item_ix as f32)
        };
        let origin = bounds.left() + px(self.gutter_width());
        let left = origin + px(x0 - state.scroll_x);
        let right = origin + px(x1 + state.column_widths[b.col] - state.scroll_x);
        let y0 = row_y(a.row);
        let y1 = row_y(b.row + 1);
        let stroke = px(1.5);
        let color = rgb(self.tokens.ui.accent);
        // Clip each edge independently so scrolled-off edges never stick to the viewport,
        // and inset vertical edges by `stroke` so corners are never overdrawn twice.
        let mut edge = |x: Pixels, y: Pixels, r: Pixels, b: Pixels| {
            let p = point(x.max(origin), y.max(viewport.top()));
            let q = point(
                r.min(bounds.right()),
                b.min(viewport.bottom()).min(bounds.bottom()),
            );
            if p.x < q.x && p.y < q.y {
                window.paint_quad(fill(Bounds::from_corners(p, q), color));
            }
        };
        edge(left, y0, right, y0 + stroke);
        edge(left, y1 - stroke, right, y1);
        edge(left, y0 + stroke, left + stroke, y1 - stroke);
        edge(right - stroke, y0 + stroke, right, y1 - stroke);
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

        let tip = self.preview.tooltip.clone();
        canvas(
            move |bounds, window, _| {
                if let Some(tip) = tip {
                    window.set_tooltip(tip);
                }
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hit, window, cx| {
                Self::preview_handlers(owner.clone(), hit, window);
                if let Some(grid) = owner.upgrade() {
                    let grid = grid.read(cx);
                    grid.paint_selection(bounds, window);
                    if let Some(col) = guide {
                        grid.paint_resize_guide(col, bounds, window);
                    }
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
        {
            let top = state.list_state.logical_scroll_top().item_ix;
            let count = (state.list_state.viewport_bounds().size.height / state.spec.row_height)
                .ceil() as usize;
            let rows = top.saturating_sub(4)..top + count + 5;
            let cols = &state.visible_columns()[visible.clone()];
            let span = cols
                .first()
                .zip(cols.last())
                .map_or(0..0, |(&first, &last)| first..last + 1);
            if self.cache_window.as_ref() != Some(&(rows.clone(), span.clone())) {
                let columns_changed = self
                    .cache_window
                    .as_ref()
                    .is_none_or(|(_, old)| *old != span);
                self.cells.get_mut().retain(|&r, line| {
                    if !rows.contains(&r) {
                        return false;
                    }
                    if columns_changed {
                        line.retain(|&c, _| span.contains(&c) && !state.is_column_hidden(c));
                    }
                    !line.is_empty()
                });
                self.preview.layouts.get_mut().retain(|&(r, c), _| {
                    rows.contains(&r) && span.contains(&c) && !state.is_column_hidden(c)
                });
                self.cache_window = Some((rows, span));
            }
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
