// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::Cell, collections::BTreeMap, ops::Range, rc::Rc};

use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, App, AppContext, Context, CursorStyle, Div,
    EmptyView, Entity, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    Render, ScrollEvent, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder, px, rgb, rgba, svg,
};
use oxideterm_editor_core::{BufferOffset, Selection};
use oxideterm_editor_syntax::{BracketPair, SyntaxScope};

use crate::metrics::editor_code_font;

use super::{
    EditorBoundsProbe, EditorPresentation, HighlightChunkCacheKey, LineChunkSpec, TextEditorView,
    coords::{
        CONTROL_MARKER, DisplayedLine, byte_column_for_visual_column, selection_byte_range_for_line,
    },
    wrap::DisplayRow,
};

// Tauri `useCodeMirrorEditor.ts` paints these with color-mix against
// `--theme-accent`: active line 7%, selection 20/25%, search match 25% with a
// 50% outline, and focused cursor width 2px.
const CM_ACTIVE_LINE_ACCENT_ALPHA: u32 = 0x12;
const CM_ACTIVE_GUTTER_ACCENT_ALPHA: u32 = 0xcc;
const CM_SELECTION_ACCENT_ALPHA: u32 = 0x40;
const CM_SELECTED_LINE_ACCENT_ALPHA: u32 = 0x0c;
const CM_SEARCH_MATCH_ACCENT_ALPHA: u32 = 0x40;
const CM_SEARCH_MATCH_OUTLINE_ALPHA: u32 = 0x80;
const CM_INDENT_GUIDE_ALPHA: u32 = 0x26;
const CM_SPECIAL_CHAR_ALPHA: u32 = 0xcc;
const CM_PLACEHOLDER_ALPHA: u32 = 0x80;
const CM_FOLD_MARKER_ALPHA: u32 = 0xb3;
const CM_FOLD_TOKEN_ALPHA: u32 = 0x99;
const CM_SELECTION_RADIUS: f32 = 2.0;
const CM_CURSOR_WIDTH: f32 = 2.0;
const CM_INDENT_GUIDE_WIDTH: f32 = 1.0;
const CM_FOLD_ICON_WIDTH: f32 = 14.0;
const CM_CONTEXT_MENU_WIDTH: f32 = 168.0;
const CM_CONTEXT_MENU_ITEM_HEIGHT: f32 = 28.0;
const CM_CONTEXT_MENU_PADDING: f32 = 4.0;
const CM_CONTEXT_MENU_Z: usize = 60;
const CM_SCROLLBAR_TRACK_WIDTH: f32 = 10.0;
const CM_SCROLLBAR_THUMB_WIDTH: f32 = 5.0;
const CM_SCROLLBAR_THUMB_RADIUS: f32 = 3.0;
const CM_SCROLLBAR_THUMB_RIGHT_INSET: f32 = 2.0;
const CM_SCROLLBAR_MIN_THUMB_LENGTH: f32 = 32.0;
const CM_SCROLLBAR_THUMB_ALPHA: u32 = 0x3d;
const CM_FOLDED_TOKEN: &str = " …";
const CM_FOLD_OPEN_ICON: &str = "▾";
const CM_FOLD_CLOSED_ICON: &str = "▸";

#[derive(Clone, Copy, Debug, PartialEq)]
struct EditorScrollbarGeometry {
    viewport_height: f32,
    max_scroll_y: f32,
    thumb_height: f32,
    thumb_top: f32,
}

#[derive(Clone)]
struct EditorScrollbarDragState {
    editor: Entity<TextEditorView>,
    grab_offset_y: Rc<Cell<f32>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EditorHorizontalScrollbarGeometry {
    viewport_width: f32,
    max_scroll_x: f32,
    thumb_width: f32,
    thumb_left: f32,
}

#[derive(Clone)]
struct EditorHorizontalScrollbarDragState {
    editor: Entity<TextEditorView>,
    grab_offset_x: Rc<Cell<f32>>,
}

struct RenderRowContext {
    selections: Vec<Selection>,
    heads: Vec<usize>,
    multiline_selected_lines: Vec<Range<usize>>,
    matching_bracket_pair: Option<BracketPair>,
    indentation_columns_by_line: BTreeMap<usize, Vec<usize>>,
    primary_caret_display_index: Option<usize>,
}

impl TextEditorView {
    // Inline hosts paint their own wrapped rows. Keep the buffer, undo stack,
    // clipboard, focus and context menu owned by the same editor as normal.
    pub fn inline_input(
        &mut self,
        content: impl IntoElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.focus_handle.is_focused(window);
        self.sync_caret_blink_focus(focused, cx);
        let mut root = div()
            .relative()
            .w_full()
            .min_w_0()
            .track_focus(&self.focus_handle)
            .key_context("TextEditor")
            .on_key_down(cx.listener(Self::handle_key))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, w, cx| {
                    w.focus(&this.focus_handle, cx);
                    this.activate_caret_blink(cx);
                    this.open_context_menu(event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .child(content);
        if let Some(menu) = self.context_menu {
            root = root.child(self.render_context_menu(menu, window, cx));
        }
        root
    }

    pub fn inline_caret_visible(&self) -> bool {
        self.caret_visible
    }

    pub fn blur_inline_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A hidden input may never render another unfocused frame.
        self.sync_caret_blink_focus(false, cx);
        self.context_menu = None;
        gpui::EntityInputHandler::unmark_text(self, window, cx);
    }

    pub fn select_inline(
        &mut self,
        utf16: usize,
        extend: bool,
        clicks: usize,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.marked_text = None;
        self.secondary_cursors.clear();
        let head = BufferOffset(self.buffer.byte_offset_for_utf16(utf16));
        let selection = if extend {
            Selection::new(self.cursor.selection().anchor, head)
        } else if clicks == 2 {
            let range = self.buffer.word_selection(head);
            Selection::new(range.start, range.end)
        } else if clicks > 2
            && let Ok(pos) = self.buffer.offset_to_line_col(head)
        {
            Selection::new(
                self.buffer.line_start_offset(pos.line).unwrap_or(head),
                self.buffer
                    .line_start_offset(pos.line + 1)
                    .unwrap_or(BufferOffset(self.buffer.len())),
            )
        } else {
            Selection::caret(head)
        };
        self.cursor.set_selection(selection);
        self.activate_caret_blink(cx);
        cx.notify();
    }
}

impl Render for TextEditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        self.sync_caret_blink_focus(focused, cx);
        self.measure_code_metrics(window, cx);
        self.refine_wrapping(window);
        self.highlight_chunk_cache.borrow_mut().begin_frame();
        if !self.find_work.pending {
            self.find_work.painted.get_mut().clear();
        }
        // Content edits, wrapping, and resizing can all shorten the widest row.
        self.viewport
            .clamp_horizontal(self.max_horizontal_scroll_px());
        self.reveal_changed_caret(window);
        let display_rows = self.display_rows();
        let visible = self
            .viewport
            .visible_rows(display_rows.len(), self.metrics.line_height);
        let visible_rows: Vec<_> = visible
            .range
            .clone()
            .filter_map(|index| display_rows.get(index))
            .collect();
        let row_context = self.prepare_render_row_context(
            &display_rows,
            &visible_rows,
            focused && self.caret_visible,
        );
        let view = cx.entity();

        let mut rows = div()
            .absolute()
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .w_full()
            .top(px(
                visible.top_spacer_px as f32 - self.vertical_scroll_y_px()
            ))
            .h(px(display_rows.len() as f32 * self.metrics.line_height));
        for (display_index, row) in visible.range.clone().zip(visible_rows.iter().copied()) {
            rows = rows.child(self.render_row(display_index, row, &row_context, window, cx));
        }
        rows = rows.child(div().h(px(visible.bottom_spacer_px as f32)));
        self.highlight_chunk_cache.borrow_mut().finish_frame();
        self.segment_cache.borrow_mut().lines.retain(|line, _| {
            visible_rows
                .binary_search_by_key(line, |row| row.line)
                .is_ok()
        });

