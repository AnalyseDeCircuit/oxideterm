// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Self-contained read-only terminal session log browser and viewer dialog.
//! Owns directory listing, chunked loading, ANSI-to-GPUI run styling, text
//! selection, and clipboard copy inside `oxideterm-gpui-terminal-tools`.

use chrono::{DateTime, Local};
use gpui::{
    AnyElement, App, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, Font, FontStyle,
    FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Render, ScrollHandle, SharedString, StyledText, Task, TextLayout, TextRun,
    UnderlineStyle, Window, div, prelude::*, px, relative, rgb, rgba,
};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions, button_with, icon_button, toolbar_button,
    },
    empty_state, error_state,
    icons::LucideIcon,
    modal::{
        TauriBackdropRole, dialog_content, dialog_header, dialog_title, overlay_content_boundary,
        rounded_shell_child_radius, staged_dialog_overlay, staged_overlay_root,
    },
    motion::MotionDuration,
    scroll::ScrollableElement,
    segmented_control::{SegmentedControlOptions, segmented_control, sunken_segmented_item},
    surface::hairline_divider_color,
    text_selection::{selectable_text_hit_target, selected_text_runs},
};
use oxideterm_i18n::I18n;
use oxideterm_terminal_tools::session_logs::{
    LogAnsiColor, SESSION_LOG_DEFAULT_CHUNK_BYTES, SessionLogChunk, SessionLogEntry, StyledLogLine,
    list_session_logs, parse_terminal_log_lines, plain_text_from_lines, read_session_log_chunk,
    resolve_session_log_path, tail_chunk_offset,
};
use oxideterm_theme::{TerminalTheme, ThemeTokens};
use std::{
    cell::RefCell,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};

const DIALOG_WIDTH: f32 = 960.0;
const DIALOG_HEIGHT: f32 = 620.0;
const LIST_SIDEBAR_WIDTH: f32 = 272.0;

#[derive(Clone)]
pub struct SessionLogViewerFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub font_size: f32,
    pub log_root: PathBuf,
}

pub enum SessionLogViewerRequest {
    Close,
    OpenExternal(PathBuf),
    OpenFolder(PathBuf),
    Copied,
}

#[derive(Default)]
struct ViewerSelection {
    anchor: usize,
    head: usize,
    dragging: bool,
    layout: RefCell<Option<TextLayout>>,
}

impl ViewerSelection {
    fn clear(&mut self) {
        self.anchor = 0;
        self.head = 0;
        self.dragging = false;
    }

    fn range(&self) -> Range<usize> {
        if self.anchor <= self.head {
            self.anchor..self.head
        } else {
            self.head..self.anchor
        }
    }

    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn begin(&mut self, index: usize, text: &str, event: &MouseDownEvent) {
        if event.click_count >= 3 {
            self.anchor = text[..index].rfind('\n').map_or(0, |i| i + 1);
            self.head = text[index..]
                .find('\n')
                .map_or(text.len(), |end| index + end);
            self.dragging = false;
        } else if event.click_count == 2 {
            let start = text[..index]
                .rfind(|c: char| c.is_whitespace())
                .map_or(0, |i| i + 1);
            let end = text[index..]
                .find(|c: char| c.is_whitespace())
                .map_or(text.len(), |i| index + i);
            self.anchor = start;
            self.head = end;
            self.dragging = false;
        } else {
            if !event.modifiers.shift {
                self.anchor = index;
            }
            self.head = index;
            self.dragging = true;
        }
    }
}

