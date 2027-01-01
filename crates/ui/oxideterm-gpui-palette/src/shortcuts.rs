// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{prelude::*, *};
use oxideterm_gpui_ui::modal::{
    TauriBackdropRole, dialog_content, overlay_content_boundary, rounded_shell_child_radius,
    staged_overlay_root, staged_overlay_scrim,
};
use oxideterm_gpui_ui::motion::MotionDuration;
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_uniform_list},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::sync::Arc;
const SHORTCUTS_MODAL_LIST_MAX_HEIGHT: f32 = 420.0;
const SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT: f32 = 32.0;
const SHORTCUTS_MODAL_VIRTUAL_OVERSCAN: usize = 8; // Tauri shortcuts modal uses the same command-row rhythm.
#[derive(Clone)]
enum ShortcutsModalVirtualRow {
    Heading(String),
    Row {
        row: ShortcutModalRow,
        show_separator: bool,
    },
    Empty,
}

#[derive(Debug)]
pub struct ShortcutsModalState {
    pub open: bool,
    pub presence: oxideterm_gpui_ui::motion::ExitPresence,
    pub motion_generation: usize,
    pub exit_task: Option<Task<()>>,
    pub query: String,
    pub scroll_handle: UniformListScrollHandle,
}
impl ShortcutsModalState {
    pub fn reopen(&mut self) {
        self.exit_task = None;
        self.presence.reopen();
        if !self.open {
            self.motion_generation = self.motion_generation.wrapping_add(1);
        }
        self.open = true;
        self.query.clear();
        self.scroll_handle = UniformListScrollHandle::new();
    }
    pub fn finish_exit(&mut self, generation: u64) -> bool {
        if !self.presence.finish_exit(generation) {
            return false;
        }
        self.open = false;
        self.query.clear();
        self.exit_task = None;
        true
    }
}
pub trait ShortcutHost {
    fn close(&self, w: &mut Window, cx: &mut App);
    fn selectable(
        &self,
        scope: &str,
        key: &str,
        text: String,
        color: u32,
        cx: &mut App,
    ) -> AnyElement;
    fn search(&self, placeholder: String, cx: &mut App) -> AnyElement;
}
pub struct ShortcutFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub visible: bool,
    pub motion_generation: usize,
    pub scroll_handle: UniformListScrollHandle,
    pub host: Box<dyn ShortcutHost>,
}
#[derive(IntoElement)]
pub struct ShortcutDialog {
    frame: ShortcutFrame,
    rows: Arc<Vec<ShortcutsModalVirtualRow>>,
    shortcut_count: usize,
}
impl RenderOnce for ShortcutDialog {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        w.with_global_id("shortcuts-dialog".into(), |id, w| {
            w.with_element_state(id, |prev: Option<Entity<ShortcutView>>, _| {
                let view = if let Some(view) = prev {
                    view.update(cx, |v, _| v.0 = self);
                    view
                } else {
                    cx.new(|_| ShortcutView(self))
                };
                (view.clone(), view)
            })
        })
    }
}
struct ShortcutView(ShortcutDialog);
impl std::ops::Deref for ShortcutView {
    type Target = ShortcutFrame;
    fn deref(&self) -> &Self::Target {
        &self.0.frame
    }
}
impl ShortcutView {
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    fn render_shortcut_keycap(
        &self,
        shortcut: String,
        a11y_label: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = if let Some(label) = a11y_label {
            self.host.selectable(
                "shortcuts-modal-shortcut",
                label,
                shortcut,
                self.tokens.ui.text_muted,
                cx,
            )
        } else {
            div().child(shortcut).into_any_element()
        };
        div()
            .flex_none()
            .rounded(px(self.tokens.radii.sm))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x80))
            .bg(rgb(self.tokens.ui.bg_panel))
            .px(px(6.0))
            .py(px(2.0))
            .font_family(self.mono_font.clone())
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .line_height(px(14.0))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(content)
            .into_any_element()
    }

    fn render_shortcut_modal_row(
        &self,
        row: ShortcutModalRow,
        show_separator: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Tauri KeyboardShortcutsModal renders each item as
        // `flex items-center justify-between`: the label owns the left side and
        // the kbd badge stays pinned to the row's right edge. Keep the explicit
        // full-width/flex split here so GPUI virtual rows do not shrink to
        // content and pull shortcuts next to the text.
        div()
            .w_full()
            .h(px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .when(show_separator, |item| {
                item.border_b_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x33))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.host.selectable(
                        "shortcuts-modal-label",
                        &row.shortcut,
                        row.label.clone(),
                        self.tokens.ui.text,
                        cx,
                    )),
            )
            .child(self.render_shortcut_keycap(row.shortcut, Some(&row.label), cx))
            .into_any_element()
    }

    fn render_shortcuts_modal_virtual_row(
        &self,
        row: ShortcutsModalVirtualRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match row {
            ShortcutsModalVirtualRow::Heading(title) => div()
                .h(px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(Self::render_lucide_icon(
                    LucideIcon::Keyboard,
                    12.0,
                    rgb(self.tokens.ui.text_muted),
                ))
                .child(self.host.selectable(
                    "shortcuts-modal-heading",
                    &title,
                    title.to_uppercase(),
                    self.tokens.ui.text_muted,
                    cx,
                ))
                .into_any_element(),
            ShortcutsModalVirtualRow::Row {
                row,
                show_separator,
            } => self.render_shortcut_modal_row(row, show_separator, cx),
            ShortcutsModalVirtualRow::Empty => div()
                .h(px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.host.selectable(
                    "shortcuts-modal-empty",
                    "shortcuts_modal.no_results",
                    self.i18n.t("shortcuts_modal.no_results"),
                    self.tokens.ui.text_muted,
                    cx,
                ))
                .into_any_element(),
        }
    }
}