        let mut body_content = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::Arrow)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    // Document rows consume their own clicks; the remaining viewport is
                    // whitespace below the document and must retain editor input ownership.
                    window.focus(&this.focus_handle, cx);
                    this.activate_caret_blink(cx);
                    this.context_menu = None;
                    let end = BufferOffset(this.buffer.len());
                    let anchor = if event.modifiers.shift {
                        this.cursor.selection().anchor
                    } else {
                        end
                    };
                    this.start_selection_drag(anchor, end, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.activate_caret_blink(cx);
                    this.open_context_menu(event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                this.handle_scroll(event, cx);
            }))
            .child(
                div()
                    .absolute()
                    .left(px(self.visible_gutter_width()))
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .cursor(CursorStyle::IBeam),
            )
            .child(rows);
        if let Some(placeholder) = self.render_placeholder() {
            body_content = body_content.child(placeholder);
        }

        // Capture the viewport container, not the absolute row stack. Otherwise
        // long files report their full document height as the visible height and
        // GPUI/Monaco-style virtual scrolling clamps to zero.
        let bounds_probe_view = view.clone();
        let body = EditorBoundsProbe::new(
            body_content,
            view.clone(),
            self.focus_handle.clone(),
            move |bounds, window, app| {
                let _ = bounds_probe_view
                    .update(app, |this, cx| this.set_viewport_bounds(bounds, window, cx));
            },
        );

        let mut root = div()
            .id("oxideterm-gpui-editor")
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("TextEditor")
            // Paint and measurement must use the same fallback chain, or a
            // missing configured font can make the caret drift on Windows.
            .font(editor_code_font(
                &self.appearance.font_family,
                self.appearance.font_fallback_family.as_deref(),
                self.appearance.font_weight,
            ))
            .text_size(px(self.metrics.font_size))
            .line_height(px(self.metrics.line_height))
            .text_color(rgb(self.appearance.text_hex))
            .bg(if self.presentation == EditorPresentation::Inline {
                rgba(self.appearance.background_hex << 8)
            } else {
                self.editor_background(self.appearance.background_hex)
            })
            .when(
                self.presentation == EditorPresentation::Document && self.border_visible,
                |root| {
                    root.border_1()
                        .border_color(rgb(self.appearance.border_hex))
                },
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.activate_caret_blink(cx);
                    if this.context_menu.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .child(body);
        if (self.presentation == EditorPresentation::Document || self.document_row_count() > 1)
            && let Some(scrollbar) = self.render_vertical_scrollbar(view, cx)
        {
            // Multiline inputs share the document viewport and scrollbar behavior.
            root = root.child(scrollbar);
        }
        if let Some(scrollbar) = self.render_horizontal_scrollbar(cx.entity(), cx) {
            root = root.child(scrollbar);
        }
        if let Some(menu) = self.context_menu {
            root = root.child(self.render_context_menu(menu, window, cx));
        }
        // Search inputs are siblings of the document key handler, so their edits
        // cannot bubble into the buffer they are searching.
        let mut root = div().relative().size_full().child(root);
        if self.search_bar.is_some() {
            root = root.child(self.render_search_bar(window, cx));
        }
        let Some(language) = self
            .language
            .clone()
            .filter(|language| language.plugin_key().is_some())
        else {
            return root.into_any_element();
        };
        if self.presentation == EditorPresentation::Inline || self.is_large_file() {
            return root.into_any_element();
        }
        let Some(notice) =
            crate::render_language_plugin_notice(language, &self.language_notice_tokens, cx)
        else {
            return root.into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(notice)
            .child(div().flex_1().min_h(px(0.0)).child(root))
            .into_any_element()
    }
}

impl TextEditorView {
    fn reveal_changed_caret(&mut self, window: &mut Window) {
        let Some(bounds) = self.content_bounds else {
            return;
        };
        let caret_state = (self.buffer.version(), self.cursor.selection().head);
        let secondary = self.find_work.horizontal_reveal.take().filter(|offset| {
            self.secondary_cursors
                .iter()
                .any(|cursor| cursor.selection().head == *offset)
        });
        if secondary.is_none() && self.last_revealed_caret == Some(caret_state) {
            return;
        }
        self.last_revealed_caret = Some(caret_state);
        let offset = secondary.unwrap_or(caret_state.1);
        if self.selection_drag.is_none()
            && let Ok(position) = self.buffer.offset_to_line_col(offset)
        {
            let rows = self.display_rows();
            let index = rows.for_byte(position.line, position.column).map(|v| v.0);
            if let Some(index) = index {
                self.reveal_display_row(index);
            }
        }
        // Only edits and caret movement reveal text. Repaints after manual scrolling
        // must not pull the viewport back to an unchanged selection.
        let caret = self.bounds_for_byte_offset(offset, bounds, window);
        let left =
            bounds.left() + px(self.visible_gutter_width() + self.visible_content_padding_x());
        let right = bounds.right() - px(CM_SCROLLBAR_TRACK_WIDTH + CM_CURSOR_WIDTH);
        if right <= left {
            return;
        }
        if caret.left() < left {
            self.viewport.scroll_x_px += f32::from(caret.left() - left);
        } else if caret.left() > right {
            self.viewport.scroll_x_px += f32::from(caret.left() - right);
        }
        self.viewport
            .clamp_horizontal(self.max_horizontal_scroll_px());
    }

    fn render_vertical_scrollbar(
        &self,
        editor: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let geometry = editor_scrollbar_geometry(
            self.viewport.height_px,
            self.viewport
                .scrollable_height(self.document_row_count(), self.metrics.line_height),
            self.viewport.scroll_y_px,
        )?;
        let drag_state = EditorScrollbarDragState {
            editor,
            grab_offset_y: Rc::new(Cell::new(0.0)),
        };

        Some(
            div()
                .id("oxideterm-gpui-editor-scrollbar")
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .w(px(CM_SCROLLBAR_TRACK_WIDTH))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        // Clicking the track centers the thumb at the pointer
                        // so large documents can be traversed in one action.
                        this.scroll_from_scrollbar_pointer(
                            event.position.y,
                            geometry.thumb_height / 2.0,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .id("oxideterm-gpui-editor-scrollbar-thumb")
                        .absolute()
                        .right(px(CM_SCROLLBAR_THUMB_RIGHT_INSET))
                        .top(px(geometry.thumb_top))
                        .w(px(CM_SCROLLBAR_THUMB_WIDTH))
                        .h(px(geometry.thumb_height))
                        .rounded(px(CM_SCROLLBAR_THUMB_RADIUS))
                        .bg(rgba(
                            (self.appearance.muted_text_hex << 8) | CM_SCROLLBAR_THUMB_ALPHA,
                        ))
                        .cursor(CursorStyle::OpenHand)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_drag(drag_state, |drag, position, _window, cx| {
                            drag.grab_offset_y.set(f32::from(position.y));
                            cx.new(|_| EmptyView)
                        })
                        .on_drag_move::<EditorScrollbarDragState>(|event, _window, cx| {
                            let drag = event.drag(cx).clone();
                            let pointer_y = event.event.position.y;
                            let grab_offset_y = drag.grab_offset_y.get();
                            drag.editor.update(cx, |this, cx| {
                                this.scroll_from_scrollbar_pointer(pointer_y, grab_offset_y, cx);
                            });
                            cx.stop_propagation();
                        }),
                )
                .into_any_element(),
        )
    }

    fn scroll_from_scrollbar_pointer(
        &mut self,
        pointer_y: gpui::Pixels,
        grab_offset_y: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.content_bounds else {
            return;
        };
        let Some(geometry) = editor_scrollbar_geometry(
            self.viewport.height_px,
            self.viewport
                .scrollable_height(self.document_row_count(), self.metrics.line_height),
            self.viewport.scroll_y_px,
        ) else {
            return;
        };
        let thumb_top = f32::from(pointer_y - bounds.origin.y) - grab_offset_y;
        let scroll_y = editor_scroll_y_for_thumb_top(thumb_top, geometry);
        if (self.viewport.scroll_y_px - scroll_y).abs() > f32::EPSILON {
            self.scroll_origin = super::EditorScrollOrigin::User;
            self.viewport.scroll_y_px = scroll_y;
            cx.notify();
        }
    }

    fn render_horizontal_scrollbar(
        &self,
        editor: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let geometry = editor_horizontal_scrollbar_geometry(
            self.horizontal_viewport_width_px(),
            self.horizontal_document_width_px(),
            self.viewport.scroll_x_px,
        )?;
        let drag_state = EditorHorizontalScrollbarDragState {
            editor,
            grab_offset_x: Rc::new(Cell::new(0.0)),
        };

        Some(
            div()
                .id("oxideterm-gpui-editor-horizontal-scrollbar")
                .absolute()
                .left(px(self.visible_gutter_width()))
                .right_0()
                .bottom_0()
                .h(px(CM_SCROLLBAR_TRACK_WIDTH))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        // Track clicks center the thumb so distant columns stay one action away.
                        this.scroll_from_horizontal_scrollbar_pointer(
                            event.position.x,
                            geometry.thumb_width / 2.0,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .id("oxideterm-gpui-editor-horizontal-scrollbar-thumb")
                        .absolute()
                        .left(px(geometry.thumb_left))
                        .bottom(px(CM_SCROLLBAR_THUMB_RIGHT_INSET))
                        .w(px(geometry.thumb_width))
                        .h(px(CM_SCROLLBAR_THUMB_WIDTH))
                        .rounded(px(CM_SCROLLBAR_THUMB_RADIUS))
                        .bg(rgba(
                            (self.appearance.muted_text_hex << 8) | CM_SCROLLBAR_THUMB_ALPHA,
                        ))
                        .cursor(CursorStyle::OpenHand)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_drag(drag_state, |drag, position, _window, cx| {
                            drag.grab_offset_x.set(f32::from(position.x));
                            cx.new(|_| EmptyView)
                        })
                        .on_drag_move::<EditorHorizontalScrollbarDragState>(
                            |event, _window, cx| {
                                let drag = event.drag(cx).clone();
                                let pointer_x = event.event.position.x;
                                let grab_offset_x = drag.grab_offset_x.get();
                                drag.editor.update(cx, |this, cx| {
                                    this.scroll_from_horizontal_scrollbar_pointer(
                                        pointer_x,
                                        grab_offset_x,
                                        cx,
                                    );
                                });
                                cx.stop_propagation();
                            },
                        ),
                )
                .into_any_element(),
        )
    }

