use super::*;
use oxideterm_gpui_ui::select::{select_event_boundary, select_inline_option_row};

const HOST_TOOLS_SELECTOR_VISIBLE_OPTIONS: usize = 6;

fn connection_tooltip(connection: &MonitorConnectionOption) -> Option<String> {
    let name = connection.label.as_deref()?.trim();
    monitor_connection_endpoint(connection).filter(|endpoint| !name.is_empty() && name != endpoint)
}

fn connection_secondary_host<'a>(
    connection: &'a MonitorConnectionOption,
    display_label: &str,
) -> Option<&'a str> {
    if connection.label.is_none() || connection.host.is_empty() {
        return None;
    }
    #[cfg(not(target_family = "wasm"))]
    if connection.connection_id == LOCAL_HOST_CONNECTION_ID {
        return None;
    }
    // Skip repeating the host when the display label already embeds it (either
    // as the saved title itself or via duplicate-name disambiguation).
    if display_label.contains(connection.host.as_str()) {
        return None;
    }
    Some(connection.host.as_str())
}

impl HostToolsToolbar {
    fn row_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let host = self.host.read(cx);
        if !host.selector_open() || key.modifiers.platform || key.modifiers.control {
            return false;
        }
        if !matches!(
            key.key.as_str(),
            "tab"
                | "right"
                | "arrowright"
                | "left"
                | "arrowleft"
                | "enter"
                | "space"
                | " "
                | "contextmenu"
                | "f10"
        ) {
            self.row_control = None;
            return false;
        }
        let connections = host.monitor_connections();
        let Some(index) = host.selector_highlighted_index(&connections) else {
            return false;
        };
        let target = Target::capture(host, Some(&connections[index].connection_id));
        match key.key.as_str() {
            "tab" | "right" | "arrowright" | "left" | "arrowleft" => {
                let back = key.modifiers.shift || matches!(key.key.as_str(), "left" | "arrowleft");
                let interval = target.enabled() && target.interval().is_some();
                // Focus stays on the trigger. Only the highlighted host owns a keyboard action.
                self.row_control = match (self.row_control, back) {
                    (None, false) if interval => Some(Control::Interval),
                    (None | Some(Control::Interval), false) if target.channel_ready => {
                        Some(Control::Power)
                    }
                    (Some(Control::Power), true) if interval => Some(Control::Interval),
                    (Some(_), true) => None,
                    _ if key.key == "tab" => return false,
                    _ => None,
                };
                self.notify_menu(cx);
                true
            }
            "enter" | "space" | " " | "contextmenu" | "f10" => {
                let Some(control) = self.row_control else {
                    return false;
                };
                let menu = matches!(key.key.as_str(), "contextmenu" | "f10");
                self.trigger(&target, control, menu, window, cx);
                true
            }
            _ => {
                self.row_control = None;
                false
            }
        }
    }

    fn selector_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            return self.menu_key(event, window, cx);
        }
        let key = &event.keystroke;
        if !self.row_key(key, window, cx) {
            if key.key == "tab" {
                self.host
                    .update(cx, |host, cx| host.close_selector(true, cx));
                if key.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            } else if !self.host.update(cx, |host, cx| {
                if !host.selector_open()
                    && matches!(
                        key.key.as_str(),
                        "enter" | "space" | " " | "arrowdown" | "down"
                    )
                {
                    host.focus_selector_trigger(cx);
                }
                host.handle_connection_selector_key(key, cx)
            }) {
                return;
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn connection_trigger(
        &self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        enabled: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> (AnyElement, String) {
        let host = self.host.read(cx);
        let connections = host.monitor_connections();
        let id = host.selected_connection_id();
        let selected = monitor_connection_selected_index(&connections, id.unwrap_or_default());
        let connection = connections
            .get(selected)
            .filter(|c| Some(c.connection_id.as_str()) == id);
        let label = connection
            .map(|connection| monitor_connection_display_label(connection, &connections))
            .unwrap_or_else(|| i18n.t("sidebar.host_tools_polling.choose_host"));
        let can_open = !connections.is_empty();
        let selected_id = connections.get(selected).map(|c| c.connection_id.clone());
        let open = can_open && host.selector_open();
        let origin = host.selector_focus_origin();
        let focused = window.last_input_was_keyboard()
            && (self.selector_focus.is_focused(window)
                || browser_focus_visible(origin.is_some(), origin));
        let running = enabled && id.is_some_and(|id| host.connection_indicator_active(id));
        let tooltip = connection
            .and_then(connection_tooltip)
            .map_or_else(|| label.clone(), |endpoint| format!("{label}\n{endpoint}"));
        let tokens = *tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let trigger = div()
            .id(host_tools_row_id(
                "host-tools-connection",
                id.unwrap_or_default(),
                "trigger",
            ))
            .debug_selector(|| "host-tools-connection".into())
            .flex_initial()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .h(px(24.))
            .px(px(if modern { 7.0 } else { 5.0 }))
            .flex()
            .items_center()
            .gap(px(5.0))
            .rounded(px(if modern {
                tokens.radii.modern_capsule(24.0)
            } else {
                tokens.radii.md
            }))
            .text_size(px(tokens.metrics.titlebar_label_font_size))
            .text_color(rgb(theme.text))
            .tooltip(move |_, cx| tooltip_view(tokens, tooltip.clone(), None, cx))
            .child(div().flex_none().child(render_lucide_icon(
                "lucide/server.svg",
                12.,
                rgb(if running { theme.success } else { theme.text }),
            )))
            .child(
                div()
                    .flex_initial()
                    .min_w_0()
                    .truncate()
                    .child(label.clone()),
            )
            .when(can_open, |trigger| {
                trigger
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .track_focus(&self.selector_focus)
                    .cursor_pointer()
                    .hover(move |hover| hover.bg(hover_bg))
                    .when(open || focused, |trigger| trigger.bg(hover_bg))
                    .child(
                        div().flex_none().child(
                            svg()
                                .path(LucideIcon::ChevronDown.path())
                                .size(px(11.))
                                .text_color(rgb(theme.text_muted))
                                .when(open, |icon| {
                                    icon.with_transformation(gpui::Transformation::rotate(
                                        gpui::radians(std::f32::consts::PI),
                                    ))
                                }),
                        ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.focus(&this.selector_focus, cx);
                            // Outside-down capture already closed an open popup on this click.
                            if !open {
                                this.host.update(cx, |host, cx| {
                                    host.open_selector(
                                        selected,
                                        selected_id.as_deref(),
                                        BrowserFocusOrigin::Pointer,
                                        cx,
                                    )
                                });
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .on_key_down(cx.listener(Self::selector_key))
            });
        (trigger.into_any_element(), label)
    }

    pub(crate) fn render_connection_menu(
        &self,
        render: &MonitorRenderContext,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let host = self.host.read(cx);
        if !host.selector_open() {
            return None;
        }
        let connections = host.monitor_connections();
        let selected_id = host.selected_connection_id();
        (!connections.is_empty()).then(|| {
            let tokens = &render.tokens;
            let tooltip_tokens = *tokens;
            let mono_font_family = &render.mono_font_family;
            let menu_padding = tokens.metrics.ui_menu_padding;
            let popup_viewport_max_height = 2.0 * menu_padding
                + HOST_TOOLS_SELECTOR_VISIBLE_OPTIONS as f32 * tokens.metrics.ui_control_height;
            let highlighted = host.selector_highlighted_index(&connections);
            let mut options = div()
                .id("host-tools-connection-selector-scroll")
                .debug_selector(|| "host-tools-connection-selector-scroll".into())
                .w_full()
                .max_h(px(popup_viewport_max_height))
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .track_scroll(host.selector_scroll_handle())
                .p(px(menu_padding));
            let labels = ConnectionLabelIndex::new(&connections);
            for (index, connection) in connections.iter().enumerate() {
                let connection_id = connection.connection_id.clone();
                let hover_id = connection_id.clone();
                let selected = Some(connection.connection_id.as_str()) == selected_id;
                let highlighted = highlighted == Some(index);
                let display_label = labels.display(connection);
                let secondary_host =
                    connection_secondary_host(connection, &display_label).map(str::to_owned);
                let target = Target::capture(host, Some(&connection_id));
                let tooltip = connection_tooltip(connection).map_or_else(
                    || display_label.clone(),
                    |endpoint| format!("{display_label}\n{endpoint}"),
                );
                let controls = self.controls(
                    &target,
                    &display_label,
                    Placement::Row { index, highlighted },
                    tokens,
                    &render.i18n,
                    window,
                    cx,
                );
                let row = select_inline_option_row(tokens, selected, highlighted && !selected)
                    .flex_none()
                    .min_w_0()
                    .overflow_hidden()
                    .rounded(px(tokens.radii.md))
                    .px(px(tokens.metrics.ui_menu_item_padding_x))
                    .gap_1()
                    .child(div().flex_none().child(render_lucide_icon(
                        "lucide/server.svg",
                        14.0,
                        if selected {
                            rgb(tokens.ui.accent)
                        } else if highlighted {
                            rgb(tokens.ui.text_heading)
                        } else {
                            rgb(tokens.ui.text)
                        },
                    )))
                    .child(
                        div()
                            .id("host-tool-host-name")
                            .debug_selector(|| format!("host-tool-name-{index}"))
                            .tooltip(move |_, cx| {
                                tooltip_view(tooltip_tokens, tooltip.clone(), None, cx)
                            })
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .whitespace_nowrap()
                            .when(connection.label.is_none(), |text| {
                                text.font_family(mono_font_family.clone())
                            })
                            .text_color(rgb(tokens.ui.text))
                            .child(display_label),
                    )
                    .when_some(secondary_host, |row, host| {
                        row.child(
                            div()
                                .flex_initial()
                                .min_w_0()
                                .max_w(relative(0.28))
                                .truncate()
                                .whitespace_nowrap()
                                .font_family(mono_font_family.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(host),
                        )
                    })
                    .child(controls.flex_none());
                options = options.child(
                    select_option_action(
                        row.on_mouse_move(cx.listener(move |this, _event, _window, cx| {
                            if this.menu.is_none() {
                                this.row_control = None;
                                this.host.update(cx, |host, cx| {
                                    host.highlight_selector_id(&hover_id, cx)
                                });
                            }
                        })),
                        false,
                        false,
                        cx.listener(move |this, _event, _window, cx| {
                            this.host.update(cx, |host, cx| {
                                host.select_connection_for_active_tool(
                                    connection_id.clone(),
                                    None,
                                    cx,
                                )
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .id(host_tools_row_id(
                        "host-tools-connection-option",
                        &connection.connection_id,
                        "row",
                    )),
                );
            }
            // Keep the scroll viewport inside the outer event boundary so wheel
            // scrolling updates this list without leaking to the panel behind
            // while the scrollbar stays pinned to the visible frame.
            let popup = select_event_boundary(
                div()
                    .debug_selector(|| "host-tools-connection-popup".into())
                    .absolute()
                    .top_1()
                    .left_2()
                    .right_2()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        // A deferred options popup can extend past the last host row.
                        if !this
                            .menu
                            .as_ref()
                            .is_some_and(|menu| menu.scroll.bounds().contains(&event.position))
                        {
                            this.host
                                .update(cx, |host, cx| host.close_selector(true, cx));
                        }
                    }))
                    .overflow_hidden()
                    .rounded(px(if tokens.is_modern_shell() {
                        tokens.radii.modern_menu()
                    } else {
                        tokens.radii.md
                    }))
                    .when(tokens.is_modern_shell(), |popup| popup.clip_rounded())
                    .border_1()
                    .border_color(if tokens.is_modern_shell() {
                        oxideterm_gpui_ui::surface::modern_popover_border_color(tokens)
                    } else {
                        rgb(tokens.ui.border)
                    })
                    .bg(rgb(if tokens.is_modern_shell() {
                        tokens.ui.bg_elevated
                    } else {
                        tokens.ui.bg_panel
                    }))
                    .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens)),
            )
            .child(options)
            .vertical_scrollbar(host.selector_scroll_handle());
            oxideterm_gpui_ui::opaque_control_surface(popup)
        })
    }
}
