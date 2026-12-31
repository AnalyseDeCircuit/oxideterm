// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{AppearanceAction, CoreAppearancePage};
use crate::{
    BUILT_IN_THEME_ORDER, surface::nav::render_icon, theme_picker::appearance_theme_palette,
};
use gpui::{
    AnyElement, App, Div, FontWeight, MouseButton, SharedString, div, prelude::*, px, rgb, rgba,
};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
    ToolbarButtonOptions, icon_button, toolbar_button,
};
use oxideterm_settings::PersistedSettings;
use oxideterm_settings_model::{
    ThemeTarget, custom_theme_display_name, is_custom_theme_id, theme_ui_colors,
};
use oxideterm_theme::{AppUiColors, TerminalTheme};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ThemeGalleryFilter {
    #[default]
    All,
    Dark,
    Light,
    Classic,
    Mineral,
    Poetic,
    Custom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ThemeCollection {
    Classic,
    Mineral,
    Poetic,
    Custom,
}

fn builtin_theme_collection(id: &str) -> ThemeCollection {
    match id {
        "default" | "code-light" | "dracula" | "nord" | "nord-light" | "solarized-dark"
        | "solarized-light" | "one-dark" | "one-light" | "monokai" | "catppuccin-mocha"
        | "catppuccin-latte" | "github-dark" | "github-light" | "tokyo-night"
        | "tokyo-night-day" | "gruvbox-dark" | "gruvbox-light" | "rose-pine" | "rose-pine-dawn"
        | "kanagawa" | "kanagawa-lotus" | "synthwave-84" => ThemeCollection::Classic,
        "oxide" | "verdigris" | "silver-oxide" | "cuprite" | "chromium-oxide" | "paper-oxide"
        | "magnetite" | "cobalt" | "ochre" | "azurite" | "malachite" | "hematite" | "bismuth"
        | "porcelain" | "alabaster" | "celadon" | "wisteria" | "sandstone" => {
            ThemeCollection::Mineral
        }
        _ => ThemeCollection::Poetic,
    }
}

struct ThemeGalleryItem {
    id: String,
    label: String,
    is_custom: bool,
    is_light: bool,
    collection: ThemeCollection,
    ui: AppUiColors,
    terminal: TerminalTheme,
}

impl CoreAppearancePage<'_> {
    pub(crate) fn themes_page(
        &self,
        settings: &PersistedSettings,
        preview: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let mut content = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.three));

        content = content.child(self.themes_overview_card(settings, preview, cx));
        content = content.child(self.themes_gallery_card(settings));
        content.into_any_element()
    }

    fn themes_overview_card(
        &self,
        settings: &PersistedSettings,
        preview: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let mut rows = Vec::new();
        if let Some(preview) = preview {
            rows.push(preview);
        }
        let mut controls = self.appearance_mode_controls(settings, cx);
        controls.push(self.themes_scheme_slots(settings));
        rows.extend(self.separated_settings_rows(controls));
        self.appearance_card(self.i18n.t("settings_view.appearance.theme"), None, rows)
    }

    /// Dual Light / Dark theme slot selector showing each scheme's bound theme
    /// and mini palette swatch so users can edit either slot regardless of the
    /// active appearance mode.
    fn themes_scheme_slots(&self, settings: &PersistedSettings) -> AnyElement {
        let theme = self.tokens.ui;
        let selected_dark = self.edit_scheme.unwrap_or(self.system_dark);
        let active_dark = settings
            .appearance
            .active_scheme(self.system_dark)
            .map(|scheme| scheme.is_dark());
        let legacy_unassigned = !settings.appearance.follow_system_appearance
            && settings.appearance.manual_scheme.is_none();
        let target = self.theme_gallery_target;

        let slot_card = |dark: bool| {
            let is_editing = selected_dark == dark;
            let is_live = active_dark == Some(dark);
            let app_id = ThemeTarget::Application.scheme_id(settings, dark);
            let term_id = ThemeTarget::Terminal.scheme_id(settings, dark);
            let primary_id = match target {
                ThemeTarget::Application => app_id,
                ThemeTarget::Terminal => term_id,
            };
            let secondary_id = match target {
                ThemeTarget::Application => term_id,
                ThemeTarget::Terminal => app_id,
            };
            let primary_name = custom_theme_display_name(settings, primary_id);
            let secondary_name = (secondary_id != primary_id)
                .then(|| custom_theme_display_name(settings, secondary_id));
            let ui_colors = theme_ui_colors(settings, app_id);
            let term_colors = appearance_theme_palette(settings, term_id);
            let icon = if dark {
                "lucide/moon.svg"
            } else {
                "lucide/sun.svg"
            };
            let label = self.i18n.t(if dark {
                "settings_view.appearance.mode_dark"
            } else {
                "settings_view.appearance.mode_light"
            });

            let swatch_dot = |color: u32| {
                div()
                    .size(px(11.0))
                    .rounded_full()
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgba((theme.border_strong << 8) | 0x88))
                    .flex_none()
            };

            div()
                .id(("themes-scheme-slot", u64::from(dark)))
                .flex_1()
                .min_w(px(200.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(if is_editing {
                    rgb(theme.accent)
                } else {
                    rgb(theme.border)
                })
                .bg(if is_editing {
                    rgba((theme.accent << 8) | if theme.is_light() { 0x12 } else { 0x1c })
                } else {
                    rgb(theme.bg_panel)
                })
                .cursor_pointer()
                .hover(move |s| {
                    if is_editing {
                        s
                    } else {
                        s.bg(rgb(theme.bg_hover))
                            .border_color(rgb(theme.border_strong))
                    }
                })
                .on_click(self.click(AppearanceAction::Scheme(dark)))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(render_icon(
                            icon,
                            15.0,
                            rgb(if is_editing {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(if is_editing {
                                                    theme.text_heading
                                                } else {
                                                    theme.text_secondary
                                                }))
                                                .child(label),
                                        )
                                        .when(is_live, |row| {
                                            row.child(
                                                div()
                                                    .size(px(6.0))
                                                    .rounded_full()
                                                    .bg(rgb(theme.success))
                                                    .flex_none(),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                                .font_weight(if is_editing {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(rgb(theme.text))
                                                .child(primary_name),
                                        )
                                        .when_some(secondary_name, |row, secondary| {
                                            row.child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child(format!("· {secondary}")),
                                            )
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(swatch_dot(ui_colors.bg))
                        .child(swatch_dot(ui_colors.accent))
                        .child(swatch_dot(term_colors.background)),
                )
                .into_any_element()
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(self.tokens.spacing.two))
                    .child(slot_card(false))
                    .child(slot_card(true)),
            )
            .when(legacy_unassigned, |col| {
                col.child(
                    div()
                        .flex()
                        .justify_end()
                        .child(self.appearance_action_button(
                            "lucide/check.svg",
                            self.i18n.t("settings_view.appearance.use_current_scheme"),
                            self.press(AppearanceAction::Assign(selected_dark)),
                        )),
                )
            })
            .into_any_element()
    }

    fn themes_gallery_card(&self, settings: &PersistedSettings) -> AnyElement {
        let target = self.theme_gallery_target;
        let filter = self.theme_gallery_filter;
        let scheme = self.edit_scheme;
        let resolved_dark = scheme.unwrap_or(self.system_dark);
        let selected_id = if !self.desktop && scheme.is_none() {
            target.selected_id(settings)
        } else {
            target.scheme_id(settings, resolved_dark)
        };
        let app_selected_id = if !self.desktop && scheme.is_none() {
            ThemeTarget::Application.selected_id(settings)
        } else {
            ThemeTarget::Application.scheme_id(settings, resolved_dark)
        };

        let items = collect_theme_gallery_items(settings, target);
        let filtered: Vec<&ThemeGalleryItem> = items
            .iter()
            .filter(|item| match filter {
                ThemeGalleryFilter::All => true,
                ThemeGalleryFilter::Dark => !item.is_light,
                ThemeGalleryFilter::Light => item.is_light,
                ThemeGalleryFilter::Classic => item.collection == ThemeCollection::Classic,
                ThemeGalleryFilter::Mineral => item.collection == ThemeCollection::Mineral,
                ThemeGalleryFilter::Poetic => item.collection == ThemeCollection::Poetic,
                ThemeGalleryFilter::Custom => item.is_custom,
            })
            .collect();

        let target_specs = [
            (
                ThemeTarget::Application,
                self.i18n.t("settings_view.appearance.application_theme"),
            ),
            (
                ThemeTarget::Terminal,
                self.i18n.t("settings_view.appearance.terminal_theme"),
            ),
        ];
        let active_target_index = Some(usize::from(target == ThemeTarget::Terminal));
        let target_width = oxideterm_gpui_ui::tabs::spring_tabs_width(
            &self.tokens,
            220.0,
            340.0,
            target_specs.iter().map(|(_, label)| label.as_str()),
        );
        let target_tabs = oxideterm_gpui_ui::tabs::spring_tabs_list(
            &self.tokens,
            "themes-gallery-target-tabs",
            active_target_index,
            target_width,
            target_specs
                .into_iter()
                .enumerate()
                .map(|(index, (tab_target, label))| {
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                        &self.tokens,
                        label,
                        active_target_index == Some(index),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(AppearanceAction::ThemeGalleryTarget(tab_target)),
                    )
                    .into_any_element()
                })
                .collect(),
        );

        let header_actions = self.themes_gallery_actions(target, selected_id, app_selected_id);
        let top_bar = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(self.tokens.spacing.three))
            .child(target_tabs)
            .child(header_actions);

        let filter_bar = self.themes_gallery_filter_bar(filter, &items);

        let body = if filtered.is_empty() {
            self.themes_gallery_empty_state(target, filter)
        } else {
            let mut grid = div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(self.tokens.spacing.three));
            for item in filtered {
                let selected = item.id == selected_id;
                grid = grid.child(self.theme_gallery_tile(target, item, selected));
            }
            grid.into_any_element()
        };

        let header = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.three))
            .child(top_bar)
            .child(filter_bar);

        self.appearance_card_shell(header.into_any_element(), vec![body])
    }

    fn themes_gallery_actions(
        &self,
        target: ThemeTarget,
        selected_id: &str,
        app_selected_id: &str,
    ) -> Div {
        let mut actions = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.two));

        if target == ThemeTarget::Terminal && selected_id != app_selected_id {
            actions = actions.child(self.appearance_action_button(
                "lucide/copy.svg",
                self.i18n.t("settings_view.themes.match_app"),
                self.press(AppearanceAction::SyncTerminalToApp),
            ));
        }

        actions = actions.child(self.appearance_action_button(
            "lucide/plus.svg",
            self.i18n.t("settings_view.custom_theme.create"),
            self.press(AppearanceAction::New(target)),
        ));

        if self.desktop {
            actions = actions
                .child(self.appearance_action_button(
                    "lucide/upload.svg",
                    self.i18n.t("settings_view.appearance.theme_import"),
                    self.press(AppearanceAction::Import(target)),
                ))
                .child(self.appearance_action_button(
                    "lucide/download.svg",
                    self.i18n.t("settings_view.appearance.theme_export"),
                    self.press(AppearanceAction::Export(target)),
                ));
        }
        actions
    }

    fn themes_gallery_filter_bar(
        &self,
        active: ThemeGalleryFilter,
        items: &[ThemeGalleryItem],
    ) -> Div {
        let total = items.len();
        let dark_count = items.iter().filter(|i| !i.is_light).count();
        let light_count = items.iter().filter(|i| i.is_light).count();
        let classic_count = items
            .iter()
            .filter(|i| i.collection == ThemeCollection::Classic)
            .count();
        let mineral_count = items
            .iter()
            .filter(|i| i.collection == ThemeCollection::Mineral)
            .count();
        let poetic_count = items
            .iter()
            .filter(|i| i.collection == ThemeCollection::Poetic)
            .count();
        let custom_count = items.iter().filter(|i| i.is_custom).count();

        let specs = [
            (
                ThemeGalleryFilter::All,
                format!(
                    "{} ({total})",
                    self.i18n.t("settings_view.themes.filter_all")
                ),
            ),
            (
                ThemeGalleryFilter::Dark,
                format!(
                    "{} ({dark_count})",
                    self.i18n.t("settings_view.appearance.mode_dark")
                ),
            ),
            (
                ThemeGalleryFilter::Light,
                format!(
                    "{} ({light_count})",
                    self.i18n.t("settings_view.appearance.mode_light")
                ),
            ),
            (
                ThemeGalleryFilter::Classic,
                format!(
                    "{} ({classic_count})",
                    self.i18n.t("settings_view.themes.filter_classic")
                ),
            ),
            (
                ThemeGalleryFilter::Mineral,
                format!(
                    "{} ({mineral_count})",
                    self.i18n.t("settings_view.themes.filter_mineral")
                ),
            ),
            (
                ThemeGalleryFilter::Poetic,
                format!(
                    "{} ({poetic_count})",
                    self.i18n.t("settings_view.themes.filter_poetic")
                ),
            ),
            (
                ThemeGalleryFilter::Custom,
                format!(
                    "{} ({custom_count})",
                    self.i18n.t("settings_view.appearance.theme_group_custom")
                ),
            ),
        ];

        let mut bar = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.two));

        for (filter, label) in specs {
            let is_active = active == filter;
            let btn = toolbar_button(
                self.tokens,
                label,
                None,
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: if is_active {
                            ButtonVariant::Default
                        } else {
                            ButtonVariant::Outline
                        },
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                        disabled: false,
                    },
                    padding_x: Some(10.0),
                    height: Some(26.0),
                    ..ToolbarButtonOptions::default()
                },
            )
            .on_mouse_down(
                MouseButton::Left,
                self.press(AppearanceAction::ThemeGalleryFilter(filter)),
            );
            bar = bar.child(btn);
        }

        bar
    }

    fn themes_gallery_empty_state(
        &self,
        target: ThemeTarget,
        filter: ThemeGalleryFilter,
    ) -> AnyElement {
        let mut box_div = div()
            .w_full()
            .py(px(28.0))
            .px(px(16.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(oxideterm_gpui_ui::control_border_color(self.tokens))
            .bg(oxideterm_gpui_ui::control_soft_fill_color(self.tokens))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(self.tokens.spacing.three))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.themes.empty_custom")),
            );
        if filter == ThemeGalleryFilter::Custom {
            box_div = box_div.child(self.appearance_action_button(
                "lucide/plus.svg",
                self.i18n.t("settings_view.custom_theme.create"),
                self.press(AppearanceAction::New(target)),
            ));
        }
        box_div.into_any_element()
    }

    fn theme_gallery_tile(
        &self,
        target: ThemeTarget,
        item: &ThemeGalleryItem,
        selected: bool,
    ) -> AnyElement {
        let ui = &self.tokens.ui;
        let border = if selected {
            rgb(ui.accent)
        } else {
            oxideterm_gpui_ui::control_border_color(self.tokens)
        };
        let card_bg = if selected {
            rgba((ui.accent << 8) | 0x16)
        } else {
            oxideterm_gpui_ui::control_soft_fill_color(self.tokens)
        };

        let preview = match target {
            ThemeTarget::Application => render_app_theme_thumbnail(&item.ui, &item.terminal),
            ThemeTarget::Terminal => render_terminal_theme_thumbnail(&item.terminal),
        };

        let mut right_meta = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0));

        if item.is_custom {
            let edit_action = AppearanceAction::EditCustomTheme(target, item.id.clone());
            let dispatch = self.dispatch.clone();
            let icon_opts = IconButtonOptions {
                hover_background: Some(rgb(ui.bg_hover)),
                ..IconButtonOptions::opaque_toolbar(20.0, ButtonRadius::Sm)
            };
            right_meta = right_meta.child(
                icon_button(
                    self.tokens,
                    render_icon("lucide/pencil.svg", 11.0, rgb(ui.text_secondary)),
                    icon_opts,
                )
                .id(SharedString::from(format!("theme-tile-edit-{}", item.id)))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    dispatch(edit_action.clone(), cx);
                }),
            );
        }

        if selected {
            right_meta = right_meta.child(render_icon("lucide/check.svg", 13.0, rgb(ui.accent)));
        } else {
            let scheme_icon = if item.is_light {
                "lucide/sun.svg"
            } else {
                "lucide/moon.svg"
            };
            right_meta = right_meta.child(render_icon(scheme_icon, 11.0, rgb(ui.text_muted)));
        }

        let footer = div()
            .w_full()
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(rgb(if selected { ui.accent } else { ui.text }))
                    .child(item.label.clone()),
            )
            .child(right_meta);

        let tile_id = SharedString::from(format!("theme-tile-{target:?}-{}", item.id));
        div()
            .id(tile_id)
            .flex_grow(1.0)
            .flex_basis(px(184.0))
            .min_w(px(164.0))
            .max_w(px(268.0))
            .p(px(5.0))
            .rounded(px(self.tokens.radii.lg))
            .border_1()
            .border_color(border)
            .bg(card_bg)
            .cursor_pointer()
            .hover(|style| style.border_color(rgb(ui.accent)))
            .on_mouse_down(
                MouseButton::Left,
                self.press(AppearanceAction::SelectTheme(target, item.id.clone())),
            )
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(preview)
            .child(footer)
            .into_any_element()
    }
}