    fn scroll_from_horizontal_scrollbar_pointer(
        &mut self,
        pointer_x: gpui::Pixels,
        grab_offset_x: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.content_bounds else {
            return;
        };
        let Some(geometry) = editor_horizontal_scrollbar_geometry(
            self.horizontal_viewport_width_px(),
            self.horizontal_document_width_px(),
            self.viewport.scroll_x_px,
        ) else {
            return;
        };
        let track_left = bounds.origin.x + px(self.visible_gutter_width());
        let thumb_left = f32::from(pointer_x - track_left) - grab_offset_x;
        let scroll_x = editor_scroll_x_for_thumb_left(thumb_left, geometry);
        if (self.viewport.scroll_x_px - scroll_x).abs() > f32::EPSILON {
            self.viewport.scroll_x_px = scroll_x;
            cx.notify();
        }
    }

    fn render_row(
        &self,
        display_index: usize,
        display_row: DisplayRow,
        row_context: &RenderRowContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if matches!(
            &*self.display_rows(),
            super::wrap::DisplayRows::Unwrapped(_)
        ) && let Some(segments) = self.line_segments(display_row.line)
        {
            let first = segments.at_x(self.viewport.scroll_x_px).saturating_sub(1);
            let last = (segments
                .at_x(self.viewport.scroll_x_px + self.horizontal_viewport_width_px())
                + 1)
            .min(segments.starts.len() - 1);
            let origin = segments.starts[first];
            let text = self.segment_text(display_row.line, origin.byte, segments.end(last));
            return self.render_row_with_text(
                display_index,
                display_row,
                &text,
                origin,
                row_context,
                window,
                cx,
            );
        }
        let len = self.buffer.line_end_offset(display_row.line).unwrap().0
            - self.buffer.line_start_offset(display_row.line).unwrap().0;
        let range = self.display_rows().byte_range(display_row, len);
        if range.len() != len {
            let text = self.segment_text(display_row.line, range.start, range.end);
            return self.render_row_with_text(
                display_index,
                display_row,
                &text,
                super::segments::SegmentOrigin {
                    byte: range.start,
                    ..Default::default()
                },
                row_context,
                window,
                cx,
            );
        }
        self.buffer
            .with_line_text(display_row.line, |line_text| {
                self.render_row_with_text(
                    display_index,
                    display_row,
                    line_text,
                    super::segments::SegmentOrigin::default(),
                    row_context,
                    window,
                    cx,
                )
            })
            .unwrap_or_else(|| div().h(px(self.metrics.line_height)).w_full())
    }

