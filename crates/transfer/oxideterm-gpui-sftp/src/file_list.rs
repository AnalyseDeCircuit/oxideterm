// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{ops::Range, path::PathBuf, rc::Rc};

#[cfg(not(target_family = "wasm"))]
use gpui::ExternalPaths;
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, MouseButton, MouseDownEvent, MouseMoveEvent,
    Rgba, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    scroll::Scrollbar,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_uniform_list},
};
use oxideterm_i18n::I18n;
use oxideterm_sftp::{
    SftpFileEntry, SftpFileType,
    browser_files::{SftpSortDirection, SftpSortField, sftp_sorted_filtered_indices},
    format_file_size,
};
use oxideterm_theme::ThemeTokens;

use crate::{
    style::{SftpUiMetrics, sftp_hover_bg},
    tree::{SftpTreeData, TreeIndex},
};

const SFTP_ICON_SM: f32 = 12.0; // Tauri h-3 w-3
const SFTP_ICON_MD: f32 = 14.0; // Tauri h-3.5 w-3.5
const SFTP_ROW_HEIGHT: f32 = 25.0; // Tauri px-2 py-1 text-xs
const SFTP_VIRTUAL_OVERSCAN: usize = 15; // Keep SFTP file panes aligned with FileList virtual overdraw.
const SFTP_SIZE_COL: f32 = 80.0; // Tauri w-20
const SFTP_MODIFIED_COL: f32 = 96.0; // Tauri w-24
const SFTP_DRAG_BG_ALPHA: u32 = 0x1a; // Tauri bg-theme-accent/10
const SFTP_SELECTED_BG_ALPHA: u32 = 0x33; // Tauri bg-theme-accent/20

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SftpPane {
    Local,
    Remote,
}

fn filename_match_ranges(name: &str, needle: &str) -> Vec<Range<usize>> {
    let lower = name.to_lowercase();
    let matches = lower.match_indices(needle);
    if name.is_ascii() || lower == name {
        return matches
            .map(|(start, value)| start..start + value.len())
            .collect();
    }

    // Lowercasing can change UTF-8 length (e.g. İ → i + combining dot).
    // Map matched bytes back to whole characters in the displayed filename.
    let mut matches = matches.peekable();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut offset = 0;
    for (start, ch) in name.char_indices() {
        let Some(&(at, value)) = matches.peek() else {
            break;
        };
        offset += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        if offset <= at {
            continue;
        }
        let end = start + ch.len_utf8();
        if let Some(last) = ranges.last_mut()
            && last.end == start
        {
            last.end = end;
        } else {
            ranges.push(start..end);
        }
        if offset >= at + value.len() {
            matches.next();
        }
    }
    ranges
}

fn file_label(file: &SftpFileEntry, needle: &str, accent: u32) -> AnyElement {
    if oxideterm_gpui_ui::privacy_mask_sftp_files() {
        return div()
            .child(oxideterm_gpui_ui::mask_filename(&file.name))
            .into_any_element();
    }
    let mut label = oxideterm_sftp::display_remote_path(&file.name).into_owned();
    // The filter searches the name, not the appended symlink destination.
    let ranges = (!needle.is_empty()).then(|| filename_match_ranges(&label, needle));
    if let Some(target) = &file.symlink_target {
        label.push_str(" -> ");
        label.push_str(&oxideterm_sftp::display_remote_path(target));
    }
    let Some(ranges) = ranges else {
        return label.into_any_element();
    };
    let style = gpui::HighlightStyle {
        color: Some(rgb(accent).into()),
        background_color: Some(rgba((accent << 8) | SFTP_SELECTED_BG_ALPHA).into()),
        font_weight: Some(gpui::FontWeight::SEMIBOLD),
        ..Default::default()
    };
    gpui::StyledText::new(label)
        .with_highlights(ranges.into_iter().map(|range| (range, style)))
        .into_any_element()
}

