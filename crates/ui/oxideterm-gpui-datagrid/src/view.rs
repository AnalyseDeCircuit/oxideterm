use crate::{
    CellCoord, DataGridAlign, DataGridCellKind, DataGridEvent, DataGridSnapshot, DataGridSort,
    DataGridSortDirection, DataGridState, SelectionRange, extend_selection,
    format_selection_for_clipboard, model::single_line, move_focus, select_all,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    TauriTableMetrics, icons::LucideIcon, scroll::Scrollbar, surface,
    virtual_list::tauri_virtual_list,
};
use oxideterm_theme::ThemeTokens;
use std::{ops::Range, sync::Arc};

const ROW_NUMBER_GUTTER_WIDTH: f32 = 48.0;
const RESIZE_HANDLE_WIDTH: f32 = 8.0;
const HORIZONTAL_SCROLLBAR_HEIGHT: f32 = 10.0;
const HORIZONTAL_SCROLLBAR_THUMB_MIN_WIDTH: f32 = 36.0;
const FOOTER_HEIGHT: f32 = 28.0;

/// Host-supplied localized readouts; `selected` accepts a `{{count}}` placeholder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataGridLabels {
    pub counts: SharedString,
    pub selected: SharedString,
}

pub struct DataGridView {
    state: DataGridState,
    tokens: ThemeTokens,
    mono_font: SharedString,
    height: Option<f32>,
    labels: DataGridLabels,
    focus_handle: FocusHandle,
    resizing_col: Option<usize>,
    thumb_drag: Option<(f32, f32)>,
    show_footer: bool,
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
            state: DataGridState::new(snapshot, row_height),
            tokens,
            mono_font,
            height,
            labels,
            focus_handle: cx.focus_handle(),
            resizing_col: None,
            thumb_drag: None,
            show_footer: true,
        }
    }

    pub fn with_footer(mut self, show: bool) -> Self {
        self.show_footer = show;
        self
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
        if Arc::ptr_eq(&self.state.snapshot, &snapshot)
            && self.tokens == tokens
            && self.mono_font == mono_font
            && self.labels == labels
            && self.height == height
        {
            return;
        }
        self.state.set_snapshot(snapshot);
        self.state
            .set_row_height(TauriTableMetrics::from_tokens(&tokens).row_min_height);
        self.tokens = tokens;
        self.mono_font = mono_font;
        self.height = height;
        self.labels = labels;
        self.resizing_col = None;
        self.thumb_drag = None;
        cx.notify();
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
                state.snapshot.rows.len(),
                state.snapshot.columns.len(),
            )
        } else {
            Some(single)
        };
        if previous.is_none_or(|old| old.focus.row != focus.row) {
            cx.emit(DataGridEvent::RowSelected {
                row: focus.row,
                key: state.snapshot.row_keys.get(focus.row).cloned().flatten(),
            });
        }
        if previous.is_none_or(|old| old.focus != focus) {
            cx.emit(DataGridEvent::CellSelected {
                row: focus.row,
                col: focus.col,
            });
        }
        cx.notify();
    }

    fn copy_selection(&self, cx: &mut Context<Self>) {
        if let Some(range) = self.state.selection {
            let text = format_selection_for_clipboard(&self.state.snapshot, range);
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let rows = self.state.snapshot.rows.len();
        let cols = self.state.snapshot.columns.len();
        if mods.alt || rows == 0 || cols == 0 {
            return;
        }
        if mods.control || mods.platform {
            match key {
                "a" => {
                    self.state.selection = select_all(rows, cols);
                    cx.notify();
                }
                "c" => self.copy_selection(cx),
                _ => return,
            }
        } else {
            let from = self.state.selection.map(|s| s.focus).unwrap_or_default();
            let page = (self.state.list_state.viewport_bounds().size.height
                / self.state.spec.row_height)
                .floor()
                .max(1.0) as isize;
            let (dy, dx) = match key {
                "up" | "arrowup" => (-1, 0),
                "down" | "arrowdown" => (1, 0),
                "left" | "arrowleft" => (0, -1),
                "right" | "arrowright" => (0, 1),
                "home" => (0, -(from.col as isize)),
                "end" => (0, cols as isize),
                "pageup" | "page_up" => (-page, 0),
                "pagedown" | "page_down" => (page, 0),
                "tab" if mods.shift && from.col == 0 && from.row > 0 => (-1, cols as isize),
                "tab" if mods.shift => (0, -1),
                "tab" if from.col + 1 == cols && from.row + 1 < rows => (1, -(from.col as isize)),
                "tab" => (0, 1),
                _ => return,
            };
            let Some(focus) = move_focus(from, dy, dx, rows, cols) else {
                return;
            };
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
        let mut x = f32::from(point.x - bounds.left()) - self.gutter_width();
        if x < 0.0 {
            return None;
        }
        x += self.state.scroll_x;
        let col = self.state.column_widths.iter().position(|w| {
            x -= w;
            x < 0.0
        })?;
        let top = list.logical_scroll_top();
        let delta_rows =
            ((point.y - bounds.top() + top.offset_in_item) / self.state.spec.row_height).floor();
        if delta_rows < 0.0 {
            return None;
        }
        let row = top.item_ix + delta_rows as usize;
        (row < self.state.snapshot.rows.len()).then_some(CellCoord { row, col })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        if let Some(focus) = self.cell_at(event.position) {
            self.state.drag_selecting = true;
            self.select(focus, event.modifiers.shift, cx);
            let CellCoord { row, col } = focus;
            if event.click_count == 2
                && let Some(cell) = self.state.snapshot.rows[row].get(col)
            {
                cx.emit(DataGridEvent::CellActivated {
                    row,
                    col,
                    column_key: self.state.snapshot.columns[col].key.clone(),
                    cell: cell.clone(),
                });
            }
        }
        cx.stop_propagation();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let had_active_drag =
            self.resizing_col.is_some() || self.thumb_drag.is_some() || self.state.drag_selecting;
        self.state.finish_resize();
        self.state.drag_selecting = false;
        self.resizing_col = None;
        self.thumb_drag = None;
        if had_active_drag {
            cx.notify();
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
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
        } else if self.state.drag_selecting
            && let Some(focus) = self.cell_at(event.position)
            && self.state.selection.is_none_or(|s| s.focus != focus)
        {
            self.select(focus, true, cx);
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
        if self.state.active_resize.is_some() || !column.sortable {
            return;
        }
        let current = self
            .state
            .sort
            .as_ref()
            .filter(|s| s.column == column.key)
            .map(|s| s.direction);
        self.state.sort = DataGridSortDirection::next(current).map(|direction| DataGridSort {
            column: column.key.clone(),
            direction,
        });
        cx.emit(DataGridEvent::SortChanged(self.state.sort.clone()));
        cx.notify();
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
        let is_resizing_this = self.resizing_col == Some(col);
        let hover_bg = surface::control_soft_hover_color(&self.tokens);
        let divider = surface::hairline_divider_color(&self.tokens, false);
        let handle_hover_bar = surface::color_with_alpha(ui.accent, 0xcc);
        let handle_group: SharedString = format!("datagrid-resize-{col}").into();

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

        let label_area = div()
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
            .when(column.sortable, |el| {
                el.cursor_pointer()
                    .hover(move |style| style.bg(hover_bg).text_color(rgb(ui.text_heading)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            this.toggle_sort(col, cx);
                            cx.stop_propagation();
                        }),
                    )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(label_color)
                    .child(column.label.clone()),
            )
            .when_some(column.data_type.clone(), |el, ty| {
                el.child(
                    div()
                        .flex_none()
                        .max_w(px(64.0))
                        .truncate()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::NORMAL)
                        .font_family(self.mono_font.clone())
                        .text_color(surface::color_with_alpha(ui.text_muted, 0xb8))
                        .child(ty),
                )
            })
            .when_some(sort_icon, |el, icon| {
                el.child(
                    svg()
                        .path(icon.path())
                        .size(px(12.0))
                        .flex_none()
                        .text_color(rgb(ui.accent)),
                )
            });

        // 8px resize hotzone keeps dragging effortless while painting a crisp 1px seam
        // at rest and a 2px accent guide on hover or active drag.
        let resize_handle = div()
            .id(("datagrid-resize-handle", col))
            .group(handle_group.clone())
            .w(px(RESIZE_HANDLE_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .justify_end()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    if event.click_count == 2 {
                        this.state.reset_column_width(col);
                        this.resizing_col = None;
                    } else {
                        this.state.begin_resize(col, f32::from(event.position.x));
                        this.resizing_col = Some(col);
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .h_full()
                    .w(px(if is_resizing_this { 2.0 } else { 1.0 }))
                    .bg(if is_resizing_this {
                        rgb(ui.accent).into()
                    } else {
                        divider
                    })
                    .group_hover(handle_group, move |bar| bar.w(px(2.0)).bg(handle_hover_bar)),
            );

        div()
            .flex()
            .flex_none()
            .h_full()
            .w(px(self.state.column_widths[col]))
            .when_some(header_bg, |cell, bg| cell.bg(bg))
            .child(label_area)
            .child(resize_handle)
    }

    fn cell(&self, row: usize, col: usize) -> Div {
        use DataGridCellKind::*;
        let ui = self.tokens.ui;
        let state = &self.state;
        let cell = state.snapshot.rows[row].get(col);
        let kind = cell.map_or(Null, |c| c.kind);
        let text = cell.map_or_else(|| SharedString::from("NULL"), |c| c.display.clone());
        let col_align = state.snapshot.columns[col].align;
        let divider = surface::hairline_divider_color(&self.tokens, false);
        let selected = state.selection.is_some_and(|s| s.contains(row, col));
        let active = state
            .selection
            .is_some_and(|s| s.focus == CellCoord { row, col });
        let selected_bg =
            surface::color_with_alpha(ui.accent, if ui.is_light() { 0x1a } else { 0x24 });

        let content: AnyElement = match kind {
            Null => div()
                .flex()
                .w_full()
                .when(col_align == DataGridAlign::Right, |el| el.justify_end())
                .when(col_align == DataGridAlign::Center, |el| el.justify_center())
                .child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(surface::color_with_alpha(
                            ui.text_muted,
                            if ui.is_light() { 0x18 } else { 0x1e },
                        ))
                        .font_family(self.mono_font.clone())
                        .text_size(px(10.5))
                        .italic()
                        .text_color(rgb(ui.text_muted))
                        .child("NULL"),
                )
                .into_any_element(),
            Binary => div()
                .flex()
                .w_full()
                .min_w_0()
                .when(col_align == DataGridAlign::Right, |el| el.justify_end())
                .when(col_align == DataGridAlign::Center, |el| el.justify_center())
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(surface::color_with_alpha(
                            ui.info,
                            if ui.is_light() { 0x14 } else { 0x1c },
                        ))
                        .font_family(self.mono_font.clone())
                        .text_size(px(10.5))
                        .text_color(rgb(ui.info))
                        .child(text),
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

        div()
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .h_full()
            .w(px(state.column_widths[col]))
            .px(px(10.0))
            .overflow_hidden()
            .border_r_1()
            .border_b_1()
            .border_color(divider)
            .when(selected, |el| el.bg(selected_bg))
            .child(content)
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
        for col in visible {
            strip = strip.child(match row {
                Some(row) => self.cell(row, col),
                None => self.header_cell(col, cx),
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
                let summary = if range.cell_count() == 1 {
                    format!("R{} · C{}", row + 1, col + 1)
                } else {
                    let (rows, cols) = range.dimensions();
                    self.labels
                        .selected
                        .replace("{{count}}", &format!("{rows}×{cols}"))
                };
                let cell = self.state.snapshot.rows[row].get(col);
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
                    .unwrap_or_else(|| "NULL".into());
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

    fn visible_columns(&self) -> (Range<usize>, f32) {
        let mut x = -self.state.scroll_x;
        let widths = &self.state.column_widths;
        let mut start = 0;
        while start < widths.len() && x + widths[start] <= 0.0 {
            x += widths[start];
            start += 1;
        }
        let mut end = start;
        let mut right = x;
        while end < widths.len()
            && (self.state.viewport_width == 0.0 || right < self.state.viewport_width)
        {
            right += widths[end];
            end += 1;
        }
        (start..end, x)
    }

    fn viewport_probe(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let gutter = self.gutter_width();
        let width = self.state.viewport_width;
        let dragging =
            self.resizing_col.is_some() || self.thumb_drag.is_some() || self.state.drag_selecting;
        let on_move = cx.listener(Self::drag);
        let on_up = cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_drag(cx));

        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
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
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            on_up(event, window, cx);
                        }
                    });
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

impl Render for DataGridView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let ui = tokens.ui;
        let modern = tokens.is_modern_shell();
        let state = &self.state;
        let (visible, x) = self.visible_columns();
        let header = self.strip(None, visible.clone(), x, cx);

        let body = if state.snapshot.rows.is_empty() {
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
            .when(
                state.viewport_width > 0.0 && state.max_scroll_x() > 0.0,
                |el| el.child(self.horizontal_scrollbar(cx)),
            )
            .when(self.show_footer, |el| el.child(self.footer(cx)))
            .child(self.viewport_probe(cx))
    }
}