fn collect_theme_gallery_items(
    settings: &PersistedSettings,
    target: ThemeTarget,
) -> Vec<ThemeGalleryItem> {
    let mut ids: Vec<(String, bool)> = Vec::new();

    if !settings.custom_themes.is_empty() {
        let mut custom_ids: Vec<String> = settings.custom_themes.keys().cloned().collect();
        custom_ids.sort();
        ids.extend(custom_ids.into_iter().map(|id| (id, true)));
    }
    ids.extend(
        BUILT_IN_THEME_ORDER
            .oxide
            .iter()
            .map(|id| ((*id).to_owned(), false)),
    );
    ids.extend(
        BUILT_IN_THEME_ORDER
            .classic
            .iter()
            .map(|id| ((*id).to_owned(), false)),
    );

    ids.into_iter()
        .map(|(id, is_custom)| {
            let ui = theme_ui_colors(settings, &id);
            let terminal = appearance_theme_palette(settings, &id);
            let is_light = match target {
                ThemeTarget::Application => ui.is_light(),
                ThemeTarget::Terminal => is_light_hex_color(terminal.background),
            };
            let label = custom_theme_display_name(settings, &id);
            let is_custom = is_custom || is_custom_theme_id(&id);
            let collection = if is_custom {
                ThemeCollection::Custom
            } else {
                builtin_theme_collection(&id)
            };
            ThemeGalleryItem {
                is_custom,
                collection,
                id,
                label,
                is_light,
                ui,
                terminal,
            }
        })
        .collect()
}