pub fn sftp_file_list_virtual_spec(row_height: f32) -> TauriVirtualListSpec {
    // Tauri SFTP FileList uses the same row estimate and overscan for rendering
    // and keyboard reveal. Keep them as one named native spec so scrollIntoView
    // parity does not split from virtualized row rendering.
    TauriVirtualListSpec::new(px(row_height), SFTP_VIRTUAL_OVERSCAN)
}

#[derive(Default)]
pub(crate) struct FileOrder {
    order: std::cell::RefCell<Option<OrderedRows>>,
    by_name: std::cell::OnceCell<std::collections::HashMap<Box<str>, usize>>,
    positions: std::cell::RefCell<(std::rc::Weak<Vec<usize>>, Vec<usize>)>,
    pub(crate) tree: crate::tree::TreeCache,
}

struct OrderedRows {
    sorted: Rc<Vec<usize>>,
    names: Vec<String>,
    filter: String,
    field: SftpSortField,
    direction: SftpSortDirection,
    case_sensitive: bool,
    indices: Rc<Vec<usize>>,
}

impl FileOrder {
    // FileOrder is replaced with the listing, including same-length refreshes.
    pub(crate) fn names(
        &self,
        files: &[SftpFileEntry],
    ) -> &std::collections::HashMap<Box<str>, usize> {
        self.by_name.get_or_init(|| {
            let mut names = std::collections::HashMap::with_capacity(files.len());
            for (index, file) in files.iter().enumerate() {
                names
                    .entry(Box::<str>::from(file.name.as_str()))
                    .or_insert(index);
            }
            names
        })
    }

    pub(crate) fn position(
        &self,
        files: &[SftpFileEntry],
        order: &Rc<Vec<usize>>,
        name: &str,
    ) -> Option<usize> {
        let names = self.names(files);
        if names.len() != files.len() {
            return order.iter().position(|&index| files[index].name == name);
        }
        let index = *names.get(name)?;
        let mut cache = self.positions.borrow_mut();
        if cache.0.as_ptr() != Rc::as_ptr(order) {
            cache.0 = Rc::downgrade(order);
            cache.1.clear();
            cache.1.resize(files.len(), usize::MAX);
            for (position, &source) in order.iter().enumerate() {
                cache.1[source] = position;
            }
        }
        let position = cache.1[index];
        (position != usize::MAX).then_some(position)
    }

    pub(crate) fn indices(
        &self,
        files: &[SftpFileEntry],
        filter: &str,
        field: SftpSortField,
        direction: SftpSortDirection,
        case_sensitive: bool,
    ) -> Rc<Vec<usize>> {
        let mut cache = self.order.borrow_mut();
        if cache.as_ref().is_none_or(|rows| {
            rows.sorted.len() != files.len()
                || rows.field != field
                || rows.direction != direction
                || rows.case_sensitive != case_sensitive
        }) {
            let sorted = Rc::new(sftp_sorted_filtered_indices(
                files,
                "",
                field,
                direction,
                case_sensitive,
            ));
            *cache = Some(OrderedRows {
                indices: sorted.clone(),
                sorted,
                names: Vec::new(),
                filter: String::new(),
                field,
                direction,
                case_sensitive,
            });
        }
        let rows = cache.as_mut().unwrap();
        let filter = filter.trim();
        // The tree and the filtered list can share the same source order.
        if filter.is_empty() {
            return rows.sorted.clone();
        }
        if rows.filter != filter {
            if rows.names.is_empty() {
                rows.names = files
                    .iter()
                    .map(|file| oxideterm_sftp::display_remote_path(&file.name).to_lowercase())
                    .collect();
            }
            let needle = filter.to_lowercase();
            rows.indices = Rc::new(
                rows.sorted
                    .iter()
                    .copied()
                    .filter(|&i| rows.names[i].contains(&needle))
                    .collect(),
            );
            rows.filter = filter.to_owned();
        }
        rows.indices.clone()
    }
}

