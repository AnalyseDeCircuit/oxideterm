// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

const REMOTE_DESKTOP_KEYS_MENU_WIDTH: f32 = 284.0;
const REMOTE_DESKTOP_KEYS_MENU_GAP: f32 = 4.0;
const REMOTE_DESKTOP_KEYS_MENU_VIEWPORT_PADDING: f32 = 8.0;

#[derive(Clone, Copy)]
pub(super) enum KeysMenuAction {
    Dismiss,
    ReleaseAll,
    Preset(&'static [&'static str]),
    SendCustom,
    OpenMappingSettings,
}

fn modifier_preset_label_key(preset: RemoteDesktopModifierPreset) -> &'static str {
    match preset {
        RemoteDesktopModifierPreset::Passthrough => "remote_desktop.keys_mapping_passthrough",
        RemoteDesktopModifierPreset::MacCommandToControl => {
            "remote_desktop.keys_mapping_cmd_to_ctrl"
        }
        RemoteDesktopModifierPreset::SwapCommandControl => {
            "remote_desktop.keys_mapping_swap_cmd_ctrl"
        }
        RemoteDesktopModifierPreset::SwapAltMeta => "remote_desktop.keys_mapping_swap_alt_meta",
    }
}

const MODIFIER_PRESET_CHOICES: [RemoteDesktopModifierPreset; 4] = [
    RemoteDesktopModifierPreset::Passthrough,
    RemoteDesktopModifierPreset::MacCommandToControl,
    RemoteDesktopModifierPreset::SwapCommandControl,
    RemoteDesktopModifierPreset::SwapAltMeta,
];

