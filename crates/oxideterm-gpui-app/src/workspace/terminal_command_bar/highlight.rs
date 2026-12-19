// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::workspace::root::init::{terminal_highlight_rules, terminal_preference_overrides};
use gpui::Div;
use oxideterm_settings_model::TerminalSettingsPage;

// Hallmark · pre-emit critique: P4 H5 E4 S5 R5 V4
const TERMINAL_OPTIONS_POPOVER_WIDTH: f32 = 284.0;
const TERMINAL_HIGHLIGHT_POPOVER_WIDTH: f32 = 340.0;
const TERMINAL_HIGHLIGHT_POPOVER_BOTTOM: f32 = 44.0;
const TERMINAL_HIGHLIGHT_CHOICES_MAX_HEIGHT: f32 = 180.0;
const TERMINAL_HIGHLIGHT_SECTIONS_MAX_HEIGHT: f32 = 400.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::workspace) enum TerminalOptionsPopoverPage {
    #[default]
    Closed,
    Main,
    Highlight,
}

#[derive(Clone, Copy)]
enum TerminalHighlightSection {
    Semantic,
    Rules,
    CommandContext,
    Selection,
}

impl WorkspaceApp {
    pub(super) fn active_terminal_highlight_override(&self, cx: &App) -> bool {
        self.active_pane(cx).is_some_and(|pane| {
            let pane = pane.read(cx);
            pane.session_highlight_rule_set_id().is_some()
                || pane.session_semantic_coloring_overridden()
                || pane
                    .preference_overrides_snapshot()
                    .highlight_rule_set_id
                    .is_some()
        })
    }