pub struct SftpFileListData<'a> {
    pub(crate) order: &'a FileOrder,
    pub files: &'a [SftpFileEntry],
    pub filter: &'a str,
    pub sort_field: SftpSortField,
    pub sort_direction: SftpSortDirection,
    pub sort_case_sensitive: bool,
    pub selected: &'a oxideterm_gpui_file_manager::FileSelection,
    pub scroll: &'a UniformListScrollHandle,
    pub compact: bool,
    pub loading: bool,
    pub drag_over: bool,
    pub tree: SftpTreeData<'a>,
    pub tree_selected: Option<&'a str>,
}

impl SftpFileListData<'_> {
    pub(crate) fn visible_indices(&self) -> Rc<Vec<usize>> {
        self.order.indices(
            self.files,
            self.filter,
            self.sort_field,
            self.sort_direction,
            self.sort_case_sensitive,
        )
    }
}

pub struct SftpFileListFrame {
    pub pane: SftpPane,
    pub tree_enabled: bool,
    pub scrollbar_right_inset: f32,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub focus: FocusHandle,
    pub has_background: bool,
    pub selectable_text: Rc<dyn Fn(&str, u64, String, u32) -> AnyElement>,
}

#[derive(Clone)]
pub enum SftpFileListRequest {
    DragMoved {
        pane: SftpPane,
        x: f32,
        y: f32,
    },
    DragEnded(SftpPane),
    ExternalDrop(Vec<PathBuf>),
    #[cfg(target_family = "wasm")]
    BrowserDrop(gpui::BrowserFileDrop),
    ClearMenu,
    BlankPressed {
        pane: SftpPane,
        tree: bool,
        go_up: bool,
    },
    Menu {
        pane: SftpPane,
        file: Option<SftpFileEntry>,
        tree: bool,
        event: MouseDownEvent,
    },
    RowPressed {
        pane: SftpPane,
        file: SftpFileEntry,
        event: MouseDownEvent,
    },
    TreeToggle(String),
    TreePressed {
        file: SftpFileEntry,
        activate: bool,
    },
}

type ListReader = Rc<dyn for<'a> Fn(SftpPane, &'a App) -> Option<SftpFileListData<'a>>>;
type ListDispatch = Rc<dyn Fn(&SftpFileListRequest, &mut Window, &mut App)>;

pub struct SftpFileListView {
    frame: SftpFileListFrame,
    source: ListReader,
    dispatch: ListDispatch,
    _observation: Subscription,
}

