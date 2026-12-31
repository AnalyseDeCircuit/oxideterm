use super::*;
use oxideterm_gpui_ui::select::{select_event_boundary, select_inline_option_row};

impl HostToolsToolbar {
    pub fn close_tool_switcher(&mut self, cx: &mut Context<Self>) {
        if self.tool_switcher_open {
            self.tool_switcher_open = false;
            App::notify(cx, self.host.entity_id());
            cx.notify();
        }
    }

    pub fn render_tool_switcher_trigger(
        &mut self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let active_tool = self.host.read(cx).active_tool();
        let open = self.tool_switcher_open;
        let radius = if modern {
            tokens.radii.modern_capsule(24.0)
        } else {
            tokens.radii.sm
        };
        let bg = if modern {
            if open {
                rgba((theme.accent << 8) | 0x22)
            } else {
                oxideterm_gpui_ui::control_soft_fill_color(tokens)
            }
        } else if open {
            rgb(theme.bg_hover)
        } else {
            rgba(0x00000000)
        };
        let border = if modern {
            if open {
                rgba((theme.accent << 8) | 0x55)
            } else {
                oxideterm_gpui_ui::control_border_color(tokens)
            }
        } else {
            rgba(0x00000000)
        };
        let hover_bg = if modern {
            if open {
                rgba((theme.accent << 8) | 0x2b)
            } else {
                oxideterm_gpui_ui::control_soft_hover_color(tokens)
            }
        } else {
            rgb(theme.bg_hover)
        };
        div()
            .id("host-tools-group-switcher-trigger")
            .h(px(24.0))
            .flex_initial()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .px(px(if modern { 8.0 } else { 6.0 }))
            .rounded(px(radius))
            .bg(bg)
            .when(modern, |d| d.border_1().border_color(border))
            .hover(move |d| d.bg(hover_bg))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.0))
            .child(div().flex_none().child(render_lucide_icon(
                active_tool.icon().path(),
                13.0,
                rgb(if open {
                    theme.accent
                } else {
                    theme.text_secondary
                }),
            )))
            .child(
                div()
                    .flex_initial()
                    .min_w_0()
                    .truncate()
                    .text_size(px(tokens.metrics.titlebar_label_font_size))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(if open {
                        theme.accent
                    } else {
                        theme.text_heading
                    }))
                    .child(i18n.t(active_tool.label_key())),
            )
            .child(
                div().flex_none().child(
                    svg()
                        .path(LucideIcon::ChevronDown.path())
                        .size(px(11.0))
                        .text_color(rgb(if open { theme.accent } else { theme.text_muted }))
                        .when(open, |icon| {
                            icon.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                std::f32::consts::PI,
                            )))
                        }),
                ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    // Outside-down capture already closed an open popup on this click.
                    if !open {
                        this.tool_switcher_open = true;
                        this.menu = None;
                        this.host
                            .update(cx, |host, cx| host.close_selector(false, cx));
                        App::notify(cx, this.host.entity_id());
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    pub fn render_tool_switcher_menu(
        &mut self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        grouped: bool,
        pinned: &[String],
        layout: &oxideterm_settings::HostToolsLayoutState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.tool_switcher_open {
            return None;
        }
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let active_tool = self.host.read(cx).active_tool();
        let resolved_groups = crate::rail::resolved_host_tool_groups(layout);
        let current_group = resolved_groups
            .iter()
            .find(|group| group.tools.contains(&active_tool))
            .or_else(|| resolved_groups.first());
        let (group_label, group_tools): (String, Vec<ContextSidebarTool>) = match current_group {
            Some(group) => (group.label(i18n), group.tools.clone()),
            None => (i18n.t(active_tool.group().label_key()), vec![active_tool]),
        };
        let menu_padding = tokens.metrics.ui_menu_padding;
        let row_radius = if modern {
            tokens.radii.modern_row()
        } else {
            tokens.radii.sm
        };
        let pin_label = i18n.t("sidebar.actions.pin_tool");
        let unpin_label = i18n.t("sidebar.actions.unpin_tool");
        let tooltip_tokens = *tokens;

        let mut list = div()
            .w_full()
            .flex()
            .flex_col()
            .p(px(menu_padding))
            .gap(px(2.0))
            .child(
                div()
                    .px(px(tokens.metrics.ui_menu_item_padding_x))
                    .py(px(3.0))
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .child(group_label),
            );

        for (index, &tool) in group_tools.iter().enumerate() {
            let selected = tool == active_tool;
            let key = oxideterm_settings::HostToolId::from(tool).as_str();
            let is_pinned = pinned.iter().any(|entry| entry == key);
            let row_group = SharedString::from(format!("host-tool-switcher-row-{index}"));
            let pin_tooltip = if is_pinned {
                unpin_label.clone()
            } else {
                pin_label.clone()
            };
            let pin_hover_bg = if modern {
                oxideterm_gpui_ui::control_soft_hover_color(tokens)
            } else {
                rgb(theme.bg_hover)
            };

            let row = select_inline_option_row(tokens, selected, false)
                .group(row_group.clone())
                .h(px(30.0))
                .px(px(tokens.metrics.ui_menu_item_padding_x))
                .rounded(px(row_radius))
                .gap(px(8.0))
                .child(div().flex_none().child(render_lucide_icon(
                    tool.icon().path(),
                    14.0,
                    rgb(if selected {
                        theme.accent
                    } else {
                        theme.text_muted
                    }),
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .font_weight(if selected {
                            gpui::FontWeight::MEDIUM
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(rgb(if selected { theme.accent } else { theme.text }))
                        .child(i18n.t(tool.label_key())),
                )
                .when(selected, |row| {
                    row.child(div().flex_none().child(render_lucide_icon(
                        LucideIcon::Check.path(),
                        13.0,
                        rgb(theme.accent),
                    )))
                })
                .when(grouped, |row| {
                    row.child(
                        div()
                            .id(SharedString::from(format!("host-tool-pin-{key}")))
                            .size(px(22.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(if modern {
                                tokens.radii.modern_scaled(5.0, 6.0)
                            } else {
                                tokens.radii.sm
                            }))
                            .cursor_pointer()
                            .opacity(if is_pinned { 1.0 } else { 0.0 })
                            .group_hover(row_group, |btn| btn.opacity(1.0))
                            .hover(move |btn| btn.bg(pin_hover_bg))
                            .tooltip(move |_, cx| {
                                tooltip_view(tooltip_tokens, pin_tooltip.clone(), None, cx)
                            })
                            .child(render_lucide_icon(
                                LucideIcon::Pin.path(),
                                12.0,
                                rgb(if is_pinned {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, window, cx| {
                                    (this.dispatch)(
                                        HostToolsWindowIntent::TogglePinHostTool(tool),
                                        window,
                                        cx,
                                    );
                                    App::notify(cx, this.host.entity_id());
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                });

            list = list.child(
                select_option_action(
                    row,
                    false,
                    false,
                    cx.listener(move |this, _event, _window, cx| {
                        this.tool_switcher_open = false;
                        this.host.update(cx, |host, cx| {
                            host.select_sidebar_tool(tool, cx);
                        });
                        App::notify(cx, this.host.entity_id());
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .id(SharedString::from(format!("host-tool-switcher-opt-{key}"))),
            );
        }

        let popup = select_event_boundary(
            div()
                .debug_selector(|| "host-tools-group-switcher-popup".into())
                .absolute()
                .top_1()
                .left_2()
                .w(px(224.0))
                .max_w_full()
                .flex()
                .flex_col()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _event: &MouseDownEvent, _, cx| {
                    this.close_tool_switcher(cx);
                }))
                .overflow_hidden()
                .rounded(px(if modern {
                    tokens.radii.modern_menu()
                } else {
                    tokens.radii.md
                }))
                .when(modern, |popup| popup.clip_rounded())
                .border_1()
                .border_color(if modern {
                    oxideterm_gpui_ui::surface::modern_popover_border_color(tokens)
                } else {
                    rgb(theme.border)
                })
                .bg(rgb(if modern {
                    theme.bg_elevated
                } else {
                    theme.bg_panel
                }))
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens)),
        )
        .child(list);

        Some(oxideterm_gpui_ui::opaque_control_surface(popup))
    }
}
