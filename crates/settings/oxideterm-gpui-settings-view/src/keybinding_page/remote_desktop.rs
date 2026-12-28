// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_settings::{
    RemoteDesktopKeyMappingRule, RemoteDesktopModifierPreset, remote_desktop_code_keycap,
};

const QUICK_REMOTE_PRESETS: &[(&str, &[&str])] = &[
    ("Ctrl+Alt+Del", &["ControlLeft", "AltLeft", "Delete"]),
    ("Ctrl+Shift+Esc", &["ControlLeft", "ShiftLeft", "Escape"]),
    ("Alt+Tab", &["AltLeft", "Tab"]),
    ("Alt+F4", &["AltLeft", "F4"]),
    ("Win+L", &["MetaLeft", "KeyL"]),
    ("PrtSc", &["PrintScreen"]),
];

const REMOTE_KEY_GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "remote_desktop.keys_group_system",
        &[
            ("Delete", "Delete"),
            ("Escape", "Escape"),
            ("Tab", "Tab"),
            ("Backspace", "Backspace"),
            ("Enter", "Enter"),
            ("Space", "Space"),
            ("Insert", "Insert"),
            ("Home", "Home"),
            ("End", "End"),
            ("PageUp", "Page Up"),
            ("PageDown", "Page Down"),
            ("PrintScreen", "Print Screen"),
            ("ScrollLock", "Scroll Lock"),
            ("ContextMenu", "Context Menu"),
            ("Pause", "Pause"),
        ],
    ),
    (
        "remote_desktop.keys_group_function",
        &[
            ("F1", "F1"),
            ("F2", "F2"),
            ("F3", "F3"),
            ("F4", "F4"),
            ("F5", "F5"),
            ("F6", "F6"),
            ("F7", "F7"),
            ("F8", "F8"),
            ("F9", "F9"),
            ("F10", "F10"),
            ("F11", "F11"),
            ("F12", "F12"),
        ],
    ),
    (
        "remote_desktop.keys_group_letters",
        &[
            ("KeyA", "A"),
            ("KeyB", "B"),
            ("KeyC", "C"),
            ("KeyD", "D"),
            ("KeyE", "E"),
            ("KeyF", "F"),
            ("KeyG", "G"),
            ("KeyH", "H"),
            ("KeyI", "I"),
            ("KeyJ", "J"),
            ("KeyK", "K"),
            ("KeyL", "L"),
            ("KeyM", "M"),
            ("KeyN", "N"),
            ("KeyO", "O"),
            ("KeyP", "P"),
            ("KeyQ", "Q"),
            ("KeyR", "R"),
            ("KeyS", "S"),
            ("KeyT", "T"),
            ("KeyU", "U"),
            ("KeyV", "V"),
            ("KeyW", "W"),
            ("KeyX", "X"),
            ("KeyY", "Y"),
            ("KeyZ", "Z"),
        ],
    ),
    (
        "remote_desktop.keys_group_digits",
        &[
            ("Digit0", "0"),
            ("Digit1", "1"),
            ("Digit2", "2"),
            ("Digit3", "3"),
            ("Digit4", "4"),
            ("Digit5", "5"),
            ("Digit6", "6"),
            ("Digit7", "7"),
            ("Digit8", "8"),
            ("Digit9", "9"),
        ],
    ),
];