    fn render_row_with_text(
        &self,
        display_index: usize,
        display_row: DisplayRow,
        line_text: &str,
        origin: super::segments::SegmentOrigin,
        row_context: &RenderRowContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = display_row.line;
        let line_start = self
            .buffer
            .line_start_offset(line)
            .unwrap_or(BufferOffset::ZERO)
            .0;
        let line_end = self
            .buffer
            .line_end_offset(line)
            .unwrap_or(BufferOffset::ZERO)
            .0;
        let cursor_position = self
            .buffer
            .offset_to_line_col(self.cursor.selection().head)
            .ok()
            .filter(|position| position.line == line);
        let is_current_line =
            cursor_position.is_some() && row_context.multiline_selected_lines.is_empty();
        let ranges = &row_context.multiline_selected_lines;
        let is_selected_line = ranges
            .get(ranges.partition_point(|r| r.end <= line))
            .is_some_and(|r| r.contains(&line));
        let show_cursor = row_context.primary_caret_display_index == Some(display_index)
            && cursor_position.is_some_and(|position| {
                position.column >= origin.byte && position.column <= origin.byte + line_text.len()
            });
        let line_height = self.metrics.line_height;
        let gutter_width = self.visible_gutter_width();
        let content_left = self.visible_content_padding_x() - self.viewport.scroll_x_px + origin.x;
        let row_display = display_row;
        let segment_text = line_text;
        let cursor_byte_column = cursor_position
            .filter(|_| show_cursor)
            .map(|position| position.column.saturating_sub(origin.byte));
        let segment_range =
            (line_start + origin.byte)..(line_start + origin.byte + line_text.len()).min(line_end);
        let selection_ranges = if row_context.selections.is_empty() {
            Vec::new()
        } else {
            self.selection_rects_for_line(
                &row_context.selections,
                &segment_text,
                segment_range.clone(),
            )
        };
        let find_ranges = self.find_rects_for_line(segment_text, segment_range.clone());
        let bracket_ranges = row_context
            .matching_bracket_pair
            .as_ref()
            .map(|pair| self.bracket_rects_for_line(pair, &segment_text, segment_range.clone()))
            .unwrap_or_default();
        let indent_guides = self
            .indentation_marker_columns(display_row, &row_context.indentation_columns_by_line)
            .into_iter()
            .filter_map(|column| column.checked_sub(origin.column))
            .collect::<Vec<_>>();
        let composition = self.marked_text.as_ref().and_then(|marked| {
            // Only the following row owns composition at a wrap boundary.
            let owns_start = segment_range.contains(&marked.range.start.0)
                || (marked.range.start.0 == segment_range.end && segment_range.end == line_end);
            let start = marked
                .range
                .start
                .0
                .clamp(segment_range.start, segment_range.end)
                - segment_range.start;
            let end = marked
                .range
                .end
                .0
                .clamp(segment_range.start, segment_range.end)
                - segment_range.start;
            (owns_start || start < end).then(|| {
                let text = if owns_start { marked.text.as_str() } else { "" };
                RowComposition {
                    source: start..end,
                    text,
                    caret: start + super::input::utf16_index_to_byte(text, marked.selection.end),
                }
            })
        });
        let heads = &row_context.heads;
        let first = heads.partition_point(|&b| b < segment_range.start);
        let secondary_heads = heads[first..]
            .iter()
            .take_while(|&&b| b < segment_range.end || (b == line_end && b == segment_range.end))
            .map(|&byte| byte - segment_range.start)
            .collect::<Vec<_>>();
        let needs_shaped_coordinates = !secondary_heads.is_empty()
            || cursor_byte_column.is_some()
            || composition.is_some()
            || !selection_ranges.is_empty()
            || !find_ranges.is_empty()
            || !bracket_ranges.is_empty()
            || !indent_guides.is_empty();
        // Shape once and use the same glyph positions for every visible
        // overlay. Fixed cell widths diverge under font fallback.
        let composed = composition.as_ref().map(|mark| {
            let mut text = segment_text.to_owned();
            text.replace_range(mark.source.clone(), mark.text);
            text
        });
        let displayed = DisplayedLine::new(
            composed.as_deref().unwrap_or(segment_text),
            self.settings.highlight_special_chars,
        );
        let coordinate_line = (needs_shaped_coordinates || !displayed.controls.is_empty())
            .then(|| self.layout_render_line(&displayed.text, window));
        let display_byte = |byte, after| {
            displayed.display_byte(
                composition
                    .as_ref()
                    .map_or(byte, |mark| mark.display_byte(byte, after)),
            )
        };
        let cursor_x = cursor_byte_column.map(|byte| {
            let byte = displayed.display_byte(composition.as_ref().map_or(byte, |mark| mark.caret));
            f32::from(coordinate_line.as_ref().unwrap().x_for_index(byte))
        });
        let shaped_rects = |ranges: Vec<Range<usize>>, empty_range_width: f32| {
            if ranges.is_empty() {
                return Vec::new();
            }
            let coordinate_line = coordinate_line
                .as_ref()
                .expect("overlay ranges require shaped coordinates");
            ranges
                .into_iter()
                .filter_map(|range| {
                    let start = display_byte(range.start, true);
                    let end = display_byte(range.end, false);
                    if !range.is_empty() && start >= end {
                        return None;
                    }
                    let start = f32::from(coordinate_line.x_for_index(start));
                    let end = f32::from(coordinate_line.x_for_index(end));
                    let minimum_width = if range.is_empty() {
                        empty_range_width
                    } else {
                        CM_CURSOR_WIDTH
                    };
                    Some((start, (end - start).max(minimum_width)))
                })
                .collect::<Vec<_>>()
        };
        let selection_rects = shaped_rects(selection_ranges, self.metrics.char_width);
        let find_rects = shaped_rects(find_ranges, CM_CURSOR_WIDTH);
        let bracket_rects = shaped_rects(bracket_ranges, CM_CURSOR_WIDTH);
        let foldable = display_row
            .is_first
            .then(|| self.foldable_range_starting_at(line))
            .flatten();
        let folded = display_row.is_folded_header;
        let row = div()
            .relative()
            .h(px(line_height))
            .flex_shrink_0()
            .w_full()
            .flex()
            .items_center()
            .bg(
                if is_selected_line && self.presentation == EditorPresentation::Document {
                    rgba((self.appearance.accent_hex << 8) | CM_SELECTED_LINE_ACCENT_ALPHA)
                } else if is_current_line
                    && self.settings.highlight_current_line
                    && self.presentation == EditorPresentation::Document
                {
                    rgba((self.appearance.accent_hex << 8) | CM_ACTIVE_LINE_ACCENT_ALPHA)
                } else {
                    rgba(self.appearance.background_hex << 8)
                },
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.context_menu = None;
                    window.focus(&this.focus_handle, cx);
                    this.activate_caret_blink(cx);
                    if let Some(offset) = this.hit_test_text(
                        event.position,
                        window,
                        event.click_count == 2 && !event.modifiers.alt && !event.modifiers.shift,
                    ) {
                        if (event.modifiers.secondary(cx) || event.modifiers.control)
                            && !event.modifiers.alt
                            && !event.modifiers.shift
                            && this.modified_word_click(offset, window, cx)
                        {
                            cx.stop_propagation();
                            return;
                        }
                        if event.modifiers.alt {
                            this.add_cursor_at(offset, cx);
                        } else if event.click_count >= 2 && !event.modifiers.shift {
                            let range = if event.click_count == 2 {
                                this.buffer.word_selection(offset)
                            } else {
                                let line = row_display.line;
                                super::TextRange::new(
                                    this.buffer.line_start_offset(line).unwrap_or(offset),
                                    this.buffer
                                        .line_start_offset(line + 1)
                                        .unwrap_or(BufferOffset(this.buffer.len())),
                                )
                            };
                            this.start_selection_drag(range.start, range.end, cx);
                        } else {
                            let anchor = if event.modifiers.shift {
                                this.cursor.selection().anchor
                            } else {
                                offset
                            };
                            this.start_selection_drag(anchor, offset, cx);
                        }
                    } else {
                        let raw_column = row_display.start_col
                            + this.visual_column_for_window_x(event.position.x);
                        this.place_cursor_on_line(row_display.line, raw_column, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    this.activate_caret_blink(cx);
                    // Match browser editor behavior: opening the context menu
                    // over a selection must not collapse that selection first.
                    this.open_context_menu(event.position, cx);
                    cx.stop_propagation();
                }),
            );

        // Keep horizontally scrolled document paint inside the content area so
        // text and overlays never pass underneath the fixed gutter.
        let mut content = div()
            .absolute()
            .left(px(gutter_width))
            .right_0()
            .top_0()
            .h(px(line_height))
            .overflow_hidden();

        for column in indent_guides {
            let byte_column = byte_column_for_visual_column(segment_text, column);
            let left = content_left
                + f32::from(
                    coordinate_line
                        .as_ref()
                        .expect("indent guides require shaped coordinates")
                        .x_for_index(display_byte(byte_column, true)),
                );
            content = content.child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(left))
                    .w(px(CM_INDENT_GUIDE_WIDTH))
                    .h(px(line_height))
                    .bg(rgba(
                        (self.appearance.muted_text_hex << 8) | CM_INDENT_GUIDE_ALPHA,
                    )),
            );
        }

        let row_offset = segment_range.start;
        for (index, (start_x, width)) in find_rects.into_iter().enumerate() {
            let left = content_left + start_x;
            content = content.child(
                div()
                    .debug_selector(move || format!("editor-find-{row_offset}-{index}"))
                    .absolute()
                    .top(px(line_height * 0.16))
                    .left(px(left))
                    .w(px(width))
                    .h(px(line_height * 0.68))
                    .rounded(px(CM_SELECTION_RADIUS))
                    .bg(rgba(
                        (self.appearance.accent_hex << 8) | CM_SEARCH_MATCH_ACCENT_ALPHA,
                    ))
                    .border_1()
                    .border_color(rgba(
                        (self.appearance.accent_hex << 8) | CM_SEARCH_MATCH_OUTLINE_ALPHA,
                    )),
            );
        }

        for (start_x, width) in selection_rects {
            let left = content_left + start_x;
            content = content.child(
                div()
                    .absolute()
                    // Keep adjacent visual rows connected like a native editor selection.
                    .top(px(0.0))
                    .left(px(left))
                    .w(px(width))
                    .h(px(line_height))
                    .bg(rgba(
                        (self.appearance.accent_hex << 8) | CM_SELECTION_ACCENT_ALPHA,
                    )),
            );
        }

        for (start_x, width) in bracket_rects {
            // Give the bracket glyph 1px horizontal breathing room and use a soft
            // translucent fill + subtle outline instead of a full-opacity box.
            let left = content_left + start_x - 1.0;
            content = content.child(
                div()
                    .absolute()
                    .top(px(line_height * 0.08))
                    .left(px(left))
                    .w(px(width + 2.0))
                    .h(px(line_height * 0.84))
                    .rounded(px(3.0))
                    .bg(rgba((self.appearance.accent_hex << 8) | 0x20))
                    .border_1()
                    .border_color(rgba((self.appearance.accent_hex << 8) | 0x58)),
            );
        }

        for head in secondary_heads {
            let x = coordinate_line
                .as_ref()
                .unwrap()
                .x_for_index(display_byte(head, true));
            content = content.child(self.render_cursor_at(content_left + f32::from(x)));
        }
        if let Some(cursor_x) = cursor_x {
            let left = content_left + cursor_x;
            content = content.child(self.render_cursor_at(left));
        }

        content = content.child(
            div()
                .absolute()
                .top_0()
                .left(px(content_left))
                .h(px(line_height))
                .flex()
                .items_center()
                .child(self.render_line_text(
                    line,
                    &segment_text,
                    segment_range,
                    composition.as_ref(),
                    &displayed,
                    coordinate_line.as_ref(),
                    folded,
                    window,
                )),
        );

        row.child(content)
            .when(self.presentation == EditorPresentation::Document, |row| {
                row.child(self.render_gutter(
                    display_row,
                    line_height,
                    gutter_width,
                    cursor_position.is_some(),
                    is_selected_line,
                    foldable,
                    folded,
                    cx,
                ))
            })
    }

    fn render_gutter(
        &self,
        display_row: DisplayRow,
        line_height: f32,
        gutter_width: f32,
        is_current_line: bool,
        is_selected_line: bool,
        foldable: Option<super::FoldRange>,
        folded: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = display_row.line;
        let text_hex =
            if is_current_line && display_row.is_first && self.settings.highlight_current_line {
                self.appearance.background_hex
            } else if is_selected_line {
                self.appearance.text_hex
            } else {
                self.appearance.muted_text_hex
            };
        let mut fold_icon = div()
            .w(px(CM_FOLD_ICON_WIDTH))
            .h(px(line_height))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgba((text_hex << 8) | CM_FOLD_MARKER_ALPHA));
        if foldable.is_some() {
            fold_icon = fold_icon
                .cursor_pointer()
                .child(if folded {
                    CM_FOLD_CLOSED_ICON
                } else {
                    CM_FOLD_OPEN_ICON
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                        this.toggle_fold_at_line(line, cx);
                        cx.stop_propagation();
                    }),
                );
        }

        div()
            .absolute()
            .left_0()
            .top_0()
            .h(px(line_height))
            .w(px(gutter_width))
            .flex()
            .items_center()
            .justify_end()
            .pr(px(self.metrics.gutter_padding_x))
            .bg(
                if is_current_line && display_row.is_first && self.settings.highlight_current_line {
                    rgba((self.appearance.accent_hex << 8) | CM_ACTIVE_GUTTER_ACCENT_ALPHA)
                } else if is_selected_line {
                    gpui::ColorExt::blend(
                        &self.editor_panel_background(self.appearance.gutter_background_hex),
                        &rgba((self.appearance.accent_hex << 8) | CM_SELECTED_LINE_ACCENT_ALPHA),
                    )
                } else {
                    self.editor_panel_background(self.appearance.gutter_background_hex)
                },
            )
            .text_color(rgb(text_hex))
            .child(fold_icon)
            .child(if display_row.is_first {
                (line + 1).to_string()
            } else {
                String::new()
            })
    }

    fn open_context_menu(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.context_menu = Some(super::EditorContextMenu {
            x: f32::from(position.x),
            y: f32::from(position.y),
        });
        cx.notify();
    }

    fn render_context_menu(
        &self,
        menu: super::EditorContextMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let viewport = window.viewport_size();
        let menu_width = [
            self.context_menu_labels.copy.as_str(),
            self.context_menu_labels.cut.as_str(),
            self.context_menu_labels.paste.as_str(),
            self.context_menu_labels.select_all.as_str(),
        ]
        .into_iter()
        .map(|label| (oxideterm_gpui_ui::estimate_text_width(label, 12.0) + 56.0).ceil())
        .fold(CM_CONTEXT_MENU_WIDTH, f32::max)
        .clamp(CM_CONTEXT_MENU_WIDTH, 280.0);
        let x = menu
            .x
            .min(f32::from(viewport.width) - menu_width - 8.0)
            .max(8.0);
        let y = menu
            .y
            .min(
                f32::from(viewport.height)
                    - CM_CONTEXT_MENU_ITEM_HEIGHT * 4.0
                    - CM_CONTEXT_MENU_PADDING * 2.0
                    - 8.0,
            )
            .max(8.0);
        let has_selection = self.has_primary_or_secondary_selection();
        let can_edit = !self.read_only;
        let modern = self.language_notice_tokens.is_modern_shell();
        let popup_radius = if modern {
            self.language_notice_tokens.radii.modern_menu()
        } else {
            self.language_notice_tokens.radii.lg
        };
        let popup = div()
            .w(px(menu_width))
            .p(px(CM_CONTEXT_MENU_PADDING))
            .rounded(px(popup_radius))
            .when(modern, |menu| menu.clip_rounded())
            .border_1()
            .border_color(rgba((self.appearance.border_hex << 8) | 0x99))
            .bg(rgba((self.appearance.gutter_background_hex << 8) | 0xf2))
            .font_family(oxideterm_gpui_ui::tauri_ui_font_family(""))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow_for_color(
                self.appearance.gutter_background_hex,
            ))
            .child(self.render_context_menu_item(
                "lucide/copy.svg",
                self.context_menu_labels.copy.clone(),
                has_selection,
                cx.listener(|this, _event, _window, cx| {
                    this.copy_selection_to_clipboard(cx);
                    this.context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            ))
            .child(self.render_context_menu_item(
                "lucide/scissors.svg",
                self.context_menu_labels.cut.clone(),
                has_selection && can_edit,
                cx.listener(|this, _event, _window, cx| {
                    this.cut_selection_to_clipboard(cx);
                    this.context_menu = None;
                    cx.stop_propagation();
                }),
            ))
            .child(self.render_context_menu_item(
                "lucide/clipboard-paste.svg",
                self.context_menu_labels.paste.clone(),
                can_edit,
                cx.listener(|this, _event, _window, cx| {
                    this.paste_from_clipboard(cx);
                    this.context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            ))
            .child(self.render_context_menu_item(
                "lucide/check-square.svg",
                self.context_menu_labels.select_all.clone(),
                !self.buffer.is_empty(),
                cx.listener(|this, _event, _window, cx| {
                    this.select_all(cx);
                    this.context_menu = None;
                    cx.stop_propagation();
                }),
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .into_any_element();

        div()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, _window, cx| {
                    this.context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(gpui::point(px(x), px(y)))
                        .position_mode(AnchoredPositionMode::Window)
                        .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                            &self.language_notice_tokens,
                            "editor-context-menu-motion",
                            div().child(popup),
                            -4.0,
                            gpui::point(0.0, 0.0),
                        )),
                )
                .with_priority(CM_CONTEXT_MENU_Z),
            )
    }

    fn render_context_menu_item(
        &self,
        icon_path: &'static str,
        label: String,
        enabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let text_hex = self.appearance.text_hex;
        div()
            .h(px(CM_CONTEXT_MENU_ITEM_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .rounded(px(if self.language_notice_tokens.is_modern_shell() {
                self.language_notice_tokens.radii.modern_row()
            } else {
                self.language_notice_tokens.radii.sm
            }))
            .text_size(px(12.0))
            .text_color(rgb(text_hex))
            .opacity(if enabled { 1.0 } else { 0.45 })
            .when(enabled, |this| {
                this.cursor_pointer()
                    .hover(|style| style.bg(rgba((self.appearance.selection_hex << 8) | 0xb3)))
                    .on_mouse_down(MouseButton::Left, listener)
            })
            .child(
                svg()
                    .path(icon_path)
                    .size(px(13.0))
                    .flex_none()
                    .text_color(rgba((text_hex << 8) | 0xd9)),
            )
            .child(div().flex_1().min_w_0().truncate().child(label))
    }

    fn layout_render_line(&self, text: &str, window: &Window) -> std::sync::Arc<gpui::LineLayout> {
        window.text_system().layout_line(
            text,
            px(self.metrics.font_size),
            &[gpui::TextRun {
                len: text.len(),
                font: editor_code_font(
                    &self.appearance.font_family,
                    self.appearance.font_fallback_family.as_deref(),
                    self.appearance.font_weight,
                ),
                color: rgb(self.appearance.text_hex).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            }],
            None,
        )
    }

    fn render_line_text(
        &self,
        line: usize,
        line_text: &str,
        line_range: Range<usize>,
        composition: Option<&RowComposition<'_>>,
        displayed: &DisplayedLine<'_>,
        coordinate_line: Option<&std::sync::Arc<gpui::LineLayout>>,
        folded: bool,
        window: &Window,
    ) -> Div {
        let segment_start = line_range.start;
        let mut row = div().relative().flex().items_center();
        let chunks = self.highlighted_line_chunks(line, line_text, line_range);
        let mut colors = Vec::new();
        let mut markers = displayed.controls.iter().peekable();
        let mut add_color = |range: Range<usize>, color| {
            let mut append = |len, color| {
                colors.push(gpui::DecorationRun {
                    len: len as u32,
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                })
            };
            let mut start = range.start;
            while let Some(marker) = markers.next_if(|m| m.source.start < range.end) {
                if start < marker.source.start {
                    append(marker.source.start - start, rgb(color).into());
                }
                append(
                    CONTROL_MARKER.len(),
                    rgba((self.appearance.muted_text_hex << 8) | CM_SPECIAL_CHAR_ALPHA).into(),
                );
                start = marker.source.end;
            }
            if start < range.end {
                append(range.end - start, rgb(color).into());
            }
        };
        let layout = if let Some(mark) = composition {
            let layout = coordinate_line
                .expect("composition has a displayed layout")
                .clone();
            for chunk in chunks.iter().take_while(|c| c.start < mark.source.start) {
                add_color(chunk.start..chunk.end.min(mark.source.start), chunk.color);
            }
            if !mark.text.is_empty() {
                let end = mark.source.start + mark.text.len();
                add_color(mark.source.start..end, self.appearance.accent_hex);
                let left = layout.x_for_index(displayed.display_byte(mark.source.start));
                let right = layout.x_for_index(displayed.display_byte(end));
                row = row.child(
                    div()
                        .absolute()
                        .debug_selector(move || format!("editor-preedit-{segment_start}"))
                        .left(left)
                        .top(px(self.metrics.line_height * 0.85))
                        .w(right - left)
                        .h(px(1.))
                        .bg(rgb(self.appearance.accent_hex)),
                );
            }
            for chunk in chunks.iter().filter(|c| c.end > mark.source.end) {
                let start = mark.display_byte(chunk.start.max(mark.source.end), true);
                let end = mark.display_byte(chunk.end, true);
                add_color(start..end, chunk.color);
            }
            layout
        } else if let Some(first) = chunks.first() {
            for chunk in chunks.iter() {
                add_color(chunk.start..chunk.end, chunk.color);
            }
            if displayed.controls.is_empty() {
                first
                    .layout
                    .get_or_init(|| {
                        coordinate_line
                            .cloned()
                            .unwrap_or_else(|| self.layout_render_line(line_text, window))
                    })
                    .clone()
            } else {
                coordinate_line
                    .expect("control markers have a displayed layout")
                    .clone()
            }
        } else {
            return self.append_fold_token(row, folded);
        };
        let width = layout.width;
        let height = px(self.metrics.line_height);
        let canvas = gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if let Err(error) = layout.paint(
                    bounds.origin,
                    height,
                    gpui::TextAlign::Left,
                    None,
                    &colors,
                    window,
                    cx,
                ) {
                    use std::sync::atomic::{AtomicUsize, Ordering};

                    // A failed glyph can recur on every row and frame. Let the next
                    // normal repaint retry without flooding the log or forcing a redraw.
                    static PAINT_FAILURES: AtomicUsize = AtomicUsize::new(0);
                    let failures = PAINT_FAILURES
                        .fetch_add(1, Ordering::Relaxed)
                        .wrapping_add(1);
                    if failures.is_power_of_two() {
                        tracing::warn!(%error, failures, "Editor text painting failed");
                    }
                }
            },
        )
        .w(width)
        .h(height)
        .flex_none();
        self.append_fold_token(row.child(canvas), folded)
    }

    fn append_fold_token(&self, row: Div, folded: bool) -> Div {
        if !folded {
            return row;
        }
        row.child(
            div()
                .text_color(rgba(
                    (self.appearance.muted_text_hex << 8) | CM_FOLD_TOKEN_ALPHA,
                ))
                .child(CM_FOLDED_TOKEN.to_string()),
        )
    }

    fn prepare_render_row_context(
        &self,
        display_rows: &super::wrap::DisplayRows,
        visible_rows: &[DisplayRow],
        show_caret: bool,
    ) -> RenderRowContext {
        let primary_caret_display_index = show_caret
            .then(|| {
                self.buffer
                    .offset_to_line_col(self.cursor.selection().head)
                    .ok()
                    .and_then(|position| {
                        display_rows
                            .for_byte(position.line, position.column)
                            .map(|v| v.0)
                    })
            })
            .flatten();
        let mut heads = if show_caret {
            self.secondary_cursors
                .iter()
                .map(|c| c.selection().head.0)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        heads.sort_unstable();
        let selections = self.active_selections();
        let multiline_selected_lines = selections
            .iter()
            .filter_map(|selection| {
                let range = selection.range();
                let start = self.buffer.offset_to_line_col(range.start).ok()?;
                let end = self.buffer.offset_to_line_col(range.end).ok()?;
                // A selection ending at column zero does not include that final line.
                (start.line < end.line)
                    .then_some(start.line..end.line + usize::from(end.column > 0))
            })
            .collect();
        RenderRowContext {
            heads,
            multiline_selected_lines,
            // Selection ordering and bracket matching depend on editor state,
            // not on the row, so compute them once for the current frame.
            selections,
            matching_bracket_pair: self.matching_bracket_pair(),
            indentation_columns_by_line: visible_indentation_columns(
                &self.structure_cache,
                visible_rows,
                self.settings.indentation_markers,
            ),
            primary_caret_display_index,
        }
    }

    fn indentation_marker_columns(
        &self,
        display_row: DisplayRow,
        columns_by_line: &BTreeMap<usize, Vec<usize>>,
    ) -> Vec<usize> {
        if !self.settings.indentation_markers {
            return Vec::new();
        }
        let Some(columns) = columns_by_line.get(&display_row.line) else {
            return Vec::new();
        };
        columns
            .iter()
            .copied()
            .filter(|column| *column >= display_row.start_col && *column < display_row.end_col)
            .map(|column| column - display_row.start_col)
            .collect()
    }

    fn render_placeholder(&self) -> Option<Div> {
        let placeholder = self.settings.placeholder.as_deref()?;
        if !self.buffer.is_empty() || placeholder.is_empty() {
            return None;
        }
        let content_left = self.visible_content_padding_x() - self.viewport.scroll_x_px;
        Some(
            div()
                .absolute()
                .left(px(self.visible_gutter_width()))
                .right_0()
                .top_0()
                .h(px(self.metrics.line_height))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left(px(content_left))
                        .h(px(self.metrics.line_height))
                        .flex()
                        .items_center()
                        .text_color(rgba(
                            (self.appearance.muted_text_hex << 8) | CM_PLACEHOLDER_ALPHA,
                        ))
                        .child(placeholder.to_string()),
                ),
        )
    }

    fn selection_rects_for_line(
        &self,
        selections: &[Selection],
        line_text: &str,
        line_range: Range<usize>,
    ) -> Vec<Range<usize>> {
        if selections.is_empty() {
            return Vec::new();
        }
        let first = selections.partition_point(|s| s.range().end.0 <= line_range.start);
        selections[first..]
            .iter()
            .take_while(|s| s.range().start.0 <= line_range.end)
            .copied()
            .filter_map(|selection| {
                selection_byte_range_for_line(selection, line_text, line_range.clone())
            })
            .collect()
    }

    fn find_rects_for_line(&self, line_text: &str, line_range: Range<usize>) -> Vec<Range<usize>> {
        let clip = |start, end| {
            selection_byte_range_for_line(
                Selection::new(BufferOffset(start), BufferOffset(end)),
                line_text,
                line_range.clone(),
            )
        };
        if self.find_work.pending {
            let painted = self.find_work.painted.borrow();
            let first = painted.partition_point(|range| range.end <= line_range.start);
            return painted[first..]
                .iter()
                .take_while(|range| range.start < line_range.end)
                .filter_map(|range| clip(range.start, range.end))
                .collect();
        }
        // Literal matches have equal byte lengths and regex matches do not
        // overlap, so both their starts and ends are ordered, including multiline hits.
        let first = self
            .find_matches
            .partition_point(|hit| hit.range.end.0 <= line_range.start);
        let mut painted = self
            .cache_visible_find_matches()
            .then(|| self.find_work.painted.borrow_mut());
        self.find_matches
            .iter()
            .skip(first)
            .take_while(|hit| hit.range.start.0 < line_range.end)
            .filter_map(|hit| {
                let range = hit.range.start.0..hit.range.end.0;
                if let Some(painted) = &mut painted
                    && painted.last() != Some(&range)
                {
                    painted.push(range.clone());
                }
                clip(range.start, range.end)
            })
            .collect()
    }

    fn bracket_rects_for_line(
        &self,
        pair: &BracketPair,
        line_text: &str,
        line_range: Range<usize>,
    ) -> Vec<Range<usize>> {
        [pair.open, pair.close]
            .into_iter()
            .filter_map(|offset| {
                selection_byte_range_for_line(
                    Selection::new(offset, BufferOffset(offset.0.saturating_add(1))),
                    line_text,
                    line_range.clone(),
                )
            })
            .collect()
    }

    fn render_cursor_at(&self, left: f32) -> Div {
        // Match CodeMirror/browser editor semantics: the caret is painted over
        // the line box and must never reserve horizontal layout space.
        div()
            .debug_selector(|| "editor-caret".into())
            .absolute()
            .top(px(self.metrics.line_height * 0.11))
            .left(px(left))
            .w(px(CM_CURSOR_WIDTH))
            .h(px(self.metrics.line_height * 0.78))
            .bg(rgb(self.appearance.accent_hex))
    }

    fn editor_background(&self, color: u32) -> gpui::Rgba {
        if self.transparent_background {
            rgba(color << 8)
        } else {
            rgb(color)
        }
    }

    fn editor_panel_background(&self, color: u32) -> gpui::Rgba {
        if self.transparent_background {
            // Tauri `[data-bg-active]` leaves CodeMirror's main scroller
            // transparent and keeps chrome at theme-bg-panel/40.
            rgba((color << 8) | 0x66)
        } else {
            rgb(color)
        }
    }

    pub(super) fn highlighted_line_chunks(
        &self,
        line: usize,
        line_text: &str,
        line_range: Range<usize>,
    ) -> std::sync::Arc<Vec<LineChunkSpec>> {
        let key = HighlightChunkCacheKey {
            buffer_version: self.buffer.version(),
            line,
            range_start: line_range.start,
            range_end: line_range.end,
        };
        if let Some(chunks) = self.highlight_chunk_cache.borrow_mut().get(&key) {
            return chunks;
        }

        let chunks = std::sync::Arc::new(self.build_highlighted_line_chunks(line_text, line_range));
        self.highlight_chunk_cache.borrow_mut().insert(key, chunks)
    }

    fn build_highlighted_line_chunks(
        &self,
        line_text: &str,
        line_range: Range<usize>,
    ) -> Vec<LineChunkSpec> {
        let mut chunks = Vec::new();
        let mut cursor = 0;
        let first = self
            .interim_colors
            .partition_point(|(range, _)| range.end <= line_range.start);
        let pending = self.interim_colors[first..]
            .iter()
            .take_while(|_| self.syntax_version.is_none())
            .take_while(|(range, _)| range.start < line_range.end)
            .map(|(range, color)| (range.clone(), *color));
        let parsed = self
            .highlight_spans
            .spans_in_range(line_range.clone())
            .map(|span| {
                (
                    span.range.start.0..span.range.end.0,
                    self.syntax_color(span.scope),
                )
            });
        for (range, color) in parsed.chain(pending) {
            let start = range.start.max(line_range.start) - line_range.start;
            let end = range.end.min(line_range.end) - line_range.start;
            let Some(highlight_range) = visible_highlight_range(start, end, cursor) else {
                continue;
            };
            if start > cursor {
                push_chunk(
                    &mut chunks,
                    line_text,
                    cursor,
                    start,
                    self.appearance.text_hex,
                );
            }
            push_chunk(
                &mut chunks,
                line_text,
                highlight_range.start,
                highlight_range.end,
                color,
            );
            cursor = cursor.max(end);
        }
        if cursor < line_text.len() {
            push_chunk(
                &mut chunks,
                line_text,
                cursor,
                line_text.len(),
                self.appearance.text_hex,
            );
        }
        chunks
    }

    fn syntax_color(&self, scope: SyntaxScope) -> u32 {
        match scope {
            SyntaxScope::Attribute => self.appearance.syntax_attribute_hex,
            SyntaxScope::Comment => self.appearance.syntax_comment_hex,
            SyntaxScope::Constant => self.appearance.syntax_constant_hex,
            SyntaxScope::Function => self.appearance.syntax_function_hex,
            SyntaxScope::Keyword => self.appearance.syntax_keyword_hex,
            SyntaxScope::Namespace | SyntaxScope::Type => self.appearance.syntax_type_hex,
            SyntaxScope::Number => self.appearance.syntax_number_hex,
            SyntaxScope::Operator | SyntaxScope::Punctuation => self.appearance.muted_text_hex,
            SyntaxScope::Property | SyntaxScope::Variable => self.appearance.syntax_variable_hex,
            SyntaxScope::String => self.appearance.syntax_string_hex,
        }
    }
}

fn editor_scrollbar_geometry(
    viewport_height: f32,
    document_height: f32,
    scroll_y: f32,
) -> Option<EditorScrollbarGeometry> {
    if viewport_height <= 0.0 || document_height <= viewport_height {
        return None;
    }
    let max_scroll_y = document_height - viewport_height;
    let minimum_thumb_height = CM_SCROLLBAR_MIN_THUMB_LENGTH.min(viewport_height);
    let thumb_height = (viewport_height / document_height * viewport_height)
        .clamp(minimum_thumb_height, viewport_height);
    let thumb_travel = (viewport_height - thumb_height).max(0.0);
    let thumb_top = scroll_y.clamp(0.0, max_scroll_y) / max_scroll_y * thumb_travel;
    Some(EditorScrollbarGeometry {
        viewport_height,
        max_scroll_y,
        thumb_height,
        thumb_top,
    })
}

fn editor_scroll_y_for_thumb_top(thumb_top: f32, geometry: EditorScrollbarGeometry) -> f32 {
    let thumb_travel = (geometry.viewport_height - geometry.thumb_height).max(0.0);
    if thumb_travel <= 0.0 {
        return 0.0;
    }
    thumb_top.clamp(0.0, thumb_travel) / thumb_travel * geometry.max_scroll_y
}

fn editor_horizontal_scrollbar_geometry(
    viewport_width: f32,
    document_width: f32,
    scroll_x: f32,
) -> Option<EditorHorizontalScrollbarGeometry> {
    if viewport_width <= 0.0 || document_width <= viewport_width {
        return None;
    }
    let max_scroll_x = document_width - viewport_width;
    let minimum_thumb_width = CM_SCROLLBAR_MIN_THUMB_LENGTH.min(viewport_width);
    let thumb_width = (viewport_width / document_width * viewport_width)
        .clamp(minimum_thumb_width, viewport_width);
    let thumb_travel = (viewport_width - thumb_width).max(0.0);
    let thumb_left = scroll_x.clamp(0.0, max_scroll_x) / max_scroll_x * thumb_travel;
    Some(EditorHorizontalScrollbarGeometry {
        viewport_width,
        max_scroll_x,
        thumb_width,
        thumb_left,
    })
}

fn editor_scroll_x_for_thumb_left(
    thumb_left: f32,
    geometry: EditorHorizontalScrollbarGeometry,
) -> f32 {
    let thumb_travel = (geometry.viewport_width - geometry.thumb_width).max(0.0);
    if thumb_travel <= 0.0 {
        return 0.0;
    }
    thumb_left.clamp(0.0, thumb_travel) / thumb_travel * geometry.max_scroll_x
}

fn visible_highlight_range(
    start: usize,
    end: usize,
    already_rendered_until: usize,
) -> Option<Range<usize>> {
    // Tree-sitter captures can overlap parent and child nodes. The renderer is
    // linear, so every later span must be clipped to text that is not already
    // emitted for this visual line segment.
    let start = start.max(already_rendered_until);
    (start < end).then_some(start..end)
}

fn push_chunk(
    chunks: &mut Vec<LineChunkSpec>,
    line_text: &str,
    start: usize,
    end: usize,
    color: u32,
) {
    if start >= end || start >= line_text.len() {
        return;
    }
    let end = end.min(line_text.len());
    if !line_text.is_char_boundary(start) || !line_text.is_char_boundary(end) {
        return;
    }
    chunks.push(LineChunkSpec {
        start,
        end,
        color,
        layout: Default::default(),
    });
}

fn visible_indentation_columns(
    index: &oxideterm_editor_syntax::StructureCache,
    visible_rows: &[DisplayRow],
    enabled: bool,
) -> BTreeMap<usize, Vec<usize>> {
    if !enabled {
        return BTreeMap::new();
    }

    let mut columns_by_line = BTreeMap::new();
    let mut previous_line = None;
    for row in visible_rows {
        if previous_line == Some(row.line) {
            continue;
        }
        previous_line = Some(row.line);
        let columns = index.columns_for_line(row.line);
        if !columns.is_empty() {
            columns_by_line.insert(row.line, columns);
        }
    }
    columns_by_line
}

struct RowComposition<'a> {
    source: Range<usize>,
    text: &'a str,
    caret: usize,
}