impl DesktopChrome<'_> {
    pub(super) fn keys_menu_action(
        &self,
        action: KeysMenuAction,
        cx: &Context<RemoteDesktopSessionEntity>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + Clone + 'static {
        let owner = cx.weak_entity();
        let window_action = self.window_action.clone();
        move |_, window, cx| {
            let closed = owner.update(cx, |session, cx| {
                if !session.keys_menu.open {
                    return None;
                }
                match action {
                    KeysMenuAction::Dismiss | KeysMenuAction::OpenMappingSettings => {}
                    KeysMenuAction::ReleaseAll => session.release_inputs(),
                    KeysMenuAction::Preset(codes) => {
                        session.send_key_chord(codes);
                    }
                    KeysMenuAction::SendCustom => {
                        let codes = session.keys_menu.custom_codes();
                        if !session.send_key_chord(&codes) {
                            return None;
                        }
                    }
                }
                session.close_keys_menu(cx);
                Some(session.tab_id)
            });
            // Restoring focus or opening settings runs outside the session update borrow.
            if let Ok(Some(tab_id)) = closed {
                let next = match action {
                    KeysMenuAction::OpenMappingSettings => {
                        DesktopWindowAction::OpenKeyMappingSettings
                    }
                    _ => DesktopWindowAction::FocusKeyboard(tab_id),
                };
                window_action(next, window, cx);
            }
            cx.stop_propagation();
        }
    }

    pub(super) fn render_remote_desktop_keys_control(
        &self,
        tab_id: TabId,
        disabled: bool,
        menu_open: bool,
        mapping_active: bool,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let desktops = self.desktops.clone();
        let session = cx.entity().downgrade();
        let theme = self.tokens.ui;
        let idle_color = if disabled {
            theme.text_muted
        } else {
            theme.text_secondary
        };
        let icon_color = if !disabled && mapping_active {
            theme.accent
        } else {
            idle_color
        };
        let label = self.i18n.t("remote_desktop.send_keys");
        let trigger = self
            .workspace_toolbar_action_button(
                label,
                Some(Self::render_lucide_icon(
                    LucideIcon::Keyboard,
                    12.0,
                    rgb(icon_color),
                )),
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                        disabled,
                    },
                    height: Some(24.0),
                    padding_x: Some(8.0),
                    font_size: Some(self.tokens.metrics.ui_text_xs),
                    text_color: Some(rgb(idle_color)),
                    hover_text_color: (!disabled).then(|| rgb(theme.text)),
                    hover_background: menu_open.then(|| rgba((theme.bg_hover << 8) | 0xcc)),
                    ..ToolbarButtonOptions::default()
                },
                cx.listener(move |this, _event, _window, cx| {
                    desktops.update(cx, |desktops, _| {
                        desktops.close_resize_menu();
                    });
                    this.toggle_keys_menu(cx);
                    cx.stop_propagation();
                }),
            )
            .id(SharedString::from(format!(
                "remote-desktop-keys-{}",
                tab_id.0
            )))
            .when(menu_open, |button| button.bg(rgb(theme.bg_hover)));

        // Keep trigger bounds warm so the upward popover anchors cleanly on first open.
        select_anchor_probe(
            SelectAnchorId::RemoteDesktopKeysMenu(tab_id.0),
            trigger,
            move |anchor, _window, cx| {
                let _ = session.update(cx, |session, cx| {
                    if session.keys_anchor.replace(anchor) != Some(anchor) && session.keys_menu.open
                    {
                        cx.notify();
                    }
                });
            },
        )
        .into_any_element()
    }

    pub(super) fn render_remote_desktop_keys_menu(
        &self,
        session: &RemoteDesktopSessionEntity,
        window: &Window,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let Some(anchor) = session.keys_anchor else {
            return div().into_any_element();
        };
        let protocol = session.profile.protocol;
        let state = session.keys_menu;
        let viewport = window.viewport_size();
        let estimated_height = self.estimate_keys_menu_height(state.page);
        let (preferred_y, slide_y, origin) =
            self.bar_popover_layout(anchor, estimated_height, REMOTE_DESKTOP_KEYS_MENU_GAP);
        let placement = clamp_context_menu_position(
            f32::from(anchor.bounds.right()) - REMOTE_DESKTOP_KEYS_MENU_WIDTH,
            preferred_y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            REMOTE_DESKTOP_KEYS_MENU_WIDTH,
            estimated_height,
            REMOTE_DESKTOP_KEYS_MENU_VIEWPORT_PADDING,
        );

        let content = match state.page {
            RemoteDesktopKeysMenuPage::Main => self.render_keys_main_page(session, protocol, cx),
            RemoteDesktopKeysMenuPage::Windows => self.render_keys_category_page(
                protocol,
                SpecialKeyCategory::Windows,
                self.i18n.t("remote_desktop.keys_category_windows"),
                cx,
            ),
            RemoteDesktopKeysMenuPage::LinuxTty => self.render_keys_category_page(
                protocol,
                SpecialKeyCategory::LinuxTty,
                self.i18n.t("remote_desktop.keys_category_linux_tty"),
                cx,
            ),
            RemoteDesktopKeysMenuPage::Special => self.render_keys_category_page(
                protocol,
                SpecialKeyCategory::Special,
                self.i18n.t("remote_desktop.keys_category_special"),
                cx,
            ),
            RemoteDesktopKeysMenuPage::Custom => self.render_keys_custom_page(protocol, state, cx),
            RemoteDesktopKeysMenuPage::Mapping => self.render_keys_mapping_page(session, cx),
        };

        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    self.tokens,
                    "remote-desktop-keys-menu",
                    div().child(overlay_content_boundary(content)),
                    slide_y,
                    origin,
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    fn estimate_keys_menu_height(&self, page: RemoteDesktopKeysMenuPage) -> f32 {
        let item_h = context_menu_item_height_estimate(self.tokens);
        let sep_h = context_menu_separator_height_estimate(self.tokens);
        let pad = self.tokens.metrics.ui_menu_padding * 2.0;
        match page {
            RemoteDesktopKeysMenuPage::Main => item_h * 12.0 + sep_h * 2.0 + pad + 8.0,
            RemoteDesktopKeysMenuPage::Windows => item_h * 7.0 + sep_h + pad + 8.0,
            RemoteDesktopKeysMenuPage::LinuxTty => item_h * 9.0 + sep_h + pad + 8.0,
            RemoteDesktopKeysMenuPage::Special => item_h * 6.0 + sep_h + pad + 8.0,
            RemoteDesktopKeysMenuPage::Custom => 332.0,
            RemoteDesktopKeysMenuPage::Mapping => 356.0,
        }
    }

    fn render_keys_main_page(
        &self,
        session: &RemoteDesktopSessionEntity,
        protocol: RemoteDesktopProtocol,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> gpui::Div {
        let effective_preset = session.effective_modifier_preset();
        let mapping_summary = self.i18n.t(modifier_preset_label_key(effective_preset));
        let mut menu = context_menu_event_boundary(
            dropdown_menu_content(self.tokens).w(px(REMOTE_DESKTOP_KEYS_MENU_WIDTH)),
        )
        .child(dropdown_menu_label(
            self.tokens,
            self.i18n.t("remote_desktop.keys_section_common"),
            false,
        ));

        for preset in SPECIAL_KEY_PRESETS
            .iter()
            .filter(|preset| preset.category == SpecialKeyCategory::Common)
        {
            menu = menu.child(self.render_preset_row(protocol, *preset, cx));
        }

        menu = menu
            .child(dropdown_menu_separator(self.tokens))
            .child(self.render_category_nav_row(
                self.i18n.t("remote_desktop.keys_category_windows"),
                None,
                RemoteDesktopKeysMenuPage::Windows,
                cx,
            ))
            .child(self.render_category_nav_row(
                self.i18n.t("remote_desktop.keys_category_linux_tty"),
                None,
                RemoteDesktopKeysMenuPage::LinuxTty,
                cx,
            ))
            .child(self.render_category_nav_row(
                self.i18n.t("remote_desktop.keys_category_special"),
                None,
                RemoteDesktopKeysMenuPage::Special,
                cx,
            ))
            .child(dropdown_menu_separator(self.tokens))
            .child(self.render_category_nav_row(
                self.i18n.t("remote_desktop.keys_custom"),
                None,
                RemoteDesktopKeysMenuPage::Custom,
                cx,
            ))
            .child(self.render_category_nav_row(
                self.i18n.t("remote_desktop.keys_mapping_title"),
                Some(mapping_summary),
                RemoteDesktopKeysMenuPage::Mapping,
                cx,
            ))
            .child(menu_action(
                dropdown_menu_item(
                    self.tokens,
                    self.i18n.t("remote_desktop.keys_release_all"),
                    DropdownMenuItemKind::Plain,
                    false,
                    false,
                ),
                false,
                false,
                ContextMenuActionableStyle::default(),
                self.keys_menu_action(KeysMenuAction::ReleaseAll, cx),
            ));
        menu
    }

    fn render_keys_category_page(
        &self,
        protocol: RemoteDesktopProtocol,
        category: SpecialKeyCategory,
        title: String,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> gpui::Div {
        let mut menu = context_menu_event_boundary(
            dropdown_menu_content(self.tokens).w(px(REMOTE_DESKTOP_KEYS_MENU_WIDTH)),
        )
        .child(self.render_keys_subpage_header(title, cx))
        .child(dropdown_menu_separator(self.tokens));

        for preset in SPECIAL_KEY_PRESETS
            .iter()
            .filter(|preset| preset.category == category)
        {
            menu = menu.child(self.render_preset_row(protocol, *preset, cx));
        }
        menu
    }

    fn render_keys_subpage_header(
        &self,
        title: String,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .px(px(self.tokens.metrics.ui_menu_item_padding_x))
            .py(px(4.0))
            .rounded(px(self.tokens.radii.sm))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(theme.bg_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.keys_menu.set_page(RemoteDesktopKeysMenuPage::Main);
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::ChevronLeft,
                12.0,
                rgb(theme.text_secondary),
            ))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child(title),
            )
            .into_any_element()
    }

    fn render_category_nav_row(
        &self,
        label: String,
        summary: Option<String>,
        page: RemoteDesktopKeysMenuPage,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let row = dropdown_menu_item(
            self.tokens,
            label,
            DropdownMenuItemKind::Plain,
            false,
            false,
        )
        .child(
            div()
                .ml_auto()
                .pl(px(8.0))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.0))
                .when_some(summary, |right, text| {
                    right.child(
                        div()
                            .max_w(px(110.0))
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(text),
                    )
                })
                .child(Self::render_lucide_icon(
                    LucideIcon::ChevronRight,
                    12.0,
                    rgb(theme.text_muted),
                )),
        );
        menu_action(
            row,
            false,
            false,
            ContextMenuActionableStyle::default(),
            cx.listener(move |this, _event, _window, cx| {
                this.keys_menu.set_page(page);
                cx.notify();
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }

    fn render_preset_row(
        &self,
        protocol: RemoteDesktopProtocol,
        preset: SpecialKeyPreset,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let supported = protocol_supports_chord(protocol, preset.codes);
        let label = match preset.label_arg {
            Some(arg) => self.i18n.t(preset.label_key).replace("{{n}}", arg),
            None => self.i18n.t(preset.label_key),
        };
        let row = dropdown_menu_item(
            self.tokens,
            label,
            DropdownMenuItemKind::Plain,
            false,
            !supported,
        )
        .child(
            div()
                .ml_auto()
                .pl(px(8.0))
                .flex_none()
                .child(self.render_keycaps(preset.keycaps, !supported)),
        );

        if supported {
            menu_action(
                row,
                false,
                false,
                ContextMenuActionableStyle::default(),
                self.keys_menu_action(KeysMenuAction::Preset(preset.codes), cx),
            )
            .into_any_element()
        } else {
            let tooltip_text = self.i18n.t("remote_desktop.keys_unsupported_for_protocol");
            let move_action = self.window_action.clone();
            let clear_action = self.window_action.clone();
            row.id(SharedString::from(format!(
                "remote-desktop-key-disabled-{}",
                preset.id
            )))
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                move_action(
                    DesktopWindowAction::ShowCapabilityTooltip {
                        text: tooltip_text.clone(),
                        position: event.position,
                    },
                    window,
                    cx,
                );
            })
            .on_hover(move |hovered: &bool, window, cx| {
                if !*hovered {
                    clear_action(DesktopWindowAction::ClearCapabilityTooltip, window, cx);
                }
            })
            .into_any_element()
        }
    }

    fn render_keys_custom_page(
        &self,
        protocol: RemoteDesktopProtocol,
        state: RemoteDesktopKeysMenuState,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let custom_codes = state.custom_codes();
        let custom_keycaps = state.custom_keycaps();
        let can_send = protocol_supports_chord(protocol, &custom_codes);

        let modifier_chip =
            |label: &'static str, active: bool, toggle: fn(&mut RemoteDesktopKeysMenuState)| {
                div()
                    .flex_1()
                    .h(px(26.0))
                    .px(px(6.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(if active {
                        rgba((theme.accent << 8) | 0xcc)
                    } else {
                        rgba((theme.border << 8) | 0x99)
                    })
                    .bg(if active {
                        rgba((theme.accent << 8) | 0x1a)
                    } else {
                        rgb(theme.bg_card)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(if active {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text_secondary)
                    })
                    .cursor_pointer()
                    .hover(move |style| {
                        style.bg(if active {
                            rgba((theme.accent << 8) | 0x26)
                        } else {
                            rgb(theme.bg_hover)
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            toggle(&mut this.keys_menu);
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    )
                    .child(label)
            };

        let modifier_row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(modifier_chip("Ctrl", state.custom_ctrl, |m| {
                m.custom_ctrl = !m.custom_ctrl
            }))
            .child(modifier_chip("Alt", state.custom_alt, |m| {
                m.custom_alt = !m.custom_alt
            }))
            .child(modifier_chip("Shift", state.custom_shift, |m| {
                m.custom_shift = !m.custom_shift
            }))
            .child(modifier_chip("Win", state.custom_meta, |m| {
                m.custom_meta = !m.custom_meta
            }));

        let mut group_tabs = div().w_full().flex().items_center().gap(px(4.0));
        for (group, label_key) in [
            (CustomKeyGroup::System, "remote_desktop.keys_group_system"),
            (
                CustomKeyGroup::Function,
                "remote_desktop.keys_group_function",
            ),
            (CustomKeyGroup::Letters, "remote_desktop.keys_group_letters"),
            (CustomKeyGroup::Digits, "remote_desktop.keys_group_digits"),
        ] {
            let selected = state.custom_group == group;
            group_tabs = group_tabs.child(
                div()
                    .flex_1()
                    .h(px(22.0))
                    .rounded(px(self.tokens.radii.sm))
                    .bg(if selected {
                        rgb(theme.bg_hover)
                    } else {
                        rgba(0x0000_0000)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .font_weight(if selected {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(if selected {
                        rgb(theme.text)
                    } else {
                        rgb(theme.text_muted)
                    })
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.keys_menu.custom_group = group;
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    )
                    .child(self.i18n.t(label_key)),
            );
        }

        let mut key_grid = {
            use oxideterm_gpui_ui::scroll::ScrollableElement;
            div()
                .w_full()
                .max_h(px(136.0))
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .overflow_y_scrollbar()
                .id("remote-desktop-custom-key-grid")
                .stop_scroll_propagation()
        };
        for option in CUSTOM_KEY_OPTIONS
            .iter()
            .filter(|option| option.group == state.custom_group)
        {
            let supported = protocol_supports_key_code(protocol, option.code);
            let selected = state.custom_key == Some(option.code);
            let code = option.code;
            let mut chip = div()
                .id(SharedString::from(format!("custom-key-{}", option.code)))
                .h(px(24.0))
                .px(px(7.0))
                .rounded(px(self.tokens.radii.sm))
                .border_1()
                .border_color(if selected {
                    rgba((theme.accent << 8) | 0xcc)
                } else {
                    rgba((theme.border << 8) | 0x80)
                })
                .bg(if selected {
                    rgba((theme.accent << 8) | 0x1a)
                } else {
                    rgb(theme.bg_card)
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(self.tokens.metrics.ui_text_2xs))
                .text_color(if !supported {
                    rgba((theme.text_muted << 8) | 0x80)
                } else if selected {
                    rgb(theme.accent)
                } else {
                    rgb(theme.text_secondary)
                })
                .child(option.label);
            if supported {
                chip = chip
                    .cursor_pointer()
                    .hover(move |style| {
                        style.bg(if selected {
                            rgba((theme.accent << 8) | 0x26)
                        } else {
                            rgb(theme.bg_hover)
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.keys_menu.custom_key = if this.keys_menu.custom_key == Some(code) {
                                None
                            } else {
                                Some(code)
                            };
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    );
            } else {
                let tooltip_text = self.i18n.t("remote_desktop.keys_unsupported_for_protocol");
                let move_action = self.window_action.clone();
                let clear_action = self.window_action.clone();
                chip = chip
                    .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                        move_action(
                            DesktopWindowAction::ShowCapabilityTooltip {
                                text: tooltip_text.clone(),
                                position: event.position,
                            },
                            window,
                            cx,
                        );
                    })
                    .on_hover(move |hovered: &bool, window, cx| {
                        if !*hovered {
                            clear_action(DesktopWindowAction::ClearCapabilityTooltip, window, cx);
                        }
                    });
            }
            key_grid = key_grid.child(chip);
        }

        let preview = if custom_keycaps.is_empty() {
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(self.i18n.t("remote_desktop.keys_custom_empty"))
                .into_any_element()
        } else {
            self.render_keycaps(&custom_keycaps, !can_send)
        };

        let send_button = self.workspace_toolbar_action_button(
            self.i18n.t("remote_desktop.keys_send"),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: !can_send,
                },
                height: Some(26.0),
                padding_x: Some(12.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                ..ToolbarButtonOptions::default()
            },
            self.keys_menu_action(KeysMenuAction::SendCustom, cx),
        );

        context_menu_event_boundary(
            dropdown_menu_content(self.tokens).w(px(REMOTE_DESKTOP_KEYS_MENU_WIDTH)),
        )
        .child(self.render_keys_subpage_header(self.i18n.t("remote_desktop.keys_custom"), cx))
        .child(dropdown_menu_separator(self.tokens))
        .child(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("remote_desktop.keys_modifiers")),
                )
                .child(modifier_row)
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("remote_desktop.keys_key")),
                )
                .child(group_tabs)
                .child(key_grid),
        )
        .child(dropdown_menu_separator(self.tokens))
        .child(
            div()
                .px(px(8.0))
                .py(px(6.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(div().min_w_0().flex_1().overflow_hidden().child(preview))
                .child(send_button),
        )
    }

    fn render_keycaps(&self, keycaps: &[&'static str], disabled: bool) -> AnyElement {
        let theme = self.tokens.ui;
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
                    .h(px(18.0))
                    .px(px(5.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | 0x99))
                    .bg(rgb(theme.bg_card))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(if disabled {
                        rgba((theme.text_muted << 8) | 0x80)
                    } else {
                        rgb(theme.text_secondary)
                    })
                    .child(*cap),
            );
        }
        row.into_any_element()
    }

    fn render_keys_mapping_page(
        &self,
        session: &RemoteDesktopSessionEntity,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let protocol = session.profile.protocol;
        let effective = session.effective_modifier_preset();
        let mut menu = context_menu_event_boundary(
            dropdown_menu_content(self.tokens).w(px(REMOTE_DESKTOP_KEYS_MENU_WIDTH)),
        )
        .child(
            self.render_keys_subpage_header(self.i18n.t("remote_desktop.keys_mapping_title"), cx),
        )
        .child(dropdown_menu_separator(self.tokens))
        .child(dropdown_menu_label(
            self.tokens,
            self.i18n.t("remote_desktop.keys_mapping_preset_section"),
            false,
        ));

        for preset in MODIFIER_PRESET_CHOICES {
            let selected = effective == preset;
            let row = dropdown_menu_item(
                self.tokens,
                self.i18n.t(modifier_preset_label_key(preset)),
                DropdownMenuItemKind::Radio(selected),
                false,
                false,
            );
            menu = menu.child(menu_action(
                row,
                false,
                false,
                ContextMenuActionableStyle::default(),
                cx.listener(move |this, _event, _window, cx| {
                    this.set_session_modifier_preset(Some(preset), cx);
                    cx.stop_propagation();
                }),
            ));
        }

        menu = menu
            .child(dropdown_menu_separator(self.tokens))
            .child(dropdown_menu_label(
                self.tokens,
                self.i18n.t("remote_desktop.keys_mapping_custom_section"),
                false,
            ));

        let rules = &session.keyboard_settings.custom_mappings;
        if rules.is_empty() {
            menu = menu.child(
                div()
                    .px(px(self.tokens.metrics.ui_menu_item_padding_x))
                    .py(px(6.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("remote_desktop.keys_mapping_empty")),
            );
        } else {
            let mut list = {
                use oxideterm_gpui_ui::scroll::ScrollableElement;
                div()
                    .w_full()
                    .max_h(px(124.0))
                    .flex()
                    .flex_col()
                    .overflow_y_scrollbar()
                    .id("remote-desktop-keys-mapping-rules")
                    .stop_scroll_propagation()
            };
            for rule in rules {
                let codes: Vec<&str> = rule.remote_codes.iter().map(String::as_str).collect();
                let supported = protocol_supports_chord(protocol, &codes);
                let active = supported && session.is_mapping_rule_active(rule);
                let local_text = rule.local.keycaps(cfg!(target_os = "macos")).join("+");
                let remote_text = rule
                    .remote_codes
                    .iter()
                    .map(|code| oxideterm_remote_desktop::remote_desktop_code_keycap(code))
                    .collect::<Vec<_>>()
                    .join("+");
                let rule_id = rule.id.clone();
                let row = dropdown_menu_item(
                    self.tokens,
                    format!("{local_text} → {remote_text}"),
                    DropdownMenuItemKind::Checkbox(active),
                    false,
                    !supported || !rule.enabled,
                );
                if supported && rule.enabled {
                    list = list.child(menu_action(
                        row,
                        false,
                        false,
                        ContextMenuActionableStyle::default(),
                        cx.listener(move |this, _event, _window, cx| {
                            this.toggle_session_mapping_rule(&rule_id, cx);
                            cx.stop_propagation();
                        }),
                    ));
                } else {
                    list = list.child(row);
                }
            }
            menu = menu.child(list);
        }

        menu.child(dropdown_menu_separator(self.tokens))
            .child(menu_action(
                dropdown_menu_item(
                    self.tokens,
                    self.i18n.t("remote_desktop.keys_mapping_manage"),
                    DropdownMenuItemKind::Plain,
                    false,
                    false,
                )
                .child(div().ml_auto().flex_none().child(
                    Self::render_lucide_icon(LucideIcon::Settings, 12.0, rgb(theme.text_muted)),
                )),
                false,
                false,
                ContextMenuActionableStyle::default(),
                self.keys_menu_action(KeysMenuAction::OpenMappingSettings, cx),
            ))
    }
}