fn render_app_theme_thumbnail(ui: &AppUiColors, terminal: &TerminalTheme) -> AnyElement {
    let titlebar = div()
        .w_full()
        .h(px(15.0))
        .px(px(6.0))
        .bg(rgb(ui.bg_secondary))
        .border_b_1()
        .border_color(rgb(ui.border))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.5))
        .child(div().size(px(4.5)).rounded_full().bg(rgb(terminal.red)))
        .child(div().size(px(4.5)).rounded_full().bg(rgb(terminal.yellow)))
        .child(div().size(px(4.5)).rounded_full().bg(rgb(terminal.green)));

    let sidebar = div()
        .w(px(38.0))
        .h_full()
        .p(px(5.0))
        .bg(rgb(ui.bg_panel))
        .border_r_1()
        .border_color(rgb(ui.border))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .h(px(5.0))
                .rounded(px(2.0))
                .bg(rgb(ui.accent)),
        )
        .child(
            div()
                .w(px(22.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(rgba((ui.text_muted << 8) | 0x66)),
        )
        .child(
            div()
                .w(px(26.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(rgba((ui.text_muted << 8) | 0x44)),
        );

    let main_card = div()
        .w_full()
        .flex_1()
        .p(px(6.0))
        .rounded(px(4.0))
        .bg(rgb(ui.bg_card))
        .border_1()
        .border_color(rgb(ui.border))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .w(px(38.0))
                        .h(px(4.5))
                        .rounded(px(2.0))
                        .bg(rgb(ui.text)),
                )
                .child(
                    div()
                        .w(px(24.0))
                        .h(px(4.5))
                        .rounded(px(2.0))
                        .bg(rgba((ui.text_muted << 8) | 0x80)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .w(px(48.0))
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(rgba((ui.text_muted << 8) | 0x55)),
                )
                .child(
                    div()
                        .w(px(18.0))
                        .h(px(7.0))
                        .rounded(px(3.0))
                        .bg(rgb(ui.accent)),
                ),
        );

    let body = div()
        .w_full()
        .flex_1()
        .flex()
        .flex_row()
        .child(sidebar)
        .child(
            div()
                .flex_1()
                .h_full()
                .p(px(6.0))
                .bg(rgb(ui.bg))
                .child(main_card),
        );

    div()
        .w_full()
        .h(px(74.0))
        .rounded(px(6.0))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(ui.border))
        .flex()
        .flex_col()
        .child(titlebar)
        .child(body)
        .into_any_element()
}

fn is_light_hex_color(hex: u32) -> bool {
    let r = ((hex >> 16) & 0xff) as f32;
    let g = ((hex >> 8) & 0xff) as f32;
    let b = (hex & 0xff) as f32;
    (0.299 * r + 0.587 * g + 0.114 * b) >= 145.0
}

fn render_terminal_theme_thumbnail(terminal: &TerminalTheme) -> AnyElement {
    let border_alpha = if is_light_hex_color(terminal.background) {
        rgba((terminal.foreground << 8) | 0x24)
    } else {
        rgba((terminal.foreground << 8) | 0x1c)
    };

    let bar = |width: f32, color: u32, alpha: u32| {
        div()
            .w(px(width))
            .h(px(4.5))
            .rounded_full()
            .bg(rgba((color << 8) | alpha))
    };

    let line1 = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(bar(16.0, terminal.green, 0xff))
        .child(bar(28.0, terminal.blue, 0xff))
        .child(bar(20.0, terminal.magenta, 0xff));

    let line2 = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(bar(40.0, terminal.foreground, 0xd8))
        .child(bar(22.0, terminal.cyan, 0xff))
        .child(bar(26.0, terminal.yellow, 0xff));

    let line3 = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(bar(32.0, terminal.foreground, 0x88))
        .child(bar(24.0, terminal.red, 0xff))
        .child(bar(18.0, terminal.bright_blue, 0xee));

    let palette_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(terminal.red)))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(terminal.green)))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(terminal.yellow)))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(terminal.blue)))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(terminal.magenta)))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(terminal.cyan)));

    div()
        .w_full()
        .h(px(74.0))
        .p(px(8.0))
        .rounded(px(6.0))
        .overflow_hidden()
        .bg(rgb(terminal.background))
        .border_1()
        .border_color(border_alpha)
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.5))
                .child(line1)
                .child(line2)
                .child(line3),
        )
        .child(palette_strip)
        .into_any_element()
}