    fn active_terminal_saved_profile_id(&self, cx: &App) -> Option<String> {
        let session_id = self.active_terminal_session_id(cx)?;
        if let Some(profile_id) = self.telnet_terminal_profile_ids.get(&session_id) {
            return Some(profile_id.clone());
        }
        let node_id = self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session_id)?;
        self.ssh_nodes.get(&node_id)?.saved_connection_id.clone()
    }

    fn apply_active_saved_highlight_preferences(
        &mut self,
        saved_profile_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_terminal_session_id(cx) else {
            return;
        };
        if self
            .telnet_terminal_profile_ids
            .get(&session_id)
            .is_some_and(|profile_id| profile_id == saved_profile_id)
        {
            let Some(terminal_options) = self
                .connection_store
                .telnet_profiles()
                .iter()
                .find(|profile| profile.id == saved_profile_id)
                .map(|profile| profile.terminal.clone())
            else {
                return;
            };
            let preference_overrides = terminal_preference_overrides(
                terminal_options,
                &self.settings_store.settings().terminal,
            );
            let Some(pane_id) = self.active_pane_id(cx) else {
                return;
            };
            let Some(pane) = self.active_pane(cx) else {
                return;
            };
            let application_preferences = self.terminal_preferences_for_pane(pane_id, cx);
            pane.update(cx, |pane, cx| {
                pane.set_preference_overrides(preference_overrides, application_preferences, cx);
            });
            return;
        }

        self.apply_saved_connection_terminal_preferences(saved_profile_id, cx);
    }

    fn active_highlight_source_label(&self, cx: &App) -> String {
        let Some(pane) = self.active_pane(cx) else {
            return self
                .i18n
                .t("terminal.highlight_override.source_global_base");
        };
        let pane = pane.read(cx);
        if let Some(id) = pane.session_highlight_rule_set_id() {
            let name = self.highlight_rule_set_name(id);
            return self
                .i18n
                .t("terminal.highlight_override.source_session")
                .replace("{{name}}", &name);
        }
        if let Some(id) = pane
            .preference_overrides_snapshot()
            .highlight_rule_set_id
            .as_deref()
        {
            let name = self.highlight_rule_set_name(id);
            return self
                .i18n
                .t("terminal.highlight_override.source_connection")
                .replace("{{name}}", &name);
        }
        let name = self
            .settings_store
            .settings()
            .terminal
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            });
        self.i18n
            .t("terminal.highlight_override.source_global")
            .replace("{{name}}", &name)
    }

    fn highlight_rule_set_name(&self, id: &str) -> String {
        if id == GLOBAL_HIGHLIGHT_RULE_SET_ID {
            return self
                .settings_store
                .settings()
                .terminal
                .default_highlight_rule_set_name()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    self.i18n
                        .t("settings_view.terminal.highlight_rules.rule_set_global_base")
                });
        }
        self.settings_store
            .settings()
            .terminal
            .highlight_rule_set(id)
            .map(|rule_set| rule_set.name.clone())
            .unwrap_or_else(|| id.to_string())
    }

    fn active_highlight_rule_summary(&self, cx: &App) -> String {
        let Some(pane) = self.active_pane(cx) else {
            return self
                .i18n
                .t("settings_view.terminal.highlight_rules.rule_set_global_base");
        };
        let pane = pane.read(cx);
        if let Some(id) = pane.session_highlight_rule_set_id() {
            return self.highlight_rule_set_name(id);
        }
        if let Some(id) = pane
            .preference_overrides_snapshot()
            .highlight_rule_set_id
            .as_deref()
        {
            return self.highlight_rule_set_name(id);
        }
        self.settings_store
            .settings()
            .terminal
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            })
    }

    pub(super) fn is_terminal_options_popover_open(&self) -> bool {
        self.terminal_options_popover != TerminalOptionsPopoverPage::Closed
    }

    pub(super) fn toggle_terminal_options_popover(&mut self, cx: &mut Context<Self>) {
        if self.is_terminal_options_popover_open() {
            self.terminal_options_popover = TerminalOptionsPopoverPage::Closed;
        } else {
            self.terminal_options_popover = TerminalOptionsPopoverPage::Main;
            self.blur_terminal_quick_commands_input(cx);
            self.dismiss_terminal_recording_menu();
            self.dismiss_terminal_broadcast_menu(cx);
            self.close_terminal_cwd_picker(cx);
            self.close_terminal_git_branch_picker(cx);
            self.close_terminal_project_panel(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn dismiss_terminal_highlight_popover(&mut self) -> bool {
        let was_open = self.is_terminal_options_popover_open();
        self.terminal_options_popover = TerminalOptionsPopoverPage::Closed;
        was_open
    }

    fn toggle_terminal_highlight_section(
        &mut self,
        section: TerminalHighlightSection,
        cx: &mut Context<Self>,
    ) {
        let expanded = match section {
            TerminalHighlightSection::Semantic => {
                &mut self.terminal_semantic_highlight_section_expanded
            }
            TerminalHighlightSection::Rules => &mut self.terminal_rule_highlight_section_expanded,
            TerminalHighlightSection::CommandContext => {
                &mut self.terminal_command_context_highlight_section_expanded
            }
            TerminalHighlightSection::Selection => {
                &mut self.terminal_selection_highlight_section_expanded
            }
        };
        *expanded = !*expanded;
        cx.notify();
    }

    fn apply_active_session_highlight_rule_set(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let settings = self.settings_store.settings();
        let rules = if id == GLOBAL_HIGHLIGHT_RULE_SET_ID {
            settings.terminal.effective_highlight_rules()
        } else {
            let Some(rule_set) = settings.terminal.highlight_rule_set(&id) else {
                return;
            };
            &rule_set.rules
        };
        let highlight_override = TerminalHighlightRuleSetOverride {
            id,
            rules: terminal_highlight_rules(rules),
        };
        let preferences = self.terminal_preferences_for_pane(pane_id, cx);
        pane.update(cx, |pane, cx| {
            pane.set_session_highlight_override(Some(highlight_override), preferences, cx);
        });
        cx.notify();
    }

    fn clear_active_session_highlight_override(&mut self, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let preferences = self.terminal_preferences_for_pane(pane_id, cx);
        pane.update(cx, |pane, cx| {
            pane.set_session_highlight_override(None, preferences, cx);
        });
        cx.notify();
    }

    fn toggle_active_selection_highlighting(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let enabled = pane.read(cx).selection_highlighting_enabled();
        pane.update(cx, |pane, cx| {
            pane.set_selection_highlighting_override(Some(!enabled), cx)
        });
        cx.notify();
    }

    fn toggle_active_command_context_highlighting(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let enabled = pane.read(cx).command_context_highlighting_enabled();
        pane.update(cx, |pane, cx| {
            pane.set_command_context_highlighting_enabled(!enabled, cx);
        });
    }

    fn toggle_active_semantic_coloring(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let enabled = pane.read(cx).semantic_coloring_enabled();
        pane.update(cx, |pane, cx| {
            pane.set_session_semantic_coloring_enabled(!enabled, cx);
        });
    }

    fn save_active_highlight_override_to_connection(&mut self, cx: &mut Context<Self>) {
        let Some(saved_profile_id) = self.active_terminal_saved_profile_id(cx) else {
            return;
        };
        let Some(rule_set_id) = self.active_pane(cx).and_then(|pane| {
            pane.read(cx)
                .session_highlight_rule_set_id()
                .map(str::to_string)
        }) else {
            return;
        };
        let saved_rule_set_id =
            (rule_set_id != GLOBAL_HIGHLIGHT_RULE_SET_ID).then_some(rule_set_id);
        match self
            .connection_store
            .set_terminal_highlight_rule_set(&saved_profile_id, saved_rule_set_id)
        {
            Ok(true) => {
                self.queue_cloud_sync_dirty_refresh(cx);
                self.clear_active_session_highlight_override(cx);
                self.apply_active_saved_highlight_preferences(&saved_profile_id, cx);
                self.send_settings_notice(
                    self.i18n
                        .t("terminal.highlight_override.saved_to_connection"),
                    TerminalNoticeVariant::Success,
                    cx,
                );
            }
            Ok(false) => {}
            Err(error) => {
                self.send_settings_notice(error.to_string(), TerminalNoticeVariant::Error, cx)
            }
        }
    }

    fn reset_active_connection_highlight_override(&mut self, cx: &mut Context<Self>) {
        let Some(saved_profile_id) = self.active_terminal_saved_profile_id(cx) else {
            return;
        };
        match self
            .connection_store
            .set_terminal_highlight_rule_set(&saved_profile_id, None)
        {
            Ok(true) => {
                self.queue_cloud_sync_dirty_refresh(cx);
                self.clear_active_session_highlight_override(cx);
                self.apply_active_saved_highlight_preferences(&saved_profile_id, cx);
            }
            Ok(false) => {}
            Err(error) => {
                self.send_settings_notice(error.to_string(), TerminalNoticeVariant::Error, cx)
            }
        }
    }

    fn open_highlight_rule_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_options_popover = TerminalOptionsPopoverPage::Closed;
        self.settings_workspace.update(cx, |settings, cx| {
            settings.set_active_tab(SettingsTab::Terminal, cx);
            settings.set_terminal_page(TerminalSettingsPage::Highlight, cx);
        });
        self.open_settings(window, cx);
    }

    pub(super) fn render_terminal_options_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.terminal_options_popover {
            TerminalOptionsPopoverPage::Closed => div().into_any_element(),
            TerminalOptionsPopoverPage::Highlight => self.render_terminal_highlight_popover(cx),
            TerminalOptionsPopoverPage::Main => self.render_terminal_view_menu_popover(cx),
        }
    }

    fn render_terminal_view_menu_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let timestamps_active = self.active_terminal_timestamps_enabled(cx);
        let long_line_view_active = self.active_terminal_long_line_view_enabled(cx);
        let highlight_summary = self.active_highlight_rule_summary(cx);
        let active_pane_id = self.active_pane_id(cx);
        let can_configure_remote_integration = self.active_ssh_terminal_node_id(cx).is_some();
        let remote_integration_pending = self.remote_shell_integration_pending(cx);
        let anchor_left = self
            .select_anchors
            .get(&SelectAnchorId::TerminalHighlightRuleSet)
            .map(|anchor| {
                (f32::from(anchor.bounds.right()) - TERMINAL_OPTIONS_POPOVER_WIDTH).max(12.0)
            });

        let section_label = |title: String| {
            div()
                .px(px(8.0))
                .pt(px(5.0))
                .pb(px(3.0))
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_muted))
                .child(title)
        };

        let mut popover = context_menu_event_boundary({
            let panel = div()
                .absolute()
                .bottom(px(TERMINAL_HIGHLIGHT_POPOVER_BOTTOM))
                .w(px(TERMINAL_OPTIONS_POPOVER_WIDTH))
                .rounded(px(self.tokens.radii.lg))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgba((theme.bg_elevated << 8) | 0xf7))
                .shadow_lg()
                .p(px(6.0))
                .text_size(px(12.0))
                .flex()
                .flex_col();
            if let Some(left) = anchor_left {
                panel.left(px(left))
            } else {
                panel.right(px(12.0))
            }
        })
        .child(section_label(
            self.i18n.t("terminal.view_menu.section_view"),
        ))
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Clock,
                            13.0,
                            rgb(if timestamps_active {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.view_menu.timestamps")),
                        ),
                )
                .child(oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "terminal-view-menu-timestamps-switch",
                    "",
                    timestamps_active,
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.toggle_active_terminal_timestamps(cx);
                        cx.stop_propagation();
                    }),
                ),
        )
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::ArrowLeftRight,
                            13.0,
                            rgb(if long_line_view_active {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.view_menu.long_line")),
                        ),
                )
                .child(oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "terminal-view-menu-long-line-switch",
                    "",
                    long_line_view_active,
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.toggle_active_terminal_long_line_view(cx);
                        cx.stop_propagation();
                    }),
                ),
        )
        .child(self.card_separator())
        .child(section_label(
            self.i18n.t("terminal.view_menu.section_rules"),
        ))
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Hash,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.highlight_override.title")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .flex_none()
                        .child(
                            div()
                                .max_w(px(110.0))
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(rgb(theme.text_muted))
                                .child(highlight_summary),
                        )
                        .child(Self::render_lucide_icon(
                            LucideIcon::ChevronRight,
                            13.0,
                            rgb(theme.text_muted),
                        )),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        // Switch pages inside the same anchored popover instead of nesting
                        // a second overlay over this menu.
                        this.terminal_options_popover = TerminalOptionsPopoverPage::Highlight;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
        );

        if let Some(pane_id) = active_pane_id {
            popover =
                popover.child(
                    div()
                        .h(px(32.0))
                        .w_full()
                        .px(px(8.0))
                        .rounded(px(self.tokens.radii.md))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w(px(0.0))
                                .text_color(rgb(theme.text))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::Activity,
                                    13.0,
                                    rgb(theme.text_muted),
                                ))
                                .child(div().truncate().child(
                                    self.i18n.t("terminal.command_selection.manage_triggers"),
                                )),
                        )
                        .child(Self::render_lucide_icon(
                            LucideIcon::ExternalLink,
                            12.0,
                            rgb(theme.text_muted),
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, window, cx| {
                                // Capture the source pane so tab switches cannot retarget settings.
                                this.terminal_options_popover = TerminalOptionsPopoverPage::Closed;
                                this.open_terminal_trigger_settings_for_pane(pane_id, window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                );
        }

        if can_configure_remote_integration {
            popover =
                popover.child(self.card_separator()).child(
                    div()
                        .h(px(32.0))
                        .w_full()
                        .px(px(8.0))
                        .rounded(px(self.tokens.radii.md))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(!remote_integration_pending, |row| {
                            row.cursor_pointer()
                                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.terminal_options_popover =
                                            TerminalOptionsPopoverPage::Closed;
                                        this.open_remote_shell_integration_confirm(cx);
                                        cx.stop_propagation();
                                    }),
                                )
                        })
                        .when(remote_integration_pending, |row| row.opacity(0.55))
                        .child(Self::render_lucide_icon(
                            LucideIcon::FolderSync,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_color(rgb(theme.text))
                                .child(self.i18n.t(
                                    "settings_view.connections.shell_integration.toolbar_action",
                                )),
                        ),
                );
        }

        popover.into_any_element()
    }

    fn render_terminal_highlight_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let active_pane = self.active_pane(cx);
        let session_rule_set_id = active_pane.as_ref().and_then(|pane| {
            pane.read(cx)
                .session_highlight_rule_set_id()
                .map(str::to_string)
        });
        let command_context_highlighting_enabled = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).command_context_highlighting_enabled());
        let selection_highlighting_enabled = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).selection_highlighting_enabled());
        let selection_highlighting_overridden = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).selection_highlighting_overridden());
        let semantic_coloring_enabled = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).semantic_coloring_enabled());
        let connection_rule_set_id = active_pane.as_ref().and_then(|pane| {
            pane.read(cx)
                .preference_overrides_snapshot()
                .highlight_rule_set_id
        });
        let saved_profile_id = self.active_terminal_saved_profile_id(cx);
        let settings = self.settings_store.settings();
        let anchor_left = self
            .select_anchors
            .get(&SelectAnchorId::TerminalHighlightRuleSet)
            .map(|anchor| {
                (f32::from(anchor.bounds.right()) - TERMINAL_HIGHLIGHT_POPOVER_WIDTH).max(12.0)
            });
        let mut choices = div().w_full().flex().flex_col();
        let inherited_selected = session_rule_set_id.is_none();
        choices = choices.child(self.terminal_highlight_choice_row(
            self.i18n.t("terminal.highlight_override.use_inherited"),
            inherited_selected,
            cx.listener(|this, _event, _window, cx| {
                this.clear_active_session_highlight_override(cx);
                cx.stop_propagation();
            }),
        ));

        let global_name = settings
            .terminal
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            });
        choices = choices.child(
            self.terminal_highlight_choice_row(
                self.i18n
                    .t("terminal.highlight_override.use_global_for_session")
                    .replace("{{name}}", &global_name),
                session_rule_set_id.as_deref() == Some(GLOBAL_HIGHLIGHT_RULE_SET_ID),
                cx.listener(|this, _event, _window, cx| {
                    this.apply_active_session_highlight_rule_set(
                        GLOBAL_HIGHLIGHT_RULE_SET_ID.to_string(),
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ),
        );

        for rule_set in &settings.terminal.highlight_rule_sets {
            let id = rule_set.id.clone();
            choices = choices.child(self.terminal_highlight_choice_row(
                rule_set.name.clone(),
                session_rule_set_id.as_deref() == Some(id.as_str()),
                cx.listener(move |this, _event, _window, cx| {
                    this.apply_active_session_highlight_rule_set(id.clone(), cx);
                    cx.stop_propagation();
                }),
            ));
        }

        let mut rule_section_body = div()
            .ml(px(20.0))
            .pl(px(4.0))
            .border_l_1()
            .border_color(rgb(theme.border))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(8.0))
                    .pb(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .text_size(px(11.0))
                    .text_color(rgb(theme.text_muted))
                    .child(self.active_highlight_source_label(cx))
                    .child(self.i18n.t("terminal.highlight_override.override_hint")),
            )
            .child(
                choices
                    .max_h(px(TERMINAL_HIGHLIGHT_CHOICES_MAX_HEIGHT))
                    .overflow_y_scrollbar(),
            )
            .child(self.card_separator());
        if saved_profile_id.is_some() && session_rule_set_id.is_some() {
            rule_section_body = rule_section_body.child(
                self.terminal_highlight_action_row(
                    LucideIcon::Save,
                    self.i18n
                        .t("terminal.highlight_override.save_to_connection"),
                    cx.listener(|this, _event, _window, cx| {
                        this.save_active_highlight_override_to_connection(cx);
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        if saved_profile_id.is_some() && connection_rule_set_id.is_some() {
            rule_section_body = rule_section_body.child(self.terminal_highlight_action_row(
                LucideIcon::RotateCcw,
                self.i18n.t("terminal.highlight_override.reset_connection"),
                cx.listener(|this, _event, _window, cx| {
                    this.reset_active_connection_highlight_override(cx);
                    cx.stop_propagation();
                }),
            ));
        }
        rule_section_body = rule_section_body.child(self.terminal_highlight_action_row(
            LucideIcon::Settings,
            self.i18n.t("terminal.highlight_override.manage_rule_sets"),
            cx.listener(|this, _event, window, cx| {
                this.open_highlight_rule_settings(window, cx);
                cx.stop_propagation();
            }),
        ));

        let enabled_label = self.i18n.t("common.enabled");
        let semantic_summary = self.i18n.t(if semantic_coloring_enabled {
            "common.enabled"
        } else {
            "common.disabled"
        });
        let command_context_summary = self.i18n.t(if command_context_highlighting_enabled {
            "common.enabled"
        } else {
            "common.disabled"
        });
        let semantic_section_body = div()
            .ml(px(20.0))
            .pl(px(4.0))
            .border_l_1()
            .border_color(rgb(theme.border))
            .child(self.terminal_highlight_choice_row(
                enabled_label.clone(),
                semantic_coloring_enabled,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_active_semantic_coloring(cx);
                    cx.stop_propagation();
                }),
            ))
            .child(
                div()
                    .px(px(8.0))
                    .pb(px(6.0))
                    .text_size(px(11.0))
                    .text_color(rgb(theme.text_muted))
                    .child(
                        self.i18n
                            .t("settings_view.terminal.highlight_rules.semantic_coloring_hint"),
                    ),
            );

        let semantic_section = div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                self.terminal_highlight_section_header(
                    self.i18n
                        .t("settings_view.terminal.highlight_rules.semantic_coloring"),
                    semantic_summary,
                    self.terminal_semantic_highlight_section_expanded,
                    cx.listener(|this, _event, _window, cx| {
                        this.toggle_terminal_highlight_section(
                            TerminalHighlightSection::Semantic,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ),
            )
            .when(
                self.terminal_semantic_highlight_section_expanded,
                |section| section.child(semantic_section_body),
            );

        let rules_section = div()
            .w_full()
            .flex()
            .flex_col()
            .child(self.terminal_highlight_section_header(
                self.i18n.t("settings_view.terminal.highlight_rules.title"),
                self.active_highlight_source_label(cx),
                self.terminal_rule_highlight_section_expanded,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_terminal_highlight_section(TerminalHighlightSection::Rules, cx);
                    cx.stop_propagation();
                }),
            ))
            .when(self.terminal_rule_highlight_section_expanded, |section| {
                section.child(rule_section_body)
            });

        let command_context_section_body = div()
            .ml(px(20.0))
            .pl(px(4.0))
            .border_l_1()
            .border_color(rgb(theme.border))
            .child(self.terminal_highlight_choice_row(
                enabled_label.clone(),
                command_context_highlighting_enabled,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_active_command_context_highlighting(cx);
                    cx.stop_propagation();
                }),
            ));

        let command_context_section = div()
            .w_full()
            .flex()
            .flex_col()
            .child(self.terminal_highlight_section_header(
                self.i18n.t("terminal.highlight_override.command_context"),
                command_context_summary,
                self.terminal_command_context_highlight_section_expanded,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_terminal_highlight_section(
                        TerminalHighlightSection::CommandContext,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ))
            .when(
                self.terminal_command_context_highlight_section_expanded,
                |section| section.child(command_context_section_body),
            );

        let selection_section = div()
            .w_full()
            .flex()
            .flex_col()
            .child(self.terminal_highlight_section_header(
                self.i18n.t("terminal.highlight_override.selection_matches"),
                self.i18n.t(if selection_highlighting_enabled {
                    "common.enabled"
                } else {
                    "common.disabled"
                }),
                self.terminal_selection_highlight_section_expanded,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_terminal_highlight_section(TerminalHighlightSection::Selection, cx);
                    cx.stop_propagation();
                }),
            ))
            .when(
                self.terminal_selection_highlight_section_expanded,
                |section| {
                    section.child(
                        div()
                            .ml(px(20.0))
                            .pl(px(4.0))
                            .border_l_1()
                            .border_color(rgb(theme.border))
                            .child(self.terminal_highlight_choice_row(
                                enabled_label,
                                selection_highlighting_enabled,
                                cx.listener(|this, _event, _window, cx| {
                                    this.toggle_active_selection_highlighting(cx);
                                    cx.stop_propagation();
                                }),
                            ))
                            .when(selection_highlighting_overridden, |body| {
                                body.child(self.terminal_highlight_action_row(
                                    LucideIcon::RotateCcw,
                                    self.i18n.t("terminal.highlight_override.use_inherited"),
                                    cx.listener(|this, _event, _window, cx| {
                                        if let Some(pane) = this.active_pane(cx) {
                                            pane.update(cx, |pane, cx| {
                                                pane.set_selection_highlighting_override(None, cx)
                                            });
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(
                                div()
                                    .px(px(8.0))
                                    .pb(px(6.0))
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme.text_muted))
                                    .child(
                                        self.i18n.t(
                                            "terminal.highlight_override.selection_matches_hint",
                                        ),
                                    ),
                            ),
                    )
                },
            );

        let sections = div()
            .w_full()
            .max_h(px(TERMINAL_HIGHLIGHT_SECTIONS_MAX_HEIGHT))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .child(semantic_section)
            .child(self.card_separator())
            .child(rules_section)
            .child(self.card_separator())
            .child(command_context_section)
            .child(self.card_separator())
            .child(selection_section);

        context_menu_event_boundary({
            let popover = div()
                .absolute()
                .bottom(px(TERMINAL_HIGHLIGHT_POPOVER_BOTTOM))
                .w(px(TERMINAL_HIGHLIGHT_POPOVER_WIDTH))
                .max_h(px(460.0))
                .overflow_hidden()
                .rounded(px(self.tokens.radii.lg))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgba((theme.bg_elevated << 8) | 0xf7))
                .shadow_lg()
                .p(px(8.0))
                .text_size(px(12.0));
            if let Some(left) = anchor_left {
                popover.left(px(left))
            } else {
                popover.right(px(12.0))
            }
        })
        .child(
            div()
                .px(px(4.0))
                .py(px(4.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .h(px(24.0))
                        .px(px(6.0))
                        .rounded(px(self.tokens.radii.sm))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .text_size(px(12.0))
                        .text_color(rgb(theme.text_muted))
                        .hover(|btn| {
                            btn.bg(rgba((theme.bg_hover << 8) | 0xb3))
                                .text_color(rgb(theme.text))
                        })
                        .child(Self::render_lucide_icon(
                            LucideIcon::ChevronLeft,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(self.i18n.t("terminal.view_menu.back"))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.terminal_options_popover = TerminalOptionsPopoverPage::Main;
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .px(px(4.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(self.i18n.t("terminal.highlight_override.title")),
                ),
        )
        .child(self.card_separator())
        .child(sections)
        .into_any_element()
    }

    fn terminal_highlight_section_header(
        &self,
        title: String,
        summary: String,
        expanded: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .h(px(36.0))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .cursor_pointer()
            .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .child(Self::render_lucide_icon(
                if expanded {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                },
                13.0,
                rgb(theme.text_muted),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(120.0))
                    .truncate()
                    .text_size(px(10.0))
                    .text_color(rgb(theme.text_muted))
                    .child(summary),
            )
            .on_mouse_down(MouseButton::Left, listener)
    }

    fn terminal_highlight_choice_row(
        &self,
        label: String,
        selected: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .h(px(32.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .cursor_pointer()
            .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .child(if selected {
                Self::render_lucide_icon(LucideIcon::Check, 13.0, rgb(theme.accent))
            } else {
                div().size(px(13.0)).into_any_element()
            })
            .child(div().flex_1().truncate().child(label))
            .on_mouse_down(MouseButton::Left, listener)
    }

    fn terminal_highlight_action_row(
        &self,
        icon: LucideIcon,
        label: String,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .h(px(32.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .cursor_pointer()
            .text_color(rgb(theme.text))
            .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .child(Self::render_lucide_icon(icon, 13.0, rgb(theme.text_muted)))
            .child(label)
            .on_mouse_down(MouseButton::Left, listener)
    }
}
