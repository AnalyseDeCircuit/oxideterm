#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
pub use desktop::HelpPage;

mod documents;
pub use documents::SettingsMarkdownDialog;
#[cfg(not(target_family = "wasm"))]
mod release_history_dialog;
#[cfg(not(target_family = "wasm"))]
pub use release_history_dialog::{
    ReleaseHistoryDialog, ReleaseHistoryDialogFrame, ReleaseHistoryDispatch,
};

use std::{ops::Deref, rc::Rc};

use gpui::{AnyElement, App, MouseButton, MouseDownEvent, Window, div, prelude::*, px, rgb, rgba};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonIconPosition,
    ToolbarButtonOptions, toolbar_button,
};
use oxideterm_gpui_ui::segmented_control::{
    SegmentedControlOptions, segmented_control, sunken_segmented_item,
};
use oxideterm_settings::DiagnosticsLogLevel;
use oxideterm_settings_model::SettingsSectionId;

use crate::{
    SettingsSelect,
    components::{SettingsControls, SettingsWindowRequest, settings_mono_font_family},
    set_auto_check_updates, set_diagnostics_log_level, set_show_terminal_performance_overlay,
    surface::nav::render_icon,
    update_channel_label, update_source_label,
};

const HELP_WEBSITE_URL: &str = "https://oxideterm.app";
const HELP_DOCUMENTATION_URL: &str = "https://oxideterm.app/docs";
const HELP_GITHUB_URL: &str = "https://github.com/AnalyseDeCircuit/oxideterm";
const HELP_ATOMGIT_URL: &str = "https://atomgit.com/AnalyseDeCircuit/oxideterm";
const HELP_PLUGINS_URL: &str = "https://github.com/AnalyseDeCircuit/oxideterm-plugins";
const HELP_MOBILE_URL: &str = "https://github.com/AnalyseDeCircuit/OxideTerm-mobile";
const HELP_ISSUES_URL: &str = "https://github.com/AnalyseDeCircuit/oxideterm/issues";
const HELP_WECHAT_GROUP_URL: &str = "https://github.com/AnalyseDeCircuit/oxideterm/issues/752";
const HELP_DISCUSSIONS_URL: &str = "https://github.com/AnalyseDeCircuit/oxideterm/discussions";
// Product and library names stay untranslated so every locale uses their canonical spelling.
const HELP_TECH_BADGES: [(&str, u32); 14] = [
    ("Rust", 0xf97316),
    ("GPUI", 0x38bdf8),
    ("Tokio", 0x3b82f6),
    ("alacritty_terminal", 0xf46d01),
    ("russh", 0xeab308),
    ("rustls / aws-lc-rs", 0x10b981),
    ("tree-sitter", 0x14b8a6),
    ("Wasmtime / WASI", 0xa855f7),
    ("MCP (rmcp)", 0x8b5cf6),
    ("ACP", 0xec4899),
    ("kube-rs", 0x6366f1),
    ("redb", 0x22c55e),
    ("SQLite", 0x06b6d4),
    ("Argon2", 0xf43f5e),
];

#[derive(Clone, Copy)]
pub enum HelpRequest {
    Check,
    Download,
    Install,
    Cancel,
    SkipVersion,
    ReleaseNotes,
    ReleaseHistory,
    Legal,
    ThirdParty,
    Logs,
    Url(&'static str),
}

pub(crate) struct HelpPresentation<'a> {
    pub controls: SettingsControls<'a>,
    pub year: &'a str,
    pub community_expanded: bool,
    pub toggle_community: Rc<dyn Fn(&mut App)>,
    pub dispatch: Rc<dyn Fn(HelpRequest, &mut App)>,
}

impl<'a> Deref for HelpPresentation<'a> {
    type Target = SettingsControls<'a>;

    fn deref(&self) -> &Self::Target {
        &self.controls
    }
}