impl SftpFileListView {
    pub fn new<T: 'static>(
        frame: SftpFileListFrame,
        source: &Entity<T>,
        read: for<'a> fn(&'a T, SftpPane) -> SftpFileListData<'a>,
        dispatch: ListDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak_source = source.downgrade();
        Self {
            frame,
            source: Rc::new(move |pane, cx| {
                weak_source
                    .upgrade()
                    .map(|source| read(source.read(cx), pane))
            }),
            dispatch,
            _observation: cx.observe(source, |_, _, cx| cx.notify()),
        }
    }

    pub fn configure(&mut self, frame: SftpFileListFrame, cx: &mut Context<Self>) {
        self.frame = frame;
        cx.notify();
    }

    fn sftp_ui_metrics(&self) -> SftpUiMetrics {
        SftpUiMetrics::from_tokens(&self.frame.tokens)
    }

    fn request<E: 'static, F: Fn(&E) -> SftpFileListRequest + 'static>(
        &self,
        make: F,
    ) -> impl Fn(&E, &mut Window, &mut App) + use<E, F> {
        let dispatch = self.dispatch.clone();
        move |event, window, cx| dispatch(&make(event), window, cx)
    }

    fn render_sftp_empty_file_list(
        &self,
        list: gpui::Stateful<gpui::Div>,
        pane: SftpPane,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.frame.tokens.ui;
        list.child(
            div()
                .w_full()
                .py(px(48.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .text_size(px(ui.text_xs))
                .text_color(rgb(theme.text_muted))
                .child(div().mb(px(8.0)).opacity(0.4).child(render_lucide_icon(
                    LucideIcon::FolderOpen,
                    32.0,
                    rgb(theme.text_muted),
                )))
                .child((self.frame.selectable_text)(
                    "sftp-file-list-empty",
                    pane as u64,
                    self.frame.i18n.t("sftp.file_list.empty"),
                    theme.text_muted,
                )),
        )
        .into_any_element()
    }

    fn render_sftp_tree_rows(
        &self,
        list: gpui::Stateful<gpui::Div>,
        rows: Rc<Vec<TreeIndex>>,
        has_background: bool,
        scroll_handle: UniformListScrollHandle,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let tokens = self.frame.tokens;
        let theme = tokens.ui;
        let focus = self.frame.focus.clone();
        let source = self.source.clone();
        let dispatch = self.dispatch.clone();
        let row_count = rows.len();
        let scrollbar_handle = scroll_handle.0.borrow().base_handle.clone();
        list.child(tauri_virtual_uniform_list(
            ("sftp-file-list-virtual", SftpPane::Remote as u64),
            row_count,
            scroll_handle,
            sftp_file_list_virtual_spec(ui.size(SFTP_ROW_HEIGHT)),
            move |range, _window, _cx| {
                let focus = focus.clone();
                range
                    .filter_map(|index| {
                        let data = source(SftpPane::Remote, _cx)?;
                        let row = rows.get(index)?;
                        let file = data.tree.entry(row)?;
                        let is_directory = file.file_type == SftpFileType::Directory;
                        let is_selected = data.tree_selected == Some(file.path.as_str());
                        let display_name = file_label(&file, "", theme.accent);
                        let chevron = if is_directory {
                            let path = file.path.clone();
                            let icon = if row.loading {
                                LucideIcon::LoaderCircle
                            } else if row.expanded {
                                LucideIcon::ChevronDown
                            } else {
                                LucideIcon::ChevronRight
                            };
                            let toggle = dispatch.clone();
                            let chevron_focus = focus.clone();
                            div()
                                .flex_none()
                                .size(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    window.focus(&chevron_focus, cx);
                                    toggle(
                                        &SftpFileListRequest::TreeToggle(path.clone()),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                })
                                .child(render_lucide_icon(
                                    icon,
                                    ui.size(SFTP_ICON_SM),
                                    rgb(theme.text_muted),
                                ))
                                .into_any_element()
                        } else {
                            div().w(px(14.0)).flex_none().into_any_element()
                        };
                        let row_file = Rc::new(file.clone());
                        let row_dispatch = dispatch.clone();
                        let row_focus = focus.clone();
                        let menu_file = row_file.clone();
                        let menu_dispatch = dispatch.clone();
                        let menu_focus = focus.clone();
                        let modern = tokens.is_modern_shell();
                        let hover_bg = if modern {
                            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
                        } else {
                            sftp_hover_bg(theme.bg_hover, has_background)
                        };
                        let selected_bg = rgba(
                            (theme.accent << 8)
                                | if modern {
                                    if theme.is_light() { 0x1a } else { 0x26 }
                                } else {
                                    SFTP_SELECTED_BG_ALPHA
                                },
                        );
                        Some(
                            div()
                                .w_full()
                                .h(px(ui.size(SFTP_ROW_HEIGHT)))
                                .when(modern, |row| row.px(px(6.0)).py(px(1.0)))
                                .flex()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .h_full()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .px(px(if modern { 6.0 } else { 8.0 }))
                                        .when(!modern, |row| {
                                            row.py(px(4.0))
                                                .border_b_1()
                                                .border_color(rgba(theme.border << 8))
                                        })
                                        .when(modern, |row| {
                                            row.rounded(px(tokens.radii.modern_row()))
                                        })
                                        .text_size(px(ui.text_xs))
                                        .when(modern && is_selected, |row| {
                                            row.font_weight(gpui::FontWeight::MEDIUM)
                                        })
                                        .text_color(if is_selected {
                                            rgb(theme.accent)
                                        } else {
                                            rgb(theme.text)
                                        })
                                        .bg(if is_selected {
                                            selected_bg
                                        } else {
                                            rgba(theme.bg << 8)
                                        })
                                        .when(!is_selected, |row| {
                                            row.hover(move |row| row.bg(hover_bg))
                                        })
                                        .cursor_pointer()
                                        .child(div().w(px(12.0 * row.depth as f32)).flex_none())
                                        .child(chevron)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child({
                                                    let icon = if is_directory {
                                                        oxideterm_gpui_ui::file_icons::folder_icon(
                                                            &file.name, false,
                                                        )
                                                    } else {
                                                        oxideterm_gpui_ui::file_icons::file_icon(
                                                            &file.name,
                                                        )
                                                    };
                                                    icon.with_symlink(file.is_symlink)
                                                        .render(ui.size(SFTP_ICON_MD), &tokens)
                                                })
                                                .child(div().truncate().child(display_name)),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |event: &MouseDownEvent, window, cx| {
                                                window.focus(&row_focus, cx);
                                                row_dispatch(
                                                    &SftpFileListRequest::TreePressed {
                                                        file: (*row_file).clone(),
                                                        activate: event.click_count >= 2,
                                                    },
                                                    window,
                                                    cx,
                                                );
                                                cx.stop_propagation();
                                            },
                                        )
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            move |event: &MouseDownEvent, window, cx| {
                                                window.focus(&menu_focus, cx);
                                                menu_dispatch(
                                                    &SftpFileListRequest::Menu {
                                                        pane: SftpPane::Remote,
                                                        file: Some((*menu_file).clone()),
                                                        tree: true,
                                                        event: event.clone(),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                                cx.stop_propagation();
                                            },
                                        ),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        ))
        .child(
            Scrollbar::new(&scrollbar_handle)
                .id("sftp-tree-vertical-scrollbar")
                .right_inset(self.frame.scrollbar_right_inset),
        )
        .into_any_element()
    }
}

impl Render for SftpFileListView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let SftpFileListFrame {
            pane,
            has_background,
            ..
        } = self.frame;
        let Some(data) = (self.source)(pane, cx) else {
            return div().into_any_element();
        };
        let ui = self.sftp_ui_metrics();
        let tokens = self.frame.tokens;
        let theme = tokens.ui;
        let compact = data.compact;
        let tree_mode = pane == SftpPane::Remote
            && self.frame.tree_enabled
            && compact
            && data.filter.trim().is_empty();
        let loading = data.loading;
        let list = div()
            .id(("sftp-file-list-scroll", pane as u64))
            // Only the embedded list owns a separate focus target. The
            // sidebar toolbar and text fields keep their own key handling.
            .when(compact, |list| list.track_focus(&self.frame.focus))
            .relative()
            .flex_1()
            .min_h(px(0.0))
            .bg(if data.drag_over {
                rgba((theme.accent << 8) | SFTP_DRAG_BG_ALPHA)
            } else if has_background {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .on_mouse_move(self.request(move |event: &MouseMoveEvent| {
                SftpFileListRequest::DragMoved {
                    pane,
                    x: f32::from(event.position.x),
                    y: f32::from(event.position.y),
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                self.request(move |_| SftpFileListRequest::DragEnded(pane)),
            )
            .when(pane == SftpPane::Remote && !loading, |list| {
                #[cfg(target_family = "wasm")]
                {
                    list.can_drop(|drag, _, _| drag.is::<gpui::BrowserFileDrop>())
                        .drag_over::<gpui::BrowserFileDrop>(move |row, _, _, _| {
                            row.bg(rgba((theme.accent << 8) | SFTP_DRAG_BG_ALPHA))
                        })
                        .on_drop(self.request(|files: &gpui::BrowserFileDrop| {
                            SftpFileListRequest::BrowserDrop(files.clone())
                        }))
                }
                #[cfg(not(target_family = "wasm"))]
                list.can_drop(|drag, _window, _cx| drag.is::<ExternalPaths>())
                    .on_drop(self.request(|paths: &ExternalPaths| {
                        SftpFileListRequest::ExternalDrop(paths.paths().to_vec())
                    }))
            })
            .on_scroll(self.request(|_| SftpFileListRequest::ClearMenu))
            .on_mouse_down(
                MouseButton::Left,
                self.request(
                    move |event: &MouseDownEvent| SftpFileListRequest::BlankPressed {
                        pane,
                        tree: tree_mode,
                        go_up: event.click_count >= 2 && !tree_mode && !loading,
                    },
                ),
            )
            .on_mouse_down(
                MouseButton::Right,
                self.request(move |event: &MouseDownEvent| SftpFileListRequest::Menu {
                    pane,
                    tree: tree_mode,
                    file: None,
                    event: event.clone(),
                }),
            );

        if loading && data.files.is_empty() {
            return list.into_any_element();
        }

        if tree_mode {
            let rows = data.tree.indices();
            if rows.is_empty() {
                return self.render_sftp_empty_file_list(list, pane);
            }
            return self.render_sftp_tree_rows(list, rows, has_background, data.scroll.clone());
        }

        let visible_indices = data.visible_indices();
        if visible_indices.is_empty() {
            return self.render_sftp_empty_file_list(list, pane);
        }

        let focus = self.frame.focus.clone();
        let source = self.source.clone();
        let dispatch = self.dispatch.clone();
        let needle = data.filter.trim().to_lowercase();
        let scroll_handle = data.scroll.clone();
        let scrollbar_handle = scroll_handle.0.borrow().base_handle.clone();
        let row_count = visible_indices.len();

        list.child(tauri_virtual_uniform_list(
            ("sftp-file-list-virtual", pane as u64),
            row_count,
            scroll_handle,
            sftp_file_list_virtual_spec(ui.size(SFTP_ROW_HEIGHT)),
            move |range, _window, _cx| {
                let focus = focus.clone();
                range
                    .map(|index| {
                        let source_index = visible_indices[index];
                        let (file, is_selected) = {
                            let Some(data) = source(pane, _cx) else {
                                return div().into_any_element();
                            };
                            let Some(file) = data.files.get(source_index).cloned() else {
                                return div().into_any_element();
                            };
                            let is_selected = data.selected.contains(&file.name);
                            (file, is_selected)
                        };
                        let row_file = file.clone();
                        let context_file = file.clone();
                        let display_name = file_label(&file, &needle, theme.accent);
                        let size_text =
                            if file.file_type == SftpFileType::Directory || !file.size_known {
                                "-".to_string()
                            } else {
                                format_file_size(file.size)
                            };
                        let modern = tokens.is_modern_shell();
                        let hover_bg = if modern {
                            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
                        } else {
                            sftp_hover_bg(theme.bg_hover, has_background)
                        };
                        let selected_bg = rgba(
                            (theme.accent << 8)
                                | if modern {
                                    if theme.is_light() { 0x1a } else { 0x26 }
                                } else {
                                    SFTP_SELECTED_BG_ALPHA
                                },
                        );
                        div()
                            .w_full()
                            .h(px(ui.size(SFTP_ROW_HEIGHT)))
                            .when(modern, |row| row.px(px(6.0)).py(px(1.0)))
                            .flex()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .h_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .px(px(if modern { 6.0 } else { 8.0 }))
                                    .when(!modern, |row| {
                                        row.py(px(4.0))
                                            .border_b_1()
                                            .border_color(rgba(theme.border << 8))
                                    })
                                    .when(modern, |row| row.rounded(px(tokens.radii.modern_row())))
                                    .text_size(px(ui.text_xs))
                                    .when(modern && is_selected, |row| {
                                        row.font_weight(gpui::FontWeight::MEDIUM)
                                    })
                                    .text_color(if is_selected {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text)
                                    })
                                    .bg(if is_selected {
                                        selected_bg
                                    } else {
                                        rgba(theme.bg << 8)
                                    })
                                    .when(!is_selected, |row| {
                                        row.hover(move |row| row.bg(hover_bg))
                                    })
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child({
                                                let icon =
                                                    if file.file_type == SftpFileType::Directory {
                                                        oxideterm_gpui_ui::file_icons::folder_icon(
                                                            &file.name, false,
                                                        )
                                                    } else {
                                                        oxideterm_gpui_ui::file_icons::file_icon(
                                                            &file.name,
                                                        )
                                                    };
                                                icon.with_symlink(file.is_symlink)
                                                    .render(ui.size(SFTP_ICON_MD), &tokens)
                                            })
                                            .child(div().truncate().child(display_name)),
                                    )
                                    .when(!compact, |row| {
                                        row.child(
                                            div()
                                                .w(px(ui.size(SFTP_SIZE_COL)))
                                                .flex_none()
                                                .text_align(gpui::TextAlign::Right)
                                                .font_features(
                                                    oxideterm_gpui_ui::tabular_nums_features(),
                                                )
                                                .text_color(rgb(theme.text_muted))
                                                .child(size_text),
                                        )
                                    })
                                    .when(!compact, |row| {
                                        let modified = local_modified_time(file.modified);
                                        let date = modified.map_or_else(
                                            || "-".to_owned(),
                                            |time| time.format("%Y/%-m/%-d").to_string(),
                                        );
                                        row.child(
                                            div()
                                                .w(px(ui.size(SFTP_MODIFIED_COL)))
                                                .flex_none()
                                                .text_align(gpui::TextAlign::Right)
                                                .font_features(
                                                    oxideterm_gpui_ui::tabular_nums_features(),
                                                )
                                                .text_color(rgb(theme.text_muted))
                                                .child(date)
                                                .id(format!(
                                                    "sftp-mtime-{}:{}",
                                                    pane as u64, file.path
                                                ))
                                                .when_some(modified, |cell, time| {
                                                    cell.tooltip(move |_, cx| {
                                                        oxideterm_gpui_ui::tooltip::tooltip_view(
                                                            tokens,
                                                            time.format("%Y/%-m/%-d %H:%M:%S")
                                                                .to_string(),
                                                            None,
                                                            cx,
                                                        )
                                                    })
                                                }),
                                        )
                                    })
                                    .on_mouse_down(MouseButton::Left, {
                                        let focus = focus.clone();
                                        let dispatch = dispatch.clone();
                                        move |event: &MouseDownEvent, window, cx| {
                                            window.focus(&focus, cx);
                                            dispatch(
                                                &SftpFileListRequest::RowPressed {
                                                    pane,
                                                    file: row_file.clone(),
                                                    event: event.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Right, {
                                        let focus = focus.clone();
                                        let dispatch = dispatch.clone();
                                        move |event: &MouseDownEvent, window, cx| {
                                            window.focus(&focus, cx);
                                            dispatch(
                                                &SftpFileListRequest::Menu {
                                                    pane,
                                                    file: Some(context_file.clone()),
                                                    tree: false,
                                                    event: event.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }
                                    }),
                            )
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            },
        ))
        .child(
            Scrollbar::new(&scrollbar_handle)
                .id(("sftp-file-list-vertical-scrollbar", pane as usize))
                .right_inset(self.frame.scrollbar_right_inset),
        )
        .into_any_element()
    }
}

fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn local_modified_time(modified: Option<i64>) -> Option<chrono::DateTime<chrono::Local>> {
    let timestamp = modified.filter(|value| *value > 0)?;
    Some(chrono::DateTime::from_timestamp(timestamp, 0)?.with_timezone(&chrono::Local))
}