pub struct SessionLogManagerView {
    open: bool,
    focus_handle: FocusHandle,
    frame: Box<dyn Fn(&App) -> Option<SessionLogViewerFrame>>,
    dispatch: Rc<dyn Fn(SessionLogViewerRequest, &mut Window, &mut App)>,
    log_root: Option<PathBuf>,
    entries: Vec<SessionLogEntry>,
    list_loading: bool,
    list_error: Option<String>,
    selected_relative_path: Option<String>,
    chunk: Option<SessionLogChunk>,
    parsed_lines: Vec<StyledLogLine>,
    plain_text: SharedString,
    chunk_loading: bool,
    chunk_error: Option<String>,
    render_ansi: bool,
    previous_mode_index: usize,
    mode_transition_active: bool,
    selection: ViewerSelection,
    list_scroll: ScrollHandle,
    viewer_scroll: ScrollHandle,
    list_generation: u64,
    chunk_generation: u64,
    list_task: Option<Task<()>>,
    chunk_task: Option<Task<()>>,
}

impl Focusable for SessionLogManagerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SessionLogManagerView {
    pub fn new(
        frame: impl Fn(&App) -> Option<SessionLogViewerFrame> + 'static,
        dispatch: impl Fn(SessionLogViewerRequest, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            open: false,
            focus_handle: cx.focus_handle(),
            frame: Box::new(frame),
            dispatch: Rc::new(dispatch),
            log_root: None,
            entries: Vec::new(),
            list_loading: false,
            list_error: None,
            selected_relative_path: None,
            chunk: None,
            parsed_lines: Vec::new(),
            plain_text: SharedString::default(),
            chunk_loading: false,
            chunk_error: None,
            render_ansi: true,
            previous_mode_index: 0,
            mode_transition_active: false,
            selection: ViewerSelection::default(),
            list_scroll: ScrollHandle::new(),
            viewer_scroll: ScrollHandle::new(),
            list_generation: 0,
            chunk_generation: 0,
            list_task: None,
            chunk_task: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(
        &mut self,
        log_root: PathBuf,
        preferred_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open = true;
        self.log_root = Some(log_root.clone());
        self.selection.clear();
        window.focus(&self.focus_handle, cx);
        let preferred_rel = preferred_file.and_then(|file| relative_inside(&log_root, &file));
        self.reload_list(preferred_rel, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        // Cancel in-flight reads and drop log buffer content immediately so
        // potentially sensitive terminal transcripts do not linger in memory.
        self.list_task = None;
        self.chunk_task = None;
        self.list_loading = false;
        self.chunk_loading = false;
        self.chunk = None;
        self.parsed_lines.clear();
        self.plain_text = SharedString::default();
        self.selection.clear();
        cx.notify();
        true
    }

    fn reload_list(&mut self, preferred_rel: Option<String>, cx: &mut Context<Self>) {
        let Some(root) = self.log_root.clone() else {
            return;
        };
        self.list_generation = self.list_generation.wrapping_add(1);
        let generation = self.list_generation;
        self.list_loading = true;
        self.list_error = None;
        let current_selection = preferred_rel.or_else(|| self.selected_relative_path.clone());
        let background = cx.background_executor().clone();
        self.list_task = Some(cx.spawn(async move |view, cx| {
            let result = background
                .spawn(async move { list_session_logs(&root) })
                .await;
            let _ = view.update(cx, |this, cx| {
                if !this.open || this.list_generation != generation {
                    return;
                }
                this.list_loading = false;
                match result {
                    Ok(entries) => {
                        this.entries = entries;
                        let target = current_selection
                            .filter(|rel| this.entries.iter().any(|e| &e.relative_path == rel))
                            .or_else(|| this.entries.first().map(|e| e.relative_path.clone()));
                        if let Some(rel) = target {
                            let offset = this
                                .selected_relative_path
                                .as_deref()
                                .filter(|prev| *prev == rel)
                                .and_then(|_| this.chunk.as_ref().map(|c| c.offset))
                                .unwrap_or(0);
                            this.load_chunk(rel, offset, false, cx);
                        } else {
                            this.selected_relative_path = None;
                            this.chunk = None;
                            this.parsed_lines.clear();
                            this.plain_text = SharedString::default();
                            this.chunk_error = None;
                            this.selection.clear();
                        }
                    }
                    Err(err) => {
                        this.entries.clear();
                        this.selected_relative_path = None;
                        this.chunk = None;
                        this.parsed_lines.clear();
                        this.plain_text = SharedString::default();
                        this.list_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_chunk(
        &mut self,
        relative_path: String,
        offset: u64,
        scroll_to_bottom: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.log_root.clone() else {
            return;
        };
        self.selected_relative_path = Some(relative_path.clone());
        self.chunk_generation = self.chunk_generation.wrapping_add(1);
        let generation = self.chunk_generation;
        self.chunk_loading = true;
        self.chunk_error = None;
        self.selection.clear();
        let background = cx.background_executor().clone();
        self.chunk_task = Some(cx.spawn(async move |view, cx| {
            let result = background
                .spawn(async move {
                    read_session_log_chunk(
                        &root,
                        &relative_path,
                        offset,
                        SESSION_LOG_DEFAULT_CHUNK_BYTES,
                    )
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                if !this.open || this.chunk_generation != generation {
                    return;
                }
                this.chunk_loading = false;
                match result {
                    Ok(chunk) => {
                        this.parsed_lines =
                            parse_terminal_log_lines(&chunk.content, this.render_ansi);
                        this.plain_text = plain_text_from_lines(&this.parsed_lines).into();
                        this.chunk = Some(chunk);
                        this.chunk_error = None;
                        this.selection.clear();
                        if scroll_to_bottom {
                            this.viewer_scroll.scroll_to_bottom();
                        } else {
                            this.viewer_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                        }
                    }
                    Err(err) => {
                        this.chunk = None;
                        this.parsed_lines.clear();
                        this.plain_text = SharedString::default();
                        this.chunk_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn set_render_ansi(&mut self, render_ansi: bool, cx: &mut Context<Self>) {
        if self.render_ansi == render_ansi {
            return;
        }
        self.previous_mode_index = usize::from(!self.render_ansi);
        self.mode_transition_active = true;
        self.render_ansi = render_ansi;
        if let Some(chunk) = &self.chunk {
            self.parsed_lines = parse_terminal_log_lines(&chunk.content, self.render_ansi);
            self.plain_text = plain_text_from_lines(&self.parsed_lines).into();
            self.selection.clear();
        }
        cx.notify();
    }

    fn copy_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = if !self.selection.is_empty() {
            let range = self.selection.range();
            let end = range.end.min(self.plain_text.len());
            let start = range.start.min(end);
            self.plain_text[start..end].to_string()
        } else {
            self.plain_text.to_string()
        };
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        (self.dispatch)(SessionLogViewerRequest::Copied, window, cx);
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let primary = event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
        if key == "escape" {
            self.close(cx);
            (self.dispatch)(SessionLogViewerRequest::Close, window, cx);
            cx.stop_propagation();
        } else if primary && key.eq_ignore_ascii_case("c") {
            self.copy_text(window, cx);
            cx.stop_propagation();
        } else if primary && key.eq_ignore_ascii_case("a") && !self.plain_text.is_empty() {
            self.selection.anchor = 0;
            self.selection.head = self.plain_text.len();
            self.selection.dragging = false;
            cx.notify();
            cx.stop_propagation();
        }
    }

    fn build_styled_runs(&self, frame: &SessionLogViewerFrame) -> Vec<TextRun> {
        let base_color: gpui::Hsla = if self.render_ansi {
            rgb(frame.tokens.terminal.foreground).into()
        } else {
            rgb(frame.tokens.ui.text).into()
        };
        let base_font = Font {
            family: frame.mono_font.clone(),
            ..Font::default()
        };
        let mut runs = Vec::new();
        for (line_idx, line) in self.parsed_lines.iter().enumerate() {
            if line_idx > 0 {
                runs.push(TextRun {
                    len: 1,
                    font: base_font.clone(),
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                    letter_spacing: None,
                });
            }
            for span in &line.spans {
                if span.text.is_empty() {
                    continue;
                }
                let mut font = base_font.clone();
                if span.style.bold {
                    font.weight = FontWeight::BOLD;
                }
                if span.style.italic {
                    font.style = FontStyle::Italic;
                }
                let mut color = span
                    .style
                    .fg
                    .map(|c| resolve_ansi_color(c, &frame.tokens.terminal))
                    .unwrap_or(base_color);
                if span.style.dim {
                    color.a *= 0.65;
                }
                let background_color = span
                    .style
                    .bg
                    .map(|c| resolve_ansi_color(c, &frame.tokens.terminal));
                let underline = span.style.underline.then(|| UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(color),
                    wavy: false,
                });
                runs.push(TextRun {
                    len: span.text.len(),
                    font,
                    color,
                    background_color,
                    underline,
                    strikethrough: None,
                    letter_spacing: None,
                });
            }
        }
        if runs.is_empty() && !self.plain_text.is_empty() {
            runs.push(TextRun {
                len: self.plain_text.len(),
                font: base_font,
                color: base_color,
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            });
        }
        runs
    }
}

impl Render for SessionLogManagerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let Some(frame) = (self.frame)(cx) else {
            return div().into_any_element();
        };
        let tokens = frame.tokens;
        let theme = tokens.ui;
        let i18n = &frame.i18n;
        let modern = tokens.is_modern_shell();
        let divider = if modern {
            hairline_divider_color(&tokens, false)
        } else {
            rgba((theme.border << 8) | 0x80)
        };
        let root_path = self
            .log_root
            .clone()
            .unwrap_or_else(|| frame.log_root.clone());

        // Header
        let count_label = i18n
            .t("terminal.session_log.manager_count")
            .replace("{{count}}", &self.entries.len().to_string());
        let open_folder_root = root_path.clone();
        let dispatch_folder = self.dispatch.clone();
        let dispatch_close = self.dispatch.clone();
        let header = dialog_header(&tokens).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(svg_icon(LucideIcon::FileText, 16.0, rgb(theme.accent)))
                        .child(dialog_title(
                            &tokens,
                            i18n.t("terminal.session_log.manager_title"),
                        ))
                        .child(
                            div()
                                .px(px(7.0))
                                .h(px(20.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .bg(rgba(
                                    (theme.text << 8) | if theme.is_light() { 0x0d } else { 0x14 },
                                ))
                                .text_size(px(11.0))
                                .text_color(rgb(theme.text_muted))
                                .child(count_label),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            icon_button(
                                &tokens,
                                svg_icon(LucideIcon::RefreshCw, 14.0, rgb(theme.text_muted)),
                                IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Md),
                            )
                            .id("session-log-refresh")
                            .aria_label(i18n.t("terminal.session_log.refresh"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.reload_list(None, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(
                            toolbar_button(
                                &tokens,
                                i18n.t("terminal.session_log.open_directory"),
                                Some(svg_icon(
                                    LucideIcon::FolderOpen,
                                    13.0,
                                    rgb(theme.text_muted),
                                )),
                                ToolbarButtonOptions {
                                    button: ButtonOptions {
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                },
                            )
                            .id("session-log-open-folder")
                            .on_mouse_down(
                                MouseButton::Left,
                                move |_, window, cx| {
                                    dispatch_folder(
                                        SessionLogViewerRequest::OpenFolder(
                                            open_folder_root.clone(),
                                        ),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                },
                            ),
                        )
                        .child(
                            icon_button(
                                &tokens,
                                svg_icon(LucideIcon::X, 14.0, rgb(theme.text_muted)),
                                IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Md),
                            )
                            .id("session-log-close")
                            .aria_label(i18n.t("terminal.session_log.close"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.close(cx);
                                    dispatch_close(SessionLogViewerRequest::Close, window, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                        ),
                ),
        );

        // Left file list
        let list_body: AnyElement = if self.list_loading && self.entries.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("terminal.session_log.loading"))
                .into_any_element()
        } else if let Some(err) = &self.list_error {
            div()
                .p(px(16.0))
                .child(error_state(
                    &tokens,
                    svg_icon(LucideIcon::AlertTriangle, 18.0, rgb(theme.error)),
                    i18n.t("terminal.session_log.list_failed"),
                    Some(err.clone()),
                    None,
                ))
                .into_any_element()
        } else if self.entries.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(16.0))
                .child(empty_state(
                    &tokens,
                    svg_icon(LucideIcon::FileText, 18.0, rgb(theme.text_muted)),
                    i18n.t("terminal.session_log.empty_title"),
                    Some(i18n.t("terminal.session_log.empty_desc")),
                    None,
                ))
                .into_any_element()
        } else {
            let active_bg = if modern {
                if theme.is_light() {
                    rgb(theme.bg_card)
                } else {
                    rgb(theme.bg_elevated)
                }
            } else {
                rgba((theme.accent << 8) | 0x22)
            };
            let active_border = if modern {
                rgba((theme.border_strong << 8) | if theme.is_light() { 0x99 } else { 0x66 })
            } else {
                rgba((theme.accent << 8) | 0x44)
            };
            let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
            let mut list = div().w_full().flex().flex_col().gap(px(2.0)).p(px(8.0));
            for (idx, entry) in self.entries.iter().enumerate() {
                let selected = self
                    .selected_relative_path
                    .as_deref()
                    .is_some_and(|p| p == entry.relative_path);
                let rel = entry.relative_path.clone();
                let parent_dir = Path::new(&entry.relative_path)
                    .parent()
                    .and_then(|p| p.to_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let meta_line = match entry.modified {
                    Some(ts) => format!(
                        "{} · {}",
                        format_bytes(entry.size_bytes),
                        format_modified(ts)
                    ),
                    None => format_bytes(entry.size_bytes),
                };
                list = list.child(
                    div()
                        .id(("session-log-entry", idx))
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(if modern { 8.0 } else { tokens.radii.md }))
                        .border_1()
                        .border_color(if selected {
                            active_border
                        } else {
                            rgba(0x00000000)
                        })
                        .bg(if selected {
                            active_bg
                        } else {
                            rgba(0x00000000)
                        })
                        .when(!selected, |row| row.hover(move |s| s.bg(hover_bg)))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.load_chunk(rel.clone(), 0, false, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(12.0))
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(rgb(if selected {
                                    theme.text_heading
                                } else {
                                    theme.text
                                }))
                                .child(entry.file_name.clone()),
                        )
                        .when_some(parent_dir, |row, dir| {
                            row.child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .font_family(frame.mono_font.clone())
                                    .text_size(px(10.0))
                                    .text_color(rgb(theme.text_muted))
                                    .child(dir),
                            )
                        })
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(10.5))
                                .text_color(rgb(theme.text_muted))
                                .child(meta_line),
                        ),
                );
            }
            div()
                .id("session-log-list-scroll")
                .size_full()
                .overflow_y_scrollbar()
                .track_scroll(&self.list_scroll)
                .child(list)
                .into_any_element()
        };

        let sidebar = div()
            .w(px(LIST_SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(divider)
            .bg(rgba(
                (theme.bg_panel << 8) | if modern { 0x33 } else { 0x4d },
            ))
            .child(list_body);

        // Right viewer sub-toolbar
        let selected_label = self
            .selected_relative_path
            .clone()
            .unwrap_or_else(|| i18n.t("terminal.session_log.select_prompt"));
        let range_badge = self.chunk.as_ref().map(|c| {
            format!(
                "{} – {} / {}",
                format_bytes(c.offset),
                format_bytes(c.next_offset),
                format_bytes(c.total_bytes)
            )
        });
        let has_content = !self.plain_text.is_empty();
        let copy_label = if !self.selection.is_empty() {
            i18n.t("terminal.session_log.copy_selection")
        } else {
            i18n.t("terminal.session_log.copy")
        };
        let external_target = self
            .selected_relative_path
            .as_deref()
            .and_then(|rel| resolve_session_log_path(&root_path, rel).ok());
        let dispatch_external = self.dispatch.clone();

        let active_mode_index = usize::from(!self.render_ansi);
        let mode_toggle = segmented_control(
            &tokens,
            "session-log-view-mode",
            SegmentedControlOptions::new(active_mode_index, self.previous_mode_index, 2)
                .sunken()
                .user_transition_active(self.mode_transition_active),
            vec![
                sunken_segmented_item(
                    &tokens,
                    i18n.t("terminal.session_log.mode_ansi"),
                    self.render_ansi,
                )
                .id("session-log-mode-ansi")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.set_render_ansi(true, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element(),
                sunken_segmented_item(
                    &tokens,
                    i18n.t("terminal.session_log.mode_plain"),
                    !self.render_ansi,
                )
                .id("session-log-mode-plain")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.set_render_ansi(false, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element(),
            ],
        )
        .w(px(156.0))
        .h(px(26.0));

        let sub_toolbar = div()
            .h(px(40.0))
            .flex_none()
            .px(px(12.0))
            .border_b_1()
            .border_color(divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(frame.mono_font.clone())
                            .text_size(px(11.5))
                            .text_color(rgb(theme.text))
                            .child(selected_label),
                    )
                    .when_some(range_badge, |row, badge| {
                        row.child(
                            div()
                                .flex_none()
                                .font_family(frame.mono_font.clone())
                                .text_size(px(10.5))
                                .text_color(rgb(theme.text_muted))
                                .child(badge),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(mode_toggle)
                    .child(
                        toolbar_button(
                            &tokens,
                            copy_label,
                            Some(svg_icon(LucideIcon::Copy, 12.0, rgb(theme.text_muted))),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    disabled: !has_content,
                                    ..Default::default()
                                },
                                ..Default::default()
                            },
                        )
                        .id("session-log-copy")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.copy_text(window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        toolbar_button(
                            &tokens,
                            i18n.t("terminal.session_log.open_external"),
                            Some(svg_icon(
                                LucideIcon::ExternalLink,
                                12.0,
                                rgb(theme.text_muted),
                            )),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    disabled: external_target.is_none(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            },
                        )
                        .id("session-log-open-external")
                        .on_mouse_down(
                            MouseButton::Left,
                            move |_, window, cx| {
                                if let Some(path) = external_target.clone() {
                                    dispatch_external(
                                        SessionLogViewerRequest::OpenExternal(path),
                                        window,
                                        cx,
                                    );
                                }
                                cx.stop_propagation();
                            },
                        ),
                    ),
            );

        // Right viewer content body
        let viewer_bg = if self.render_ansi {
            rgb(tokens.terminal.background)
        } else {
            rgb(theme.bg_sunken)
        };
        let viewer_fg = if self.render_ansi {
            rgb(tokens.terminal.foreground)
        } else {
            rgb(theme.text)
        };

        let content_body: AnyElement = if self.chunk_loading {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("terminal.session_log.loading"))
                .into_any_element()
        } else if let Some(err) = &self.chunk_error {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .child(error_state(
                    &tokens,
                    svg_icon(LucideIcon::AlertTriangle, 18.0, rgb(theme.error)),
                    i18n.t("terminal.session_log.read_failed"),
                    Some(err.clone()),
                    None,
                ))
                .into_any_element()
        } else if self.chunk.is_none() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("terminal.session_log.select_prompt"))
                .into_any_element()
        } else if self.plain_text.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("terminal.session_log.empty_file"))
                .into_any_element()
        } else {
            let base_runs = self.build_styled_runs(&frame);
            let sel_range = self.selection.range();
            let runs = if sel_range.start < sel_range.end {
                selected_text_runs(
                    &base_runs,
                    sel_range,
                    rgba((theme.accent << 8) | 0x45).into(),
                )
            } else {
                base_runs
            };
            let styled = StyledText::new(self.plain_text.clone()).with_runs(runs);
            let layout = styled.layout().clone();
            *self.selection.layout.borrow_mut() = Some(layout.clone());
            let hit_layout = layout.clone();
            let hit_target = selectable_text_hit_target(
                layout,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    let index = hit_layout
                        .index_for_position(event.position)
                        .unwrap_or_else(|idx| idx)
                        .min(this.plain_text.len());
                    let text = this.plain_text.clone();
                    this.selection.begin(index, &text, event);
                    cx.notify();
                    cx.stop_propagation();
                }),
            );
            let font_size = frame.font_size.clamp(11.0, 18.0);
            let line_height = (font_size * 1.45).round();
            div()
                .id("session-log-viewer-scroll")
                .size_full()
                .bg(viewer_bg)
                .cursor(CursorStyle::IBeam)
                .overflow_y_scrollbar()
                .track_scroll(&self.viewer_scroll)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        if !this.selection.is_empty() {
                            this.selection.clear();
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if !this.selection.dragging {
                        return;
                    }
                    if let Some(layout) = this.selection.layout.borrow().as_ref() {
                        let index = layout
                            .index_for_position(event.position)
                            .unwrap_or_else(|idx| idx)
                            .min(this.plain_text.len());
                        if this.selection.head != index {
                            this.selection.head = index;
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, _| {
                        this.selection.dragging = false;
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, _| {
                        this.selection.dragging = false;
                    }),
                )
                .child(
                    div()
                        .relative()
                        .w_full()
                        .p(px(14.0))
                        .font_family(frame.mono_font.clone())
                        .text_size(px(font_size))
                        .line_height(px(line_height))
                        .text_color(viewer_fg)
                        .child(styled)
                        .child(hit_target),
                )
                .into_any_element()
        };

        // Optional chunk pagination bar for large files (> 1 chunk)
        let pagination = self.chunk.as_ref().and_then(|chunk| {
            let chunk_size = SESSION_LOG_DEFAULT_CHUNK_BYTES as u64;
            if chunk.total_bytes <= chunk_size {
                return None;
            }
            let total_pages = chunk.total_bytes.div_ceil(chunk_size).max(1);
            let current_page = (chunk.offset / chunk_size + 1).min(total_pages);
            let page_text = i18n
                .t("terminal.session_log.chunk_range")
                .replace("{{current}}", &current_page.to_string())
                .replace("{{total}}", &total_pages.to_string());
            let rel = self.selected_relative_path.clone()?;
            let prev_offset = chunk.offset.saturating_sub(chunk_size);
            let next_offset = chunk.next_offset;
            let tail_offset = tail_chunk_offset(chunk.total_bytes, SESSION_LOG_DEFAULT_CHUNK_BYTES);
            let has_prev = chunk.has_prev;
            let has_next = chunk.has_next;
            let rel_first = rel.clone();
            let rel_prev = rel.clone();
            let rel_next = rel.clone();
            let rel_tail = rel;

            Some(
                div()
                    .h(px(36.0))
                    .flex_none()
                    .px(px(12.0))
                    .border_t_1()
                    .border_color(divider)
                    .bg(rgba((theme.bg_panel << 8) | 0x26))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(theme.text_muted))
                            .child(page_text),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                button_with(
                                    &tokens,
                                    i18n.t("terminal.session_log.chunk_first"),
                                    ButtonOptions {
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        disabled: !has_prev,
                                        ..Default::default()
                                    },
                                )
                                .id("session-log-chunk-first")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if has_prev {
                                            this.load_chunk(rel_first.clone(), 0, false, cx);
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                            .child(
                                button_with(
                                    &tokens,
                                    i18n.t("terminal.session_log.chunk_prev"),
                                    ButtonOptions {
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        disabled: !has_prev,
                                        ..Default::default()
                                    },
                                )
                                .id("session-log-chunk-prev")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if has_prev {
                                            this.load_chunk(
                                                rel_prev.clone(),
                                                prev_offset,
                                                false,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                            .child(
                                button_with(
                                    &tokens,
                                    i18n.t("terminal.session_log.chunk_next"),
                                    ButtonOptions {
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        disabled: !has_next,
                                        ..Default::default()
                                    },
                                )
                                .id("session-log-chunk-next")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if has_next {
                                            this.load_chunk(
                                                rel_next.clone(),
                                                next_offset,
                                                false,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                            .child(
                                button_with(
                                    &tokens,
                                    i18n.t("terminal.session_log.chunk_tail"),
                                    ButtonOptions {
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        disabled: !has_next,
                                        ..Default::default()
                                    },
                                )
                                .id("session-log-chunk-tail")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if has_next {
                                            this.load_chunk(
                                                rel_tail.clone(),
                                                tail_offset,
                                                true,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    ),
            )
        });

        let right_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(sub_toolbar)
            .child(div().flex_1().min_h_0().relative().child(content_body))
            .children(pagination);

        let radius = if modern {
            tokens.radii.lg.max(12.0)
        } else {
            tokens.radii.lg
        };
        let card = overlay_content_boundary(
            dialog_content(&tokens)
                .w(px(DIALOG_WIDTH))
                .max_w(relative(0.92))
                .h(px(DIALOG_HEIGHT))
                .max_h(relative(0.86))
                .flex()
                .flex_col()
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(Self::handle_key_down))
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_row()
                        .overflow_hidden()
                        .rounded_b(px(rounded_shell_child_radius(radius)))
                        .child(sidebar)
                        .child(right_pane),
                ),
        );

        let dispatch_outside = self.dispatch.clone();
        let root = staged_overlay_root().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                this.close(cx);
                dispatch_outside(SessionLogViewerRequest::Close, window, cx);
                cx.stop_propagation();
            }),
        );

        staged_dialog_overlay(
            &tokens,
            "terminal-session-log-manager",
            TauriBackdropRole::Dialog,
            root,
            card,
            8.0,
            MotionDuration::Control,
            true,
        )
    }
}

fn svg_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
    gpui::svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn relative_inside(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        let std::path::Component::Normal(part) = comp else {
            return None;
        };
        parts.push(part.to_str()?);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn format_modified(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.format("%Y-%m-%d %H:%M").to_string()
}

fn resolve_ansi_color(color: LogAnsiColor, palette: &TerminalTheme) -> gpui::Hsla {
    let hex = match color {
        LogAnsiColor::Rgb(r, g, b) => ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
        LogAnsiColor::Indexed(idx) => match idx {
            0 => palette.black,
            1 => palette.red,
            2 => palette.green,
            3 => palette.yellow,
            4 => palette.blue,
            5 => palette.magenta,
            6 => palette.cyan,
            7 => palette.white,
            8 => palette.bright_black,
            9 => palette.bright_red,
            10 => palette.bright_green,
            11 => palette.bright_yellow,
            12 => palette.bright_blue,
            13 => palette.bright_magenta,
            14 => palette.bright_cyan,
            15 => palette.bright_white,
            16..=231 => {
                let n = idx - 16;
                let r = n / 36;
                let g = (n % 36) / 6;
                let b = n % 6;
                let level = |v: u8| if v == 0 { 0u32 } else { 55 + (v as u32) * 40 };
                (level(r) << 16) | (level(g) << 8) | level(b)
            }
            232..=255 => {
                let gray = 8u32 + ((idx - 232) as u32) * 10;
                (gray << 16) | (gray << 8) | gray
            }
        },
    };
    rgb(hex).into()
}