impl HelpPresentation<'_> {
    fn action(
        &self,
        request: HelpRequest,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| {
            dispatch(request, cx);
            cx.stop_propagation();
        }
    }
    pub(crate) fn section(&self, section: SettingsSectionId, cx: &App) -> AnyElement {
        match section {
            SettingsSectionId::HelpVersion => self.help_version_card(false, None, cx),
            SettingsSectionId::HelpDiagnostics => self.help_diagnostics_card(false, cx),
            SettingsSectionId::HelpTechStack => self.help_tech_stack_card(),
            SettingsSectionId::HelpResources => self.help_resources_card(cx),
            SettingsSectionId::HelpSafety => self.help_safety_card(),
            SettingsSectionId::HelpLegal => self.help_legal_card(cx),
            _ => div().into_any_element(),
        }
    }

    pub(crate) fn browser_section(
        &self,
        section: SettingsSectionId,
        export: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
        cx: &App,
    ) -> AnyElement {
        match section {
            SettingsSectionId::HelpVersion => self.settings_card(
                "settings_view.help.version_info",
                "",
                self.separated_settings_rows(vec![
                    self.help_key_value_row(
                        "settings_view.help.app_name",
                        "OxideTerm Web".into(),
                        false,
                        cx,
                    ),
                    self.help_key_value_row(
                        "settings_view.help.version",
                        oxideterm_environment::app_version().into(),
                        true,
                        cx,
                    ),
                ]),
            ),
            SettingsSectionId::HelpDiagnostics => {
                let Some(download) = export else {
                    return div().into_any_element();
                };
                let button = toolbar_button(
                    self.tokens,
                    self.i18n.t("settings_view.help.memory_export"),
                    Some(render_icon(
                        "lucide/download.svg",
                        14.,
                        rgb(self.tokens.ui.text),
                    )),
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            radius: ButtonRadius::Md,
                            disabled: false,
                        },
                        ..Default::default()
                    },
                )
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    download(w, cx);
                    cx.stop_propagation();
                })
                .into_any_element();
                let row = self.setting_row(
                    "settings_view.help.browser_report",
                    "settings_view.help.browser_report_hint",
                    button,
                    cx,
                );
                self.settings_card("settings_view.help.diagnostics", "", vec![row])
            }
            SettingsSectionId::HelpTechStack => self.tech_badges(&[
                ("Rust", 0xf97316),
                ("GPUI", 0x38bdf8),
                ("WebAssembly", 0xa855f7),
                ("wgpu", 0x3b82f6),
                ("alacritty_terminal", 0xf46d01),
            ]),
            _ => self.section(section, cx),
        }
    }

    fn help_version_card(
        &self,
        is_portable: bool,
        update_footer: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let channel_label = update_channel_label(self.settings.general.update_channel, &self.i18n);
        let source_label = update_source_label(self.settings.general.update_source, &self.i18n);
        let mut rows = self.separated_settings_rows(vec![
            self.help_key_value_row(
                "settings_view.help.app_name",
                "OxideTerm".to_string(),
                false,
                cx,
            ),
            self.help_key_value_row(
                "settings_view.help.version",
                oxideterm_environment::app_version().to_string(),
                true,
                cx,
            ),
            self.help_portable_or_channel_row(is_portable, channel_label, cx),
            self.help_update_source_row(source_label, cx),
            self.bool_row(
                "settings_view.help.auto_check_updates",
                "settings_view.help.auto_check_updates_hint",
                self.settings.general.auto_check_updates,
                set_auto_check_updates,
                cx,
            ),
        ]);
        rows.extend(update_footer);
        self.settings_card("settings_view.help.version_info", "", rows)
    }

    fn help_diagnostics_card(&self, open_logs: bool, cx: &App) -> AnyElement {
        let choices = [
            (DiagnosticsLogLevel::Off, "settings_view.help.log_level_off"),
            (
                DiagnosticsLogLevel::Standard,
                "settings_view.help.log_level_standard",
            ),
            (
                DiagnosticsLogLevel::Debug,
                "settings_view.help.log_level_debug",
            ),
        ];
        let current = self.settings.diagnostics.log_level;
        let active_index = choices
            .iter()
            .position(|(level, _)| *level == current)
            .unwrap_or(1);
        let items = choices
            .iter()
            .map(|&(level, label)| {
                let active = level == current;
                let dispatch = self.controls.dispatch.clone();
                sunken_segmented_item(self.tokens, self.i18n.t(label), active)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        if !active {
                            dispatch(
                                SettingsWindowRequest::Edit(Box::new(move |settings| {
                                    set_diagnostics_log_level(settings, level);
                                })),
                                window,
                                cx,
                            );
                        }
                        cx.stop_propagation();
                    })
                    .into_any_element()
            })
            .collect();
        let log_level_control = div()
            .w(px(self.tokens.metrics.settings_select_width))
            .flex_none()
            .child(segmented_control(
                self.tokens,
                "diagnostics-log-level-segmented",
                SegmentedControlOptions::new(active_index, active_index, choices.len()).sunken(),
                items,
            ))
            .into_any_element();

        let mut rows = vec![
            self.setting_row(
                "settings_view.help.log_level",
                "settings_view.help.log_level_hint",
                log_level_control,
                cx,
            ),
            self.bool_row(
                "settings_view.terminal.show_performance_overlay",
                "settings_view.terminal.show_performance_overlay_hint",
                self.settings.terminal.show_fps_overlay,
                set_show_terminal_performance_overlay,
                cx,
            ),
        ];
        if open_logs {
            rows.push(self.help_action_row(
                "settings_view.help.open_logs",
                "settings_view.help.open_logs_hint",
                self.i18n.t("settings_view.help.open"),
                "lucide/folder-open.svg",
                HelpRequest::Logs,
                cx,
            ));
        }
        self.settings_card(
            "settings_view.help.diagnostics",
            "",
            self.separated_settings_rows(rows),
        )
    }

    fn help_tech_stack_card(&self) -> AnyElement {
        self.tech_badges(&HELP_TECH_BADGES)
    }

    fn tech_badges(&self, stack: &[(&'static str, u32)]) -> AnyElement {
        let mono_font = settings_mono_font_family(self.settings);
        let mut badges = div().flex().flex_row().flex_wrap().gap(px(8.0));
        for &(label, color) in stack {
            badges = badges.child(
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(rgba((color << 8) | 0x40))
                    .bg(rgba((color << 8) | 0x26))
                    .px(px(10.0))
                    .py(px(4.0))
                    .font_family(mono_font.clone())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(color))
                    .child(label),
            );
        }

        self.settings_card(
            "settings_view.help.tech_stack",
            "",
            vec![badges.into_any_element()],
        )
    }

    fn help_resources_card(&self, cx: &App) -> AnyElement {
        let links = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(self.help_resource_link(
                "settings_view.help.website",
                HELP_WEBSITE_URL,
                "lucide/external-link.svg",
                cx,
            ))
            .child(self.help_resource_link(
                "settings_view.help.documentation",
                HELP_DOCUMENTATION_URL,
                "lucide/book-open.svg",
                cx,
            ))
            .child(self.help_resource_link(
                "settings_view.help.github",
                HELP_GITHUB_URL,
                "lucide/git-fork.svg",
                cx,
            ))
            .child(self.help_resource_link(
                "settings_view.help.atomgit_mirror",
                HELP_ATOMGIT_URL,
                "lucide/cloud.svg",
                cx,
            ))
            .child(self.help_resource_link(
                "settings_view.help.plugins_repo",
                HELP_PLUGINS_URL,
                "lucide/puzzle.svg",
                cx,
            ))
            .child(self.help_resource_link(
                "settings_view.help.mobile_app",
                HELP_MOBILE_URL,
                "lucide/app-window.svg",
                cx,
            ))
            .child(self.help_resource_link(
                "settings_view.help.issues",
                HELP_ISSUES_URL,
                "lucide/help-circle.svg",
                cx,
            ))
            .child(self.help_community_row(cx))
            .into_any_element();

        self.settings_card("settings_view.help.resources", "", vec![links])
    }

    fn help_community_row(&self, _: &App) -> AnyElement {
        let toggle = self.toggle_community.clone();
        let chevron = if self.community_expanded {
            "lucide/chevron-down.svg"
        } else {
            "lucide/chevron-right.svg"
        };
        let mut container = div().w_full().flex().flex_col().gap(px(4.0)).child(
            div()
                .rounded(px(self.tokens.radii.md))
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgb(self.tokens.ui.bg_hover)))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    toggle(cx);
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(render_icon(
                            "lucide/message-square.svg",
                            18.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .text_color(rgb(self.tokens.ui.text))
                                .child(self.i18n.t("settings_view.help.community")),
                        ),
                )
                .child(render_icon(chevron, 14.0, rgb(self.tokens.ui.text_muted))),
        );

        if self.community_expanded {
            container = container.child(
                div()
                    .ml(px(20.0))
                    .pl(px(12.0))
                    .border_l_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(self.help_community_option(
                        "settings_view.help.community_wechat",
                        "settings_view.help.community_wechat_hint",
                        HELP_WECHAT_GROUP_URL,
                        "lucide/message-square.svg",
                    ))
                    .child(self.help_community_option(
                        "settings_view.help.community_discussions",
                        "settings_view.help.community_discussions_hint",
                        HELP_DISCUSSIONS_URL,
                        "lucide/git-fork.svg",
                    )),
            );
        }

        container.into_any_element()
    }

    fn help_community_option(
        &self,
        label_key: &str,
        hint_key: &str,
        url: &'static str,
        icon: &'static str,
    ) -> AnyElement {
        div()
            .rounded(px(self.tokens.radii.sm))
            .px(px(10.0))
            .py(px(8.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .cursor_pointer()
            .hover(|row| row.bg(rgb(self.tokens.ui.bg_hover)))
            .on_mouse_down(MouseButton::Left, self.action(HelpRequest::Url(url)))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(render_icon(icon, 16.0, rgb(self.tokens.ui.text_muted)))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(self.i18n.t(label_key)),
                            )
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(self.i18n.t(hint_key)),
                            ),
                    ),
            )
            .child(render_icon(
                "lucide/external-link.svg",
                14.0,
                rgb(self.tokens.ui.text_muted),
            ))
            .into_any_element()
    }

    fn help_safety_card(&self) -> AnyElement {
        // Keep product guardrails visible without turning them into a blocking legal agreement.
        let usage_group = self.help_safety_group(
            "settings_view.help.safety_group_usage",
            &[
                (
                    "lucide/shield-check.svg",
                    self.tokens.ui.accent,
                    "settings_view.help.safety_authorized_title",
                    "settings_view.help.safety_authorized",
                ),
                (
                    "lucide/network.svg",
                    self.tokens.ui.accent,
                    "settings_view.help.safety_connections_title",
                    "settings_view.help.safety_connections",
                ),
                (
                    "lucide/shield-alert.svg",
                    self.tokens.ui.warning,
                    "settings_view.help.safety_prohibited_title",
                    "settings_view.help.safety_prohibited",
                ),
            ],
        );
        let privacy_group = self.help_safety_group(
            "settings_view.help.safety_group_privacy",
            &[
                (
                    "lucide/lock.svg",
                    self.tokens.ui.success,
                    "settings_view.help.safety_privacy_title",
                    "settings_view.help.safety_privacy",
                ),
                (
                    "lucide/key-round.svg",
                    self.tokens.ui.accent,
                    "settings_view.help.safety_secrets_title",
                    "settings_view.help.safety_secrets",
                ),
                (
                    "lucide/bot.svg",
                    self.tokens.ui.accent,
                    "settings_view.help.safety_ai_title",
                    "settings_view.help.safety_ai",
                ),
            ],
        );
        let columns = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(24.0))
            .child(usage_group)
            .child(privacy_group)
            .into_any_element();

        self.settings_card("settings_view.help.safety_title", "", vec![columns])
    }

    fn help_safety_group(
        &self,
        header_key: &str,
        items: &[(&'static str, u32, &'static str, &'static str)],
    ) -> AnyElement {
        let mut group = div()
            .flex_1()
            .min_w(px(300.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .pb(px(8.0))
                    .border_b_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x40))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t(header_key)),
            );
        for &(icon, tint, title_key, body_key) in items {
            group = group.child(self.help_safety_row(icon, tint, title_key, body_key));
        }
        group.into_any_element()
    }

    fn help_safety_row(
        &self,
        icon: &'static str,
        tint: u32,
        title_key: &str,
        body_key: &str,
    ) -> AnyElement {
        div()
            .flex()
            .items_start()
            .gap(px(10.0))
            .child(
                div()
                    .mt(px(1.0))
                    .size(px(26.0))
                    .flex_shrink_0()
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((tint << 8) | 0x38))
                    .bg(rgba((tint << 8) | 0x1f))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(render_icon(icon, 14.0, rgb(tint))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t(title_key)),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t(body_key)),
                    ),
            )
            .into_any_element()
    }

    fn help_legal_card(&self, cx: &App) -> AnyElement {
        let copyright = self
            .i18n
            .t("settings_view.help.copyright")
            .replace("{{year}}", self.year)
            .replace("{{author}}", "AnalyseDeCircuit");

        div()
            .w_full()
            .pt(px(16.0))
            .pb(px(8.0))
            .border_t_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child((self.label)(
                "settings-help-legal",
                "copyright",
                copyright,
                self.tokens.ui.text,
                cx,
            ))
            .child((self.label)(
                "settings-help-legal",
                "license",
                self.i18n.t("settings_view.help.license"),
                self.tokens.ui.text_muted,
                cx,
            ))
            .child(
                div()
                    .mt(px(6.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(self.help_outline_button(
                        self.i18n.t("settings_view.help.disclaimer"),
                        "lucide/shield.svg",
                        HelpRequest::Legal,
                        cx,
                    ))
                    .child(self.help_outline_button(
                        self.i18n.t("settings_view.help.third_party_notices"),
                        "lucide/book-open.svg",
                        HelpRequest::ThirdParty,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn help_portable_or_channel_row(
        &self,
        is_portable: bool,
        channel_label: String,
        cx: &App,
    ) -> AnyElement {
        if is_portable {
            return self.setting_row(
                "settings_view.help.portable_mode",
                "settings_view.help.portable_mode_hint",
                self.help_pill_badge(
                    self.i18n.t("settings_view.help.portable_updates"),
                    self.tokens.ui.text,
                ),
                cx,
            );
        }

        self.setting_row(
            "settings_view.help.update_channel",
            "settings_view.help.update_channel_hint",
            self.settings_select_control(
                SettingsSelect::UpdateChannel,
                channel_label,
                false,
                Some(self.tokens.metrics.settings_select_width),
                cx,
            ),
            cx,
        )
    }

    fn help_update_source_row(&self, source_label: String, cx: &App) -> AnyElement {
        self.setting_row(
            "settings_view.help.update_source",
            "settings_view.help.update_source_hint",
            self.settings_select_control(
                SettingsSelect::UpdateSource,
                source_label,
                false,
                Some(self.tokens.metrics.settings_select_width),
                cx,
            ),
            cx,
        )
    }

    fn help_key_value_row(
        &self,
        label_key: &str,
        value: String,
        mono: bool,
        cx: &App,
    ) -> AnyElement {
        let mut value_el = div()
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(self.tokens.ui.text))
            .child((self.label)(
                "settings-help-value",
                label_key,
                value,
                self.tokens.ui.text,
                cx,
            ));
        if mono {
            value_el = value_el.font_family(settings_mono_font_family(self.settings));
        }

        self.setting_row(label_key, "", value_el.max_w_full().into_any_element(), cx)
    }

    fn help_action_row(
        &self,
        label_key: &str,
        hint_key: &str,
        button_label: String,
        icon: &'static str,
        request: HelpRequest,
        cx: &App,
    ) -> AnyElement {
        self.setting_row(
            label_key,
            hint_key,
            self.help_outline_button(button_label, icon, request, cx),
            cx,
        )
    }

    fn help_outline_button(
        &self,
        label: String,
        icon: &'static str,
        request: HelpRequest,
        cx: &App,
    ) -> AnyElement {
        self.help_outline_button_with_disabled(label, icon, false, request, cx)
    }

    fn help_primary_button(
        &self,
        label: String,
        icon: &'static str,
        request: HelpRequest,
        _: &App,
    ) -> AnyElement {
        let action = self.action(request);
        toolbar_button(
            self.tokens,
            label,
            Some(render_icon(icon, 14.0, rgb(self.tokens.ui.accent_text))),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                icon_position: ToolbarButtonIconPosition::Leading,
                ..ToolbarButtonOptions::default()
            },
        )
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            action(event, window, cx);
            cx.stop_propagation();
        })
        .into_any_element()
    }

    fn help_outline_button_with_disabled(
        &self,
        label: String,
        icon: &'static str,
        disabled: bool,
        request: HelpRequest,
        _: &App,
    ) -> AnyElement {
        let action = self.action(request);
        toolbar_button(
            self.tokens,
            label,
            Some(render_icon(icon, 14.0, rgb(self.tokens.ui.text))),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                icon_position: ToolbarButtonIconPosition::Leading,
                ..ToolbarButtonOptions::default()
            },
        )
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if !disabled {
                action(event, window, cx);
            }
            cx.stop_propagation();
        })
        .into_any_element()
    }

    fn help_pill_badge(&self, label: String, color: u32) -> AnyElement {
        div()
            .rounded_full()
            .border_1()
            .border_color(rgb(self.tokens.ui.border))
            .bg(rgb(self.tokens.ui.bg_elevated))
            .px(px(12.0))
            .py(px(4.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(color))
            .child(label)
            .into_any_element()
    }

    fn help_resource_link(
        &self,
        label_key: &str,
        url: &'static str,
        icon: &'static str,
        _: &App,
    ) -> AnyElement {
        div()
            .rounded(px(self.tokens.radii.md))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .cursor_pointer()
            .hover(|row| row.bg(rgb(self.tokens.ui.bg_hover)))
            .on_mouse_down(MouseButton::Left, self.action(HelpRequest::Url(url)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(render_icon(icon, 18.0, rgb(self.tokens.ui.text_muted)))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t(label_key)),
                    ),
            )
            .child(render_icon(
                "lucide/external-link.svg",
                14.0,
                rgb(self.tokens.ui.text_muted),
            ))
            .into_any_element()
    }
}

/// Inserts zero-width break points after URL delimiters so long unbroken URLs
/// wrap inside narrow error callouts and toasts without altering clipboard copies.
pub(crate) fn wrappable_url_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        out.push(ch);
        if matches!(ch, '/' | '?' | '&') {
            out.push('\u{200B}');
        }
    }
    out
}