impl RowComposition<'_> {
    fn display_byte(&self, byte: usize, after: bool) -> usize {
        if byte < self.source.start || (byte == self.source.start && !after) {
            byte
        } else if byte >= self.source.end {
            byte - self.source.len() + self.text.len()
        } else if after {
            self.source.start + self.text.len()
        } else {
            self.source.start
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::wrap::DisplayRow;
    use oxideterm_editor_syntax::{LanguageId, StructureCache};

    fn display_row(line: usize, start_col: usize, end_col: usize) -> DisplayRow {
        DisplayRow {
            line,
            start_col,
            end_col,
            is_first: start_col == 0,
            is_folded_header: false,
        }
    }

    #[gpui::test]
    fn ime_regression_preedit_has_one_row_at_wrap_boundary(cx: &mut gpui::TestAppContext) {
        use gpui::EntityInputHandler;
        let (editor, cx) = cx.add_window_view(|window, cx| {
            let mut editor =
                TextEditorView::new("abcdefghijklmnop", &oxideterm_theme::default_tokens(), cx);
            editor.settings.soft_wrap = true;
            editor.settings.soft_wrap_column = Some(8);
            window.focus(&editor.focus_handle, cx);
            editor
        });
        cx.simulate_resize(gpui::size(px(500.0), px(240.0)));
        cx.update(|window, app| {
            window.activate_window();
            editor.update(app, |editor, cx| {
                editor.set_find_query("klmn", cx);
                editor
                    .cursor
                    .set_selection(Selection::new(BufferOffset(8), BufferOffset(10)));
                editor.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
            });
            window.draw(app).clear(app);
        });
        for visible in [true, false] {
            if !visible {
                cx.executor()
                    .advance_clock(crate::surface::EDITOR_CARET_BLINK_INTERVAL);
                cx.run_until_parked();
                cx.update(|window, cx| window.draw(cx).clear(cx));
            }
            assert!(
                cx.debug_bounds("editor-preedit-0").is_none(),
                "previous row must not duplicate composition"
            );
            let marked = cx.debug_bounds("editor-preedit-8").unwrap();
            let suffix_match = cx.debug_bounds("editor-find-8-0").unwrap();
            assert!(marked.size.width > px(0.));
            assert!(
                (suffix_match.left() - marked.right()).abs() <= px(1.),
                "the match following the replaced bytes starts after the displayed preedit"
            );
            assert_eq!(cx.debug_bounds("editor-caret").is_some(), visible);
        }
    }

    #[gpui::test]
    fn editing_during_async_search_keeps_only_untouched_visible_matches(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = format!("hit\nhit\n{}", "padding\n".repeat(9_000));
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new(source, &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|_, app| {
            editor.update(app, |editor, cx| {
                // Regex edits still need an asynchronous search; literals update locally.
                editor.set_find_regex(true, cx);
                editor.set_find_query("hit", cx)
            })
        });
        cx.run_until_parked();
        cx.update(|window, app| window.draw(app).clear(app));
        let first = cx.debug_bounds("editor-find-0-0").unwrap();
        let second = cx.debug_bounds("editor-find-4-0").unwrap();
        assert!(first.top() < second.top());
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                editor.replace_range_with_caret(
                    oxideterm_editor_core::TextRange::new(BufferOffset(1), BufferOffset(2)),
                    "xx",
                    cx,
                );
                assert!(editor.find_work.pending);
                assert!(editor.find_matches().is_empty());
            });
            window.draw(app).clear(app);
        });
        assert!(cx.debug_bounds("editor-find-0-0").is_none());
        assert_eq!(cx.debug_bounds("editor-find-5-0"), Some(second));
    }

    #[gpui::test]
    fn control_markers_align_search_highlights_and_pointer_positions(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            let mut editor = TextEditorView::new(
                "a\x1bHIT\u{85}HIT\na�HIT�HIT",
                &oxideterm_theme::default_tokens(),
                cx,
            );
            editor.set_find_query("HIT", cx);
            editor
        });
        cx.update(|window, app| window.draw(app).clear(app));
        for (marked_id, plain_id, start, end) in [
            ("editor-find-0-0", "editor-find-11-0", 2, 5),
            ("editor-find-0-1", "editor-find-11-1", 7, 10),
        ] {
            let marked = cx.debug_bounds(marked_id).unwrap();
            let plain = cx.debug_bounds(plain_id).unwrap();
            assert!((marked.left() - plain.left()).abs() < px(1.));
            assert!((marked.right() - plain.right()).abs() < px(1.));
            cx.update(|window, app| {
                editor.read_with(app, |editor, _| {
                    for (x, expected) in [
                        (plain.left() + px(0.1), start),
                        (plain.right() - px(0.1), end),
                    ] {
                        assert_eq!(
                            editor
                                .offset_for_window_point(gpui::point(x, marked.center().y), window),
                            Some(BufferOffset(expected))
                        );
                    }
                })
            });
        }
    }

    #[gpui::test]
    fn document_clicks_and_word_navigation_select_source_text(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = cx.add_window_view(|window, cx| {
            let editor = TextEditorView::new(
                "aa app_features 中\nnext",
                &oxideterm_theme::default_tokens(),
                cx,
            );
            window.focus(&editor.focus_handle, cx);
            editor
        });
        cx.update(|window, app| window.draw(app).clear(app));
        let click = cx.update(|window, app| {
            editor.update(app, |view, _| {
                let bounds = view.bounds_for_byte_offset(
                    BufferOffset(15),
                    view.content_bounds.unwrap(),
                    window,
                );
                bounds.origin + gpui::point(px(-1.0), px(2.0))
            })
        });
        editor.update(cx, |editor, cx| editor.set_find_query("中", cx));
        cx.update(|window, app| window.draw(app).clear(app));
        let mark = cx.debug_bounds("editor-find-0-0").unwrap();
        cx.update(|window, app| {
            editor.read_with(app, |view, _| {
                for (x, expected) in [(mark.left() + px(0.1), 16), (mark.right() - px(0.1), 19)] {
                    assert_eq!(
                        view.offset_for_window_point(gpui::point(x, mark.center().y), window),
                        Some(BufferOffset(expected))
                    );
                }
            });
        });
        for (count, expected) in [(2, "app_features"), (3, "aa app_features 中\n")] {
            cx.simulate_event(MouseDownEvent {
                button: MouseButton::Left,
                position: click,
                click_count: count,
                modifiers: Default::default(),
                first_mouse: false,
            });
            cx.simulate_mouse_up(click, MouseButton::Left, Default::default());
            editor.read_with(cx, |view, _| {
                assert_eq!(
                    view.buffer.slice(view.cursor.selection().range()).unwrap(),
                    expected
                )
            });
        }
        cx.simulate_keystrokes("home");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "alt-shift-right"
        } else {
            "ctrl-shift-right"
        });
        editor.read_with(cx, |view, _| {
            assert_eq!(
                view.buffer.slice(view.cursor.selection().range()).unwrap(),
                "next"
            )
        });
    }

    struct SelectionDragTestView {
        editor: Entity<TextEditorView>,
    }

    impl Render for SelectionDragTestView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .p(px(30.0))
                .child(div().h(px(160.0)).w_full().child(self.editor.clone()))
        }
    }

    #[gpui::test]
    fn dragging_at_viewport_edges_scrolls_and_extends_selection_until_mouse_up(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = (0..200)
            .map(|line| format!("line {line:03}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (root, cx) = cx.add_window_view(|_, cx| SelectionDragTestView {
            editor: cx
                .new(|cx| TextEditorView::new(source, &oxideterm_theme::default_tokens(), cx)),
        });
        let editor = root.read_with(cx, |root, _| root.editor.clone());
        cx.simulate_resize(gpui::size(px(500.0), px(300.0)));
        cx.update(|window, cx| {
            window.activate_window();
            window.draw(cx).clear(cx);
        });
        let (bounds, x, line_height) = editor.read_with(cx, |editor, _| {
            let bounds = editor.content_bounds.unwrap();
            (
                bounds,
                bounds.left()
                    + px(editor.visible_gutter_width() + editor.visible_content_padding_x()),
                editor.metrics.line_height,
            )
        });
        let start = gpui::point(x, bounds.top() + px(line_height / 2.0));
        let bottom = gpui::point(x, bounds.bottom() - px(1.0));
        cx.simulate_mouse_down(start, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_move(bottom, Some(MouseButton::Left), gpui::Modifiers::default());
        cx.run_until_parked();
        // The pointer remains still; scrolling must not depend on more move events.
        for _ in 0..20 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        editor.read_with(cx, |editor, _| {
            let selection = editor.cursor.selection();
            assert_eq!(selection.anchor, BufferOffset::ZERO);
            let selected = editor.buffer.slice(selection.range()).unwrap();
            assert!(
                selected.contains("line 010"),
                "selection did not reach text below the original viewport: {selected:?}"
            );
            assert!(editor.viewport.scroll_y_px > 0.0);
        });

        cx.simulate_mouse_move(
            bounds.center(),
            Some(MouseButton::Left),
            gpui::Modifiers::default(),
        );
        let paused = editor.read_with(cx, |editor, _| {
            (editor.viewport.scroll_y_px, editor.cursor.selection())
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        editor.read_with(cx, |editor, _| {
            assert_eq!(
                (editor.viewport.scroll_y_px, editor.cursor.selection()),
                paused
            );
        });

        let outside = gpui::point(x, bounds.bottom() + px(line_height));
        let before = editor.read_with(cx, |editor, _| {
            (editor.viewport.scroll_y_px, editor.cursor.selection())
        });
        cx.simulate_mouse_move(outside, Some(MouseButton::Left), gpui::Modifiers::default());
        for _ in 0..3 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        editor.read_with(cx, |editor, _| {
            assert!(editor.viewport.scroll_y_px > before.0);
            assert!(editor.cursor.selection().head > before.1.head);
            assert_eq!(editor.cursor.selection().anchor, BufferOffset::ZERO);
        });
        cx.simulate_mouse_up(outside, MouseButton::Left, gpui::Modifiers::default());
        let stopped = editor.read_with(cx, |editor, _| {
            (editor.viewport.scroll_y_px, editor.cursor.selection())
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        editor.read_with(cx, |editor, _| {
            assert_eq!(
                (editor.viewport.scroll_y_px, editor.cursor.selection()),
                stopped
            );
            assert!(editor.selection_drag.is_none());
        });

        cx.simulate_mouse_down(
            bounds.center(),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        let anchor = editor.read_with(cx, |editor, _| editor.cursor.selection().anchor);
        let top = gpui::point(x, bounds.top() - px(line_height));
        cx.simulate_mouse_move(top, Some(MouseButton::Left), gpui::Modifiers::default());
        cx.run_until_parked();
        for _ in 0..3 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        editor.read_with(cx, |editor, _| {
            assert!(editor.viewport.scroll_y_px < stopped.0);
            assert!(editor.cursor.selection().head < anchor);
            assert_eq!(editor.cursor.selection().anchor, anchor);
        });
        cx.simulate_mouse_up(top, MouseButton::Left, gpui::Modifiers::default());
    }

    #[gpui::test]
    fn final_line_reaches_viewport_top_by_wheel_and_scrollbar(cx: &mut gpui::TestAppContext) {
        let source = format!("{}\nlast", "abc ".repeat(40));
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new(source, &oxideterm_theme::default_tokens(), cx)
        });
        cx.simulate_resize(gpui::size(px(340.0), px(200.0)));
        for wrap in [false, true] {
            editor.update(cx, |editor, cx| {
                let mut settings = editor.settings.clone();
                settings.soft_wrap = wrap;
                settings.soft_wrap_column = None;
                editor.set_settings(settings, cx);
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            editor.update(cx, |editor, cx| {
                editor.handle_scroll(
                    &ScrollEvent {
                        source: gpui::ScrollSource::Pointer,
                        position: editor.content_bounds.unwrap().center(),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-10000.0))),
                        modifiers: gpui::Modifiers::default(),
                        touch_phase: gpui::TouchPhase::Moved,
                    },
                    cx,
                );
            });
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                editor.update(cx, |editor, _| {
                    let anchor = editor.scroll_anchor();
                    assert_eq!(anchor.source_position, 161.0, "wrap={wrap}");
                    assert!(anchor.at_end);
                    let bounds = editor.content_bounds.unwrap();
                    let point = bounds.origin
                        + gpui::point(
                            px(editor.visible_gutter_width()
                                + editor.visible_content_padding_x()
                                + 1.0),
                            px(1.0),
                        );
                    assert_eq!(
                        editor.offset_for_window_point(point, window),
                        Some(BufferOffset(161)),
                        "last line must occupy the first viewport row"
                    );
                });
            });
            editor.update(cx, |editor, cx| {
                editor.viewport.scroll_y_px = 0.0;
                editor.scroll_from_scrollbar_pointer(
                    editor.content_bounds.unwrap().bottom() + px(100.0),
                    0.0,
                    cx,
                );
                assert_eq!(
                    editor.scroll_anchor().source_position,
                    161.0,
                    "scrollbar wrap={wrap}"
                );
            });
        }
        cx.simulate_resize(gpui::size(px(340.0), px(300.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.scroll_anchor().source_position, 161.0);
            let mut settings = editor.settings.clone();
            settings.soft_wrap = false;
            editor.set_settings(settings, cx);
            editor.set_presentation(EditorPresentation::Inline, cx);
            assert_eq!(
                editor.viewport.scroll_y_px, 0.0,
                "inline inputs must not inherit document bottom padding"
            );
        });
    }

    #[test]
    fn indentation_guides_follow_syntax_ranges() {
        let source = "fn main() {\n    if ready {\n        call();\n    }\n}\n";
        let session = crate::grammar_fixture::parse(LanguageId::Rust, source).unwrap();
        let mut cache = StructureCache::default();
        cache.update(&session, source, 4, None);
        let rows = [display_row(0, 0, 120), display_row(2, 0, 120)];
        let columns = visible_indentation_columns(&cache, &rows, true);
        assert_eq!(columns.get(&2), Some(&vec![0, 4]));
        assert_eq!(columns.get(&0), None);
        let rows = [display_row(2, 0, 4), display_row(2, 4, 12)];
        assert_eq!(visible_indentation_columns(&cache, &rows, true), columns);
        assert!(visible_indentation_columns(&cache, &rows, false).is_empty());
    }
}