impl<S: KeybindingOwner> KeybindingPageView<'_, S> {
    pub(super) fn remote_desktop_mapping_card(&self, cx: &App) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let rd = &self.settings.keybindings.remote_desktop;
        let selected_preset = rd.modifier_preset;
        let draft = self.state.read(cx).shortcuts().rd_mapping.clone();

        let preset_specs = [
            (
                RemoteDesktopModifierPreset::Passthrough,
                self.i18n.t("remote_desktop.keys_mapping_passthrough"),
            ),
            (
                RemoteDesktopModifierPreset::MacCommandToControl,
                self.i18n.t("remote_desktop.keys_mapping_cmd_to_ctrl"),
            ),
            (
                RemoteDesktopModifierPreset::SwapCommandControl,
                self.i18n.t("remote_desktop.keys_mapping_swap_cmd_ctrl"),
            ),
            (
                RemoteDesktopModifierPreset::SwapAltMeta,
                self.i18n.t("remote_desktop.keys_mapping_swap_alt_meta"),
            ),
        ];
        let active_preset_index = preset_specs
            .iter()
            .position(|(preset, _)| *preset == selected_preset);
        let preset_control = oxideterm_gpui_ui::tabs::spring_tabs_list_fill(
            self.tokens,
            "remote-desktop-modifier-preset",
            active_preset_index,
            preset_specs
                .into_iter()
                .map(|(preset, label)| {
                    let edit = self.edit.clone();
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                        self.tokens,
                        label,
                        preset == selected_preset,
                    )
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        if selected_preset != preset {
                            edit(
                                SettingsWindowRequest::Edit(Box::new(move |settings| {
                                    settings.keybindings.remote_desktop.modifier_preset = preset;
                                })),
                                window,
                                cx,
                            );
                        }
                        cx.stop_propagation();
                    })
                    .into_any_element()
                })
                .collect(),
        );

        let preset_section = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(self.i18n.t("remote_desktop.keys_mapping_title")),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px((self.tokens.metrics.ui_text_xs + 4.0).max(16.0)))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("remote_desktop.keys_mapping_hint")),
                    ),
            )
            .child(preset_control)
            .into_any_element();

        let mut custom_list = div().w_full().flex().flex_col().gap(px(6.0));
        if rd.custom_mappings.is_empty() && !draft.open {
            let empty_radius = if modern {
                self.tokens.radii.modern_row()
            } else {
                self.tokens.radii.md
            };
            custom_list = custom_list.child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(16.0))
                    .rounded(px(empty_radius))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(self.tokens, self.has_background)
                    } else {
                        self.keybinding_row_divider()
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_field_fill_color(self.tokens)
                    } else {
                        rgb(theme.bg_sunken)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_center()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("remote_desktop.keys_mapping_empty")),
            );
        } else {
            for rule in &rd.custom_mappings {
                custom_list = custom_list.child(self.remote_desktop_mapping_rule_row(rule, cx));
            }
        }

        let add_button = self.toolbar_action_button(
            self.i18n.t("remote_desktop.keys_mapping_add"),
            Some(render_icon(
                "lucide/plus.svg",
                13.0,
                rgb(if draft.open {
                    theme.text_muted
                } else if modern {
                    theme.text_heading
                } else {
                    theme.text
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: draft.open,
                },
                icon_position: ToolbarButtonIconPosition::Leading,
                ..ToolbarButtonOptions::default()
            },
            {
                let state = self.state.downgrade();
                move |_, _, cx| {
                    let _ = state.update(cx, |s, cx| s.shortcuts_mut().open_rd_mapping_draft(cx));
                    cx.stop_propagation();
                }
            },
        );

        let mut custom_section = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_heading))
                            .child(self.i18n.t("remote_desktop.keys_mapping_custom_section")),
                    )
                    .child(add_button),
            )
            .child(custom_list);

        if draft.open {
            custom_section = custom_section.child(self.remote_desktop_mapping_composer(&draft, cx));
        }

        self.plain_settings_card(
            self.separated_settings_rows(vec![preset_section, custom_section.into_any_element()]),
        )
    }

    fn remote_desktop_mapping_rule_row(
        &self,
        rule: &RemoteDesktopKeyMappingRule,
        cx: &App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let rule_id = rule.id.clone();
        let delete_id = rule.id.clone();
        let enabled = rule.enabled;
        let edit_toggle = self.edit.clone();
        let edit_delete = self.edit.clone();
        let local_caps = rule.local.keycaps(cfg!(target_os = "macos"));
        let remote_caps: Vec<String> = rule
            .remote_codes
            .iter()
            .map(|c| remote_desktop_code_keycap(c).to_string())
            .collect();

        div()
            .w_full()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(if modern {
                self.tokens.radii.modern_row()
            } else {
                self.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(self.tokens)
            } else {
                self.keybinding_row_divider()
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(self.tokens)
            } else {
                rgba(0x0000_0000)
            })
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        oxideterm_gpui_ui::switch::switch(
                            self.tokens,
                            format!("rd-map-enable-{}", rule.id),
                            "",
                            enabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            move |_, window, cx| {
                                let id = rule_id.clone();
                                edit_toggle(
                                    SettingsWindowRequest::Edit(Box::new(move |settings| {
                                        if let Some(target) = settings
                                            .keybindings
                                            .remote_desktop
                                            .custom_mappings
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            target.enabled = !enabled;
                                        }
                                    })),
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            },
                        ),
                    )
                    .child(self.rd_keycap_pills(&local_caps, !enabled))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child("→"),
                    )
                    .child(self.rd_keycap_pills(&remote_caps, !enabled)),
            )
            .child(self.icon_action_button(
                "lucide/trash-2.svg",
                14.0,
                rgb(theme.text_muted),
                IconButtonOptions {
                    hover_background: Some(if modern {
                        oxideterm_gpui_ui::control_soft_hover_color(self.tokens)
                    } else {
                        rgb(theme.bg_hover)
                    }),
                    ..IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Sm)
                },
                move |_, window, cx| {
                    let id = delete_id.clone();
                    edit_delete(
                        SettingsWindowRequest::Edit(Box::new(move |settings| {
                            settings
                                .keybindings
                                .remote_desktop
                                .custom_mappings
                                .retain(|r| r.id != id);
                        })),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                },
                cx,
            ))
            .into_any_element()
    }

    fn remote_desktop_mapping_composer(
        &self,
        draft: &RemoteDesktopMappingDraft,
        _cx: &App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let chip_radius = if modern {
            self.tokens.radii.modern_scaled(6.0, 10.0)
        } else {
            self.tokens.radii.sm
        };
        let chip_border = if modern {
            oxideterm_gpui_ui::control_border_color(self.tokens)
        } else {
            rgba((theme.border << 8) | 0x99)
        };
        let chip_fill = if modern {
            oxideterm_gpui_ui::control_soft_fill_color(self.tokens)
        } else {
            rgb(theme.bg_card)
        };
        let chip_hover = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(self.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let active_chip_border = if modern {
            rgba((theme.accent << 8) | 0x66)
        } else {
            rgba((theme.accent << 8) | 0xcc)
        };
        let active_chip_fill = rgba(
            (theme.accent << 8)
                | if modern && !theme.is_light() {
                    0x26
                } else {
                    0x1a
                },
        );
        let remote_codes = draft.remote_codes();
        let remote_caps: Vec<String> = remote_codes
            .iter()
            .map(|c| remote_desktop_code_keycap(c).to_string())
            .collect();
        let duplicate_local = draft.local.as_ref().is_some_and(|local| {
            self.settings
                .keybindings
                .remote_desktop
                .custom_mappings
                .iter()
                .any(|existing| {
                    existing.local.matches(
                        &local.key,
                        local.ctrl,
                        local.alt,
                        local.shift,
                        local.meta,
                    )
                })
        });
        let can_save =
            draft.local.as_ref().is_some_and(|local| local.is_valid()) && !remote_codes.is_empty();

        let record_label = if draft.recording_local {
            self.i18n.t("settings_view.keybindings.record_prompt")
        } else if let Some(local) = &draft.local {
            local.keycaps(cfg!(target_os = "macos")).join(" + ")
        } else {
            self.i18n.t("remote_desktop.keys_mapping_record_local")
        };

        let record_button = self.toolbar_action_button(
            record_label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: if draft.recording_local {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Secondary
                    },
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                ..ToolbarButtonOptions::default()
            },
            {
                let state = self.state.downgrade();
                move |_, _, cx| {
                    let _ = state.update(cx, |s, cx| {
                        s.shortcuts_mut().toggle_rd_local_recording(cx);
                    });
                    cx.stop_propagation();
                }
            },
        );

        let mut quick_presets = div().flex().flex_wrap().items_center().gap(px(5.0));
        for &(label, codes) in QUICK_REMOTE_PRESETS {
            let state = self.state.downgrade();
            quick_presets = quick_presets.child(
                div()
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(chip_radius))
                    .border_1()
                    .border_color(chip_border)
                    .bg(chip_fill)
                    .flex()
                    .items_center()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_secondary))
                    .cursor_pointer()
                    .hover(move |s| s.bg(chip_hover))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        let _ = state.update(cx, |s, cx| {
                            s.shortcuts_mut()
                                .update_rd_mapping_draft(|d| d.apply_remote_preset(codes), cx);
                        });
                        cx.stop_propagation();
                    })
                    .child(label),
            );
        }

        let mod_chip =
            |label: &'static str, active: bool, toggle: fn(&mut RemoteDesktopMappingDraft)| {
                let state = self.state.downgrade();
                div()
                    .h(px(24.0))
                    .px(px(9.0))
                    .rounded(px(chip_radius))
                    .border_1()
                    .border_color(if active {
                        active_chip_border
                    } else {
                        chip_border
                    })
                    .bg(if active { active_chip_fill } else { chip_fill })
                    .flex()
                    .items_center()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(if active {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text_secondary)
                    })
                    .cursor_pointer()
                    .when(!active, |chip| chip.hover(move |s| s.bg(chip_hover)))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        let _ = state.update(cx, |s, cx| {
                            s.shortcuts_mut().update_rd_mapping_draft(toggle, cx);
                        });
                        cx.stop_propagation();
                    })
                    .child(label)
            };

        let group_tabs = oxideterm_gpui_ui::tabs::spring_tabs_list_fill(
            self.tokens,
            "remote-desktop-key-groups",
            Some(usize::from(draft.remote_group).min(REMOTE_KEY_GROUPS.len() - 1)),
            REMOTE_KEY_GROUPS
                .iter()
                .enumerate()
                .map(|(idx, &(group_key, _))| {
                    let idx_u8 = idx as u8;
                    let selected = draft.remote_group == idx_u8;
                    let state = self.state.downgrade();
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                        self.tokens,
                        self.i18n.t(group_key),
                        selected,
                    )
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        let _ = state.update(cx, |s, cx| {
                            s.shortcuts_mut()
                                .update_rd_mapping_draft(|d| d.remote_group = idx_u8, cx);
                        });
                        cx.stop_propagation();
                    })
                    .into_any_element()
                })
                .collect(),
        );

        let active_group = REMOTE_KEY_GROUPS
            .get(usize::from(draft.remote_group))
            .unwrap_or(&REMOTE_KEY_GROUPS[0])
            .1;
        let mut key_chips = div().flex().flex_wrap().gap(px(4.0));
        for &(code, label) in active_group {
            let selected = draft.remote_key == Some(code);
            let state = self.state.downgrade();
            key_chips = key_chips.child(
                div()
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(chip_radius))
                    .border_1()
                    .border_color(if selected {
                        active_chip_border
                    } else {
                        chip_border
                    })
                    .bg(if selected {
                        active_chip_fill
                    } else {
                        chip_fill
                    })
                    .flex()
                    .items_center()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(if selected {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text_secondary)
                    })
                    .cursor_pointer()
                    .when(!selected, |chip| chip.hover(move |s| s.bg(chip_hover)))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        let _ = state.update(cx, |s, cx| {
                            s.shortcuts_mut().update_rd_mapping_draft(
                                |d| {
                                    d.remote_key = if d.remote_key == Some(code) {
                                        None
                                    } else {
                                        Some(code)
                                    };
                                },
                                cx,
                            );
                        });
                        cx.stop_propagation();
                    })
                    .child(label),
            );
        }

        let save_local = draft.local.clone();
        let save_codes = remote_codes;
        let save_edit = self.edit.clone();
        let save_state = self.state.downgrade();
        let cancel_state = self.state.downgrade();

        div()
            .w_full()
            .p(px(14.0))
            .rounded(px(if modern {
                self.tokens.radii.modern_row()
            } else {
                self.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(self.tokens)
            } else {
                self.keybinding_surface_border()
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(self.tokens)
            } else {
                self.keybinding_header_background()
            })
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("remote_desktop.keys_mapping_local_label")),
                    )
                    .child(record_button),
            )
            .when(duplicate_local, |col| {
                col.child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.warning))
                        .child(self.i18n.t("remote_desktop.keys_mapping_duplicate_warning")),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("remote_desktop.keys_mapping_remote_label")),
                    )
                    .child(quick_presets)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(5.0))
                            .child(mod_chip("Ctrl", draft.remote_ctrl, |d| {
                                d.remote_ctrl = !d.remote_ctrl
                            }))
                            .child(mod_chip("Alt", draft.remote_alt, |d| {
                                d.remote_alt = !d.remote_alt
                            }))
                            .child(mod_chip("Shift", draft.remote_shift, |d| {
                                d.remote_shift = !d.remote_shift
                            }))
                            .child(mod_chip("Win", draft.remote_meta, |d| {
                                d.remote_meta = !d.remote_meta
                            })),
                    )
                    .child(group_tabs)
                    .child(key_chips),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(self.tokens, self.has_background)
                    } else {
                        self.keybinding_row_divider()
                    })
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(self.rd_keycap_pills(&remote_caps, remote_caps.is_empty()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(self.toolbar_action_button(
                                self.i18n.t("common.actions.cancel"),
                                None,
                                ToolbarButtonOptions {
                                    button: ButtonOptions {
                                        variant: ButtonVariant::Secondary,
                                        size: ButtonSize::Sm,
                                        radius: ButtonRadius::Md,
                                        disabled: false,
                                    },
                                    ..ToolbarButtonOptions::default()
                                },
                                move |_, _, cx| {
                                    let _ = cancel_state.update(cx, |s, cx| {
                                        s.shortcuts_mut().close_rd_mapping_draft(cx);
                                    });
                                    cx.stop_propagation();
                                },
                            ))
                            .child(self.toolbar_action_button(
                                self.i18n.t("remote_desktop.keys_mapping_save"),
                                None,
                                ToolbarButtonOptions {
                                    button: ButtonOptions {
                                        variant: ButtonVariant::Default,
                                        size: ButtonSize::Sm,
                                        radius: ButtonRadius::Md,
                                        disabled: !can_save,
                                    },
                                    ..ToolbarButtonOptions::default()
                                },
                                move |_, window, cx| {
                                    let Some(local) = save_local.clone() else {
                                        return;
                                    };
                                    let codes = save_codes.clone();
                                    save_edit(
                                        SettingsWindowRequest::Edit(Box::new(move |settings| {
                                            let mappings = &mut settings
                                                .keybindings
                                                .remote_desktop
                                                .custom_mappings;
                                            mappings.retain(|r| {
                                                !r.local.matches(
                                                    &local.key,
                                                    local.ctrl,
                                                    local.alt,
                                                    local.shift,
                                                    local.meta,
                                                )
                                            });
                                            let id = (1u64..)
                                                .map(|n| format!("rd-map-{n}"))
                                                .find(|candidate| {
                                                    !mappings.iter().any(|r| r.id == *candidate)
                                                })
                                                .unwrap_or_else(|| "rd-map-1".to_string());
                                            mappings.push(RemoteDesktopKeyMappingRule {
                                                id,
                                                enabled: true,
                                                local,
                                                remote_codes: codes,
                                                label: String::new(),
                                            });
                                        })),
                                        window,
                                        cx,
                                    );
                                    let _ = save_state.update(cx, |s, cx| {
                                        s.shortcuts_mut().close_rd_mapping_draft(cx);
                                    });
                                    cx.stop_propagation();
                                },
                            )),
                    ),
            )
            .into_any_element()
    }

    fn rd_keycap_pills(&self, keycaps: &[String], dimmed: bool) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let mut row = div().flex().items_center().gap(px(3.0));
        for (index, cap) in keycaps.iter().enumerate() {
            if index > 0 {
                row = row.child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgba((theme.text_muted << 8) | 0x99))
                        .child("+"),
                );
            }
            row = row.child(
                div()
                    .h(px(22.0))
                    .px(px(7.0))
                    .rounded(px(if modern {
                        self.tokens.radii.modern_scaled(5.0, 8.0)
                    } else {
                        self.tokens.radii.sm
                    }))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::control_border_color(self.tokens)
                    } else {
                        rgba((theme.border << 8) | KEYBINDING_KBD_BORDER_ALPHA)
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_soft_fill_color(self.tokens)
                    } else {
                        rgb(theme.bg_card)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(if dimmed {
                        rgb(theme.text_muted)
                    } else {
                        rgb(theme.text_secondary)
                    })
                    .child(cap.clone()),
            );
        }
        row.into_any_element()
    }
}