impl Render for ShortcutView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shortcut_count = self.0.shortcut_count;
        let query_placeholder = self.i18n.t("shortcuts_modal.search_placeholder");
        let row_count = self.0.rows.len();
        let rows_height = (row_count as f32 * SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT)
            .min(SHORTCUTS_MODAL_LIST_MAX_HEIGHT);
        let virtual_rows = self.0.rows.clone();
        let entity = cx.entity();
        let visible = self.visible;
        let card = overlay_content_boundary(
            dialog_content(&self.tokens)
                .w(px(600.0))
                .child(
                    div()
                        .h(px(44.0))
                        .px(px(16.0))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .border_b_1()
                        .border_color(rgb(self.tokens.ui.border))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Search,
                            16.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(self.host.search(query_placeholder, cx))
                        .child(
                            div()
                                .flex_none()
                                .rounded(px(self.tokens.radii.sm))
                                .border_1()
                                .border_color(rgb(self.tokens.ui.border))
                                .bg(rgb(self.tokens.ui.bg))
                                .px(px(6.0))
                                .py(px(2.0))
                                .font_family(self.mono_font.clone())
                                .text_size(px(10.0))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(if cfg!(target_os = "macos") {
                                    "⌘/".to_string()
                                } else {
                                    "Ctrl+/".to_string()
                                }),
                        ),
                )
                .child(
                    div()
                        .h(px(rows_height))
                        .max_h(px(SHORTCUTS_MODAL_LIST_MAX_HEIGHT))
                        .px(px(16.0))
                        .py(px(4.0))
                        .child(tauri_virtual_uniform_list(
                            "shortcuts-modal-virtual-list",
                            row_count,
                            self.scroll_handle.clone(),
                            TauriVirtualListSpec::new(
                                px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT),
                                SHORTCUTS_MODAL_VIRTUAL_OVERSCAN,
                            ),
                            move |range, _window, cx| {
                                range
                                    .map(|row_index| {
                                        let row = virtual_rows[row_index].clone();
                                        entity.update(cx, |this, cx| {
                                            this.render_shortcuts_modal_virtual_row(row, cx)
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            },
                        )),
                )
                .child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(rgb(self.tokens.ui.border))
                        .bg(rgb(self.tokens.ui.bg_panel))
                        // Modern `dialog_content` clips via `.clip_rounded()`; keep manual
                        // bottom rounding only for classic mode.
                        .when(!self.tokens.is_modern_shell(), |footer| {
                            footer.rounded_b(px(rounded_shell_child_radius(self.tokens.radii.md)))
                        })
                        .text_size(px(11.0))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.i18n.t("shortcuts_modal.footer_hint"))
                        .child(div().font_family(self.mono_font.clone()).child(format!(
                            "{} {}",
                            shortcut_count,
                            self.i18n.t("shortcuts_modal.shortcut_count")
                        ))),
                ),
        );
        staged_overlay_root()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    this.host.close(window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, window, cx| {
                    this.host.close(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(staged_overlay_scrim(
                &self.tokens,
                ("shortcuts-modal-scrim", self.motion_generation),
                TauriBackdropRole::Dialog,
                visible,
            ))
            .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                &self.tokens,
                ("shortcuts-modal-motion", self.motion_generation),
                div().child(card),
                8.0,
                0.95,
                gpui::point(0.5, 0.5),
                MotionDuration::Control,
                visible,
            ))
            .into_any_element()
    }
}
impl ShortcutFrame {
    pub fn dialog(self, query: &str, binding: impl Fn(&str) -> Option<String>) -> ShortcutDialog {
        let categories = self.filtered_shortcut_categories(query, binding);
        ShortcutDialog {
            frame: self,
            shortcut_count: categories.iter().map(|group| group.rows.len()).sum(),
            rows: Arc::new(shortcuts_modal_virtual_rows(categories)),
        }
    }
    fn filtered_shortcut_categories(
        &self,
        query: &str,
        binding: impl Fn(&str) -> Option<String>,
    ) -> Vec<ShortcutModalCategory> {
        let query = query.trim().to_lowercase();
        self.shortcut_modal_categories(binding)
            .into_iter()
            .filter_map(|mut category| {
                category.rows.retain(|row| {
                    query.is_empty()
                        || row.label.to_lowercase().contains(&query)
                        || row.shortcut.to_lowercase().contains(&query)
                        || category.title.to_lowercase().contains(&query)
                });
                if category.rows.is_empty() {
                    None
                } else {
                    Some(category)
                }
            })
            .collect()
    }

    fn shortcut_modal_categories(
        &self,
        binding: impl Fn(&str) -> Option<String>,
    ) -> Vec<ShortcutModalCategory> {
        let registry_row = |action_id: &str, label_key: &str| {
            binding(action_id).map(|shortcut| ShortcutModalRow {
                label: self.i18n.t(label_key),
                shortcut,
            })
        };
        let tab_range = binding("app.goToTab1").map(|shortcut| ShortcutModalRow {
            label: self.i18n.t("settings_view.help.shortcut_go_to_tab"),
            shortcut: format!("{}1-9", shortcut.trim_end_matches('1')),
        });
        let pane_nav = binding("split.navLeft").map(|shortcut| ShortcutModalRow {
            label: self.i18n.t("settings_view.help.shortcut_nav_pane"),
            shortcut: format!("{}Arrow", shortcut.trim_end_matches('←')),
        });

        let mut categories = vec![
            ShortcutModalCategory::new(
                self.i18n.t("settings_view.help.category_app"),
                [
                    registry_row("app.newTerminal", "settings_view.help.shortcut_new_tab"),
                    registry_row(
                        "app.shellLauncher",
                        "settings_view.help.shortcut_shell_launcher",
                    ),
                    registry_row("app.closeTab", "settings_view.help.shortcut_close_tab"),
                    registry_row(
                        "app.closeOtherTabs",
                        "settings_view.help.shortcut_close_other_tabs",
                    ),
                    registry_row("app.nextTab", "settings_view.help.shortcut_next_tab"),
                    registry_row("app.prevTab", "settings_view.help.shortcut_prev_tab"),
                    tab_range,
                    registry_row(
                        "app.newConnection",
                        "settings_view.help.shortcut_new_connection",
                    ),
                    registry_row("app.navBack", "settings_view.help.shortcut_nav_back"),
                    registry_row("app.navForward", "settings_view.help.shortcut_nav_forward"),
                    registry_row(
                        "app.commandPalette",
                        "settings_view.help.shortcut_command_palette",
                    ),
                    registry_row(
                        "app.toggleSidebar",
                        "settings_view.help.shortcut_toggle_sidebar",
                    ),
                    registry_row("app.settings", "settings_view.help.shortcut_settings"),
                    registry_row("app.zenMode", "settings_view.help.shortcut_zen_mode"),
                    registry_row(
                        "app.privacyMode",
                        "settings_view.help.shortcut_privacy_mode",
                    ),
                    registry_row(
                        "app.showShortcuts",
                        "settings_view.help.shortcut_keyboard_shortcuts",
                    ),
                    registry_row(
                        "app.fontIncrease",
                        "settings_view.help.shortcut_font_increase",
                    ),
                    registry_row(
                        "app.fontDecrease",
                        "settings_view.help.shortcut_font_decrease",
                    ),
                    registry_row("app.fontReset", "settings_view.help.shortcut_font_reset"),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            ShortcutModalCategory::new(
                self.i18n.t("settings_view.help.category_terminal"),
                [
                    registry_row("terminal.search", "settings_view.help.shortcut_find"),
                    registry_row("terminal.paste", "settings_view.help.shortcut_paste"),
                    registry_row("terminal.aiPanel", "settings_view.help.shortcut_ai_panel"),
                    registry_row(
                        "terminal.recording",
                        "settings_view.help.shortcut_recording",
                    ),
                    registry_row(
                        "terminal.duplicate",
                        "settings_view.help.shortcut_duplicate_terminal",
                    ),
                    registry_row(
                        "terminal.closePanel",
                        "settings_view.help.shortcut_close_panel",
                    ),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            ShortcutModalCategory::new(
                self.i18n.t("settings_view.help.category_split"),
                [
                    registry_row("split.horizontal", "settings_view.help.shortcut_split_h"),
                    registry_row("split.vertical", "settings_view.help.shortcut_split_v"),
                    registry_row("split.closePane", "settings_view.help.shortcut_close_pane"),
                    pane_nav,
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
        ];

        for (category_key, shortcut_rows) in shortcut_reference_rows() {
            categories.push(ShortcutModalCategory::new(
                self.i18n.t(category_key),
                shortcut_rows
                    .into_iter()
                    .map(|(label_key, mac, other)| ShortcutModalRow {
                        label: self.i18n.t(label_key),
                        shortcut: if cfg!(target_os = "macos") {
                            mac.to_string()
                        } else {
                            other.to_string()
                        },
                    })
                    .collect(),
            ));
        }

        categories.push(ShortcutModalCategory::new(
            self.i18n.t("settings_view.help.category_palette"),
            [
                registry_row("palette.eventLog", "settings_view.help.shortcut_event_log"),
                registry_row(
                    "palette.aiSidebar",
                    "settings_view.help.shortcut_ai_sidebar",
                ),
                registry_row("palette.broadcast", "settings_view.help.shortcut_broadcast"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ));

        categories
    }
}
#[derive(Clone)]
struct ShortcutModalCategory {
    title: String,
    rows: Vec<ShortcutModalRow>,
}

impl ShortcutModalCategory {
    fn new(title: String, rows: Vec<ShortcutModalRow>) -> Self {
        Self { title, rows }
    }
}

#[derive(Clone)]
struct ShortcutModalRow {
    label: String,
    shortcut: String,
}

fn shortcuts_modal_virtual_rows(
    categories: Vec<ShortcutModalCategory>,
) -> Vec<ShortcutsModalVirtualRow> {
    if categories.is_empty() {
        return vec![ShortcutsModalVirtualRow::Empty];
    }

    let mut rows = Vec::new();
    for category in categories {
        rows.push(ShortcutsModalVirtualRow::Heading(category.title));
        let row_count = category.rows.len();
        for (index, row) in category.rows.into_iter().enumerate() {
            rows.push(ShortcutsModalVirtualRow::Row {
                row,
                show_separator: index + 1 < row_count,
            });
        }
    }
    rows
}

fn shortcut_reference_rows() -> Vec<(
    &'static str,
    Vec<(&'static str, &'static str, &'static str)>,
)> {
    vec![
        (
            "settings_view.help.category_file_manager",
            vec![
                ("settings_view.help.shortcut_select_all", "⌘A", "Ctrl+A"),
                ("settings_view.help.shortcut_copy", "⌘C", "Ctrl+C"),
                ("settings_view.help.shortcut_cut", "⌘X", "Ctrl+X"),
                ("settings_view.help.shortcut_paste", "⌘V", "Ctrl+V"),
                ("settings_view.help.shortcut_rename", "F2", "F2"),
                ("settings_view.help.shortcut_delete", "Delete", "Delete"),
                ("settings_view.help.shortcut_quick_look", "Space", "Space"),
                ("settings_view.help.shortcut_open", "Enter", "Enter"),
            ],
        ),
        (
            "settings_view.help.category_sftp",
            vec![
                ("settings_view.help.shortcut_select_all", "⌘A", "Ctrl+A"),
                ("settings_view.help.shortcut_quick_look", "Space", "Space"),
                (
                    "settings_view.help.shortcut_sftp_enter_dir",
                    "Enter",
                    "Enter",
                ),
                ("settings_view.help.shortcut_sftp_upload", "→", "→"),
                ("settings_view.help.shortcut_sftp_download", "←", "←"),
                ("settings_view.help.shortcut_rename", "F2", "F2"),
                ("settings_view.help.shortcut_delete", "Delete", "Delete"),
            ],
        ),
        (
            "settings_view.help.category_editor",
            vec![
                ("settings_view.help.shortcut_save", "⌘S", "Ctrl+S"),
                ("settings_view.help.shortcut_find", "⌘F", "Ctrl+F"),
                ("settings_view.help.shortcut_copy", "⌘C", "Ctrl+C"),
                ("settings_view.help.shortcut_paste", "⌘V", "Ctrl+V"),
                ("settings_view.help.shortcut_close", "Esc", "Esc"),
            ],
        ),
    ]
}
