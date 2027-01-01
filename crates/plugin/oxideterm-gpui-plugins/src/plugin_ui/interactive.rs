// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    PluginOpenMenu, PluginSplitDrag,
    controls::{native_plugin_layout_gap, native_plugin_ui_tone_color},
    native_plugin_control_label, native_plugin_ui_control_context,
    view::ControlPanel,
};
use crate::plugin_host;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    MaterialRole, button::ButtonVariant, icons::LucideIcon, material_surface, modal::modal_backdrop,
};
use serde_json::json;

const DEFAULT_HORIZONTAL_SPLIT_SIZE: f32 = 280.0;
const DEFAULT_VERTICAL_SPLIT_SIZE: f32 = 220.0;
const SPLIT_HANDLE_HIT_SIZE: f32 = 8.0;

impl ControlPanel {
    pub(super) fn render_native_plugin_resizable_split(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context.clone(), control, render_generation)
        });
        let vertical = control.direction.as_deref() == Some("vertical");
        let fill = control.size.as_deref() == Some("fill");
        let default_min: f32 = if vertical { 100.0 } else { 140.0 };
        let default_max: f32 = if vertical { 720.0 } else { 760.0 };
        let min_size = control
            .min_size
            .map(|v| (v as f32).max(60.0))
            .unwrap_or(default_min);
        let max_size = control
            .max_size
            .map(|v| (v as f32).max(min_size))
            .unwrap_or(default_max.max(min_size));
        let default_size = control
            .sidebar_width
            .or(control.height)
            .map(|v| v as f32)
            .unwrap_or(if vertical {
                DEFAULT_VERTICAL_SPLIT_SIZE
            } else {
                DEFAULT_HORIZONTAL_SPLIT_SIZE
            })
            .clamp(min_size, max_size);
        let current_size =
            self.plugin_ui_state(cx)
                .split_size(key, default_size, min_size, max_size);
        let emit_context = control.id.is_some().then_some(context);
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, false);
        let accent = rgb(self.tokens.ui.accent);
        let gap = native_plugin_layout_gap(&self.tokens, control.gap.as_deref());

        let mut iter = control.children.iter();
        let first_child = iter.next().map(|child| {
            self.render_nested_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                child,
                render_generation,
                cx,
            )
        });
        let rest_children: Vec<AnyElement> = iter
            .map(|child| {
                self.render_nested_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    child,
                    render_generation,
                    cx,
                )
            })
            .collect();

        let reset_context = emit_context.clone();
        let handle_id = SharedString::from(format!("plugin-split-handle-{key}"));
        let handle = div()
            .id(handle_id.clone())
            .group(handle_id.clone())
            .flex_none()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .when_else(
                vertical,
                |el| {
                    el.w_full()
                        .h(px(SPLIT_HANDLE_HIT_SIZE))
                        .cursor(CursorStyle::ResizeRow)
                },
                |el| {
                    el.h_full()
                        .w(px(SPLIT_HANDLE_HIT_SIZE))
                        .cursor(CursorStyle::ResizeColumn)
                },
            )
            .child(
                div()
                    .when_else(
                        vertical,
                        |line| line.w_full().h(px(1.0)),
                        |line| line.h_full().w(px(1.0)),
                    )
                    .bg(seam)
                    .group_hover(handle_id, move |style| style.bg(accent)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    if event.click_count >= 2 {
                        this.update_plugin_ui_state(cx, |ui| ui.reset_split_size(key));
                        if let Some(ctx) = &reset_context {
                            this.host.dispatch(
                                ctx.clone(),
                                "resize",
                                json!({ "size": default_size }),
                                cx,
                            );
                        }
                        this.host.refresh(cx);
                        cx.stop_propagation();
                        return;
                    }
                    let start_pos = if vertical {
                        f32::from(event.position.y)
                    } else {
                        f32::from(event.position.x)
                    };
                    this.update_plugin_ui_state(cx, |ui| {
                        ui.begin_split_drag(PluginSplitDrag {
                            control_key: key,
                            context: emit_context.clone(),
                            vertical,
                            start_pos,
                            start_size: current_size,
                            min_size,
                            max_size,
                        });
                    });
                    cx.stop_propagation();
                }),
            );

        let mut split = div()
            .w_full()
            .min_w_0()
            .flex()
            .when_else(vertical, |el| el.flex_col(), |el| el.flex_row())
            .when(fill, |el| {
                el.flex_1().min_h_0().items_stretch().overflow_hidden()
            });

        if let Some(first) = first_child {
            let first_pane = div()
                .flex_none()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .when_else(
                    vertical,
                    |pane| pane.w_full().h(px(current_size)),
                    |pane| pane.h_full().w(px(current_size)),
                )
                .when(fill && !vertical && gap <= 0.5, |pane| {
                    pane.bg(rgb(self.tokens.ui.bg_panel))
                })
                .child(first);
            split = split.child(first_pane);
        }

        if !rest_children.is_empty() {
            split = split.child(handle).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(gap))
                    .when(fill, |pane| pane.size_full().overflow_hidden())
                    .children(rest_children),
            );
        }

        split.into_any_element()
    }

    pub(super) fn render_native_plugin_scroll_container(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context, control, render_generation)
        });
        let handle = self.update_plugin_ui_state(cx, |ui| ui.scroll_handle(key));
        let gap = native_plugin_layout_gap(&self.tokens, control.gap.as_deref());
        let fill = control.size.as_deref() == Some("fill") && control.height.is_none();
        let horizontal = control.direction.as_deref() == Some("horizontal");
        let both = control.direction.as_deref() == Some("both");

        let children: Vec<AnyElement> = control
            .children
            .iter()
            .map(|child| {
                self.render_nested_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    child,
                    render_generation,
                    cx,
                )
            })
            .collect();

        let mut viewport = div()
            .id(SharedString::from(format!("plugin-scroll-{key}")))
            .w_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .when_else(horizontal, |el| el.flex_row(), |el| el.flex_col())
            .gap(px(gap))
            .track_scroll(&handle)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .children(children);

        viewport = if both {
            viewport.overflow_scroll()
        } else if horizontal {
            viewport.overflow_x_scroll()
        } else {
            viewport.overflow_y_scroll()
        };

        let mut wrapper = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden();

        if fill {
            wrapper = wrapper.flex_1().min_h_0();
            viewport = viewport.flex_1().h_full();
        } else if let Some(height) = control.height {
            let clamped = (height as f32).clamp(64.0, 960.0);
            wrapper = wrapper.h(px(clamped));
            viewport = viewport.h_full();
        }

        wrapper
            .child(viewport)
            .when(!horizontal, |el| {
                el.child(oxideterm_gpui_ui::scroll::vertical_scrollbar_layer(
                    SharedString::from(format!("plugin-scroll-bar-{key}")),
                    &handle,
                ))
            })
            .into_any_element()
    }

    pub(super) fn render_native_plugin_menu_button(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context.clone(), control, render_generation)
        });
        let items = control.menu_items.clone().unwrap_or_default();
        let disabled = control.disabled || control.loading || items.is_empty();
        let is_open = self
            .plugin_ui_state(cx)
            .open_menu
            .as_ref()
            .is_some_and(|menu| menu.control_key == key);
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let label = native_plugin_control_label(control, "");
        let icon = control.icon.as_deref().map(LucideIcon::from_plugin_name);
        let variant = match control.variant.as_deref() {
            Some("primary") => ButtonVariant::Default,
            Some("ghost") => ButtonVariant::Ghost,
            Some("danger") => ButtonVariant::Destructive,
            _ => ButtonVariant::Secondary,
        };
        let is_compact = control.size.as_deref() == Some("small");
        let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
        let trigger = div()
            .id(SharedString::from(format!("plugin-menu-btn-{key}")))
            .h(px(if is_compact { 24.0 } else { 28.0 }))
            .px(px(if label.is_empty() { 6.0 } else { 9.0 }))
            .rounded(px(if modern {
                tokens.radii.modern_row()
            } else {
                tokens.radii.md
            }))
            .border_1()
            .border_color(if is_open {
                rgba((tokens.ui.accent << 8) | 0x80)
            } else if variant == ButtonVariant::Ghost {
                rgba(0x00000000)
            } else {
                oxideterm_gpui_ui::control_border_color(&tokens)
            })
            .bg(if is_open {
                hover_bg
            } else if variant == ButtonVariant::Ghost {
                rgba(0x00000000)
            } else {
                rgb(tokens.ui.bg_elevated)
            })
            .flex()
            .items_center()
            .gap(px(5.0))
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(if disabled {
                rgba((tokens.ui.text_muted << 8) | 0x80)
            } else {
                rgb(tokens.ui.text)
            })
            .when(!disabled, |btn| {
                btn.cursor_pointer()
                    .hover(move |style| style.bg(hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.update_plugin_ui_state(cx, |ui| {
                                if ui
                                    .open_menu
                                    .as_ref()
                                    .is_some_and(|menu| menu.control_key == key)
                                {
                                    ui.close_menu_overlay();
                                } else {
                                    ui.open_menu_overlay(PluginOpenMenu {
                                        control_key: key,
                                        context: context.clone(),
                                        event_name: "menuAction",
                                        row_key: None,
                                        position: event.position,
                                        items: items.clone(),
                                    });
                                }
                            });
                            this.host.refresh(cx);
                            cx.stop_propagation();
                        }),
                    )
            })
            .when_some(icon, |btn, icon| {
                btn.child(
                    svg()
                        .path(icon.path())
                        .size(px(13.0))
                        .text_color(rgb(tokens.ui.text_muted)),
                )
            })
            .when(!label.is_empty(), |btn| btn.child(label))
            .child(
                svg()
                    .path(LucideIcon::ChevronDown.path())
                    .size(px(11.0))
                    .text_color(rgb(tokens.ui.text_muted)),
            );

        trigger.into_any_element()
    }

    pub(super) fn render_native_plugin_context_menu(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context.clone(), control, render_generation)
        });
        let items = control.menu_items.clone().unwrap_or_default();
        let disabled = control.disabled || items.is_empty();
        let body = self.render_nested_controls(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            &control.children,
            render_generation,
            cx,
        );

        div()
            .w_full()
            .min_w_0()
            .when(!disabled, |el| {
                el.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        this.update_plugin_ui_state(cx, |ui| {
                            ui.open_menu_overlay(PluginOpenMenu {
                                control_key: key,
                                context: context.clone(),
                                event_name: "contextAction",
                                row_key: None,
                                position: event.position,
                                items: items.clone(),
                            });
                        });
                        this.host.refresh(cx);
                        cx.stop_propagation();
                    }),
                )
            })
            .child(body)
            .into_any_element()
    }

    pub(super) fn render_native_plugin_modal_or_drawer(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        is_drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context.clone(), control, render_generation)
        });
        if !control.open {
            return div().into_any_element();
        }
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let hairline = oxideterm_gpui_ui::hairline_divider_color(&tokens, false);
        let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
        let title = control.label.clone().unwrap_or_default();
        let description = control.description.clone();
        let body = self.render_nested_controls(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            &control.children,
            render_generation,
            cx,
        );
        let scroll_handle = self.update_plugin_ui_state(cx, |ui| ui.scroll_handle(key));
        let close_ctx = context.clone();
        let backdrop_ctx = context;

        let header = div()
            .flex_none()
            .w_full()
            .px(px(16.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(hairline)
            .flex()
            .items_start()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(!title.is_empty(), |col| {
                        col.child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_sm))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(tokens.ui.text_heading))
                                .child(title),
                        )
                    })
                    .when_some(description, |col, desc| {
                        col.child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(desc),
                        )
                    }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("plugin-overlay-close-{key}")))
                    .flex_none()
                    .size(px(24.0))
                    .rounded(px(tokens.radii.sm))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg))
                    .child(
                        svg()
                            .path(LucideIcon::X.path())
                            .size(px(14.0))
                            .text_color(rgb(tokens.ui.text_muted)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.host.dispatch(
                                close_ctx.clone(),
                                "close",
                                json!({ "open": false }),
                                cx,
                            );
                            this.host.refresh(cx);
                            cx.stop_propagation();
                        }),
                    ),
            );

        let content_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("plugin-overlay-scroll-{key}")))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll_handle)
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .p(px(16.0))
                    .child(body),
            )
            .child(oxideterm_gpui_ui::scroll::vertical_scrollbar_layer(
                SharedString::from(format!("plugin-overlay-scrollbar-{key}")),
                &scroll_handle,
            ));

        let surface = if is_drawer {
            let side_left = control.side.as_deref() == Some("left");
            let width = control
                .width
                .map(|w| (w as f32).clamp(260.0, 720.0))
                .unwrap_or(380.0);
            material_surface(&tokens, div(), MaterialRole::Dialog)
                .w(px(width))
                .max_w(relative(0.92))
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .when_else(side_left, |el| el.border_r_1(), |el| el.border_l_1())
                .border_color(if modern {
                    oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
                } else {
                    rgb(tokens.ui.border)
                })
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(header)
                .child(content_area)
        } else {
            let width = control
                .width
                .map(|w| (w as f32).clamp(280.0, 760.0))
                .unwrap_or(480.0);
            let radius = if modern {
                tokens.radii.modern_modal()
            } else {
                tokens.radii.lg
            };
            material_surface(&tokens, div(), MaterialRole::Dialog)
                .w(px(width))
                .max_w(relative(0.92))
                .max_h(relative(0.86))
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(px(radius))
                .when(modern, |el| el.clip_rounded())
                .border_1()
                .border_color(if modern {
                    oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
                } else {
                    rgb(tokens.ui.border)
                })
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(header)
                .child(content_area)
        };

        let side_left = control.side.as_deref() == Some("left");
        let backdrop_color = if tokens.ui.is_light() {
            rgba(0x0f172a40)
        } else {
            rgba(0x00000066)
        };
        deferred(
            modal_backdrop(backdrop_color)
                .absolute()
                .inset_0()
                .flex()
                .when_else(
                    is_drawer,
                    |el| {
                        el.items_stretch().when_else(
                            side_left,
                            |el| el.justify_start(),
                            |el| el.justify_end(),
                        )
                    },
                    |el| el.items_center().justify_center().p(px(16.0)),
                )
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.host.dispatch(
                            backdrop_ctx.clone(),
                            "close",
                            json!({ "open": false }),
                            cx,
                        );
                        this.host.refresh(cx);
                        cx.stop_propagation();
                    }),
                )
                .child(surface),
        )
        .with_priority(3)
        .into_any_element()
    }

    pub(super) fn render_native_plugin_chart(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let series = control.series.as_deref().unwrap_or_default();
        let variant = control.variant.as_deref().unwrap_or("line");
        let is_sparkline = variant == "sparkline";
        let is_bar = variant == "bar";
        let plot_height = control
            .height
            .map(|h| (h as f32).clamp(36.0, 420.0))
            .unwrap_or(if is_sparkline { 48.0 } else { 150.0 });
        let unit = control.unit.as_deref().unwrap_or("");
        let (min_val, max_val) = chart_bounds(series);

        let palette = [
            tokens.ui.accent,
            tokens.ui.success,
            tokens.ui.warning,
            tokens.ui.info,
            tokens.ui.error,
        ];
        let series_colors: Vec<u32> = series
            .iter()
            .enumerate()
            .map(|(i, s)| {
                s.tone
                    .as_deref()
                    .map(|tone| native_plugin_ui_tone_color(&tokens, Some(tone)))
                    .unwrap_or_else(|| palette[i % palette.len()])
            })
            .collect();

        let plot: AnyElement = if is_bar {
            let max_points = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
            let span = (max_val - min_val.min(0.0)).max(f64::EPSILON);
            let bar_cols = (0..max_points).map(|idx| {
                let category = control
                    .categories
                    .as_ref()
                    .and_then(|cats| cats.get(idx))
                    .cloned();
                let bars = series.iter().enumerate().map(|(s_idx, s)| {
                    let value = s.values.get(idx).copied().unwrap_or(0.0);
                    let frac = ((value - min_val.min(0.0)) / span).clamp(0.02, 1.0) as f32;
                    let bar_h = (plot_height * frac).max(2.0);
                    div()
                        .flex_1()
                        .min_w(px(4.0))
                        .h(px(bar_h))
                        .rounded_t(px(if modern { 3.0 } else { 2.0 }))
                        .bg(rgb(series_colors[s_idx]))
                });
                div()
                    .flex_1()
                    .min_w(px(14.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .flex()
                            .items_end()
                            .gap(px(2.0))
                            .children(bars),
                    )
                    .when_some(category, |col, cat| {
                        col.child(
                            div()
                                .w_full()
                                .truncate()
                                .text_center()
                                .text_size(px(10.0))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(cat),
                        )
                    })
            });
            div()
                .w_full()
                .h(px(plot_height))
                .flex()
                .items_end()
                .gap(px(6.0))
                .children(bar_cols)
                .into_any_element()
        } else {
            let plot_series: Vec<(u32, Vec<f64>)> = series
                .iter()
                .enumerate()
                .map(|(idx, s)| (series_colors[idx], s.values.clone()))
                .collect();
            let grid_color = oxideterm_gpui_ui::hairline_divider_color(&tokens, false);
            canvas(
                move |_bounds, _window, _cx| (),
                move |bounds, (), window, _cx| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 2.0 || h <= 2.0 {
                        return;
                    }
                    let pad_y = 6.0_f32;
                    let usable_h = (h - pad_y * 2.0).max(1.0);
                    if !is_sparkline {
                        for step in [0.0_f32, 0.5, 1.0] {
                            let y = bounds.origin.y + px(pad_y + usable_h * step);
                            let mut rule = PathBuilder::stroke(px(1.0));
                            rule.move_to(point(bounds.origin.x, y));
                            rule.line_to(point(bounds.origin.x + bounds.size.width, y));
                            if let Ok(path) = rule.build() {
                                window.paint_path(path, grid_color);
                            }
                        }
                    }
                    let span = (max_val - min_val).max(f64::EPSILON);
                    for (color_hex, values) in &plot_series {
                        if values.is_empty() {
                            continue;
                        }
                        let count = values.len();
                        let mut stroke = PathBuilder::stroke(px(1.75));
                        for (i, v) in values.iter().enumerate() {
                            let x_frac = if count <= 1 {
                                0.5
                            } else {
                                i as f32 / (count - 1) as f32
                            };
                            let y_frac = ((v - min_val) / span).clamp(0.0, 1.0) as f32;
                            let pt = point(
                                bounds.origin.x + px(x_frac * w),
                                bounds.origin.y + px(pad_y + usable_h * (1.0 - y_frac)),
                            );
                            if i == 0 {
                                stroke.move_to(pt);
                            } else {
                                stroke.line_to(pt);
                            }
                        }
                        if let Ok(path) = stroke.build() {
                            window.paint_path(path, rgb(*color_hex));
                        }
                    }
                },
            )
            .w_full()
            .h(px(plot_height))
            .into_any_element()
        };

        let header = (!is_sparkline).then(|| {
            let legend_items = series.iter().enumerate().map(|(i, s)| {
                let latest = s
                    .values
                    .last()
                    .copied()
                    .map(|v| format_chart_value(v, unit));
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(div().size(px(7.0)).rounded_full().bg(rgb(series_colors[i])))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(tokens.ui.text_secondary))
                            .child(s.label.clone()),
                    )
                    .when_some(latest, |row, val| {
                        row.child(
                            div()
                                .font_family(self.mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(tokens.ui.text))
                                .child(val),
                        )
                    })
            });
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .when_some(control.label.clone(), |row, title| {
                    row.child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(tokens.ui.text_heading))
                            .child(title),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .children(legend_items),
                )
        });

        let footer = (!is_sparkline && !is_bar).then(|| {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .font_family(self.mono_font.clone())
                .text_size(px(10.0))
                .text_color(rgb(tokens.ui.text_muted))
                .child(format!("min {}", format_chart_value(min_val, unit)))
                .child(format!("max {}", format_chart_value(max_val, unit)))
        });

        oxideterm_gpui_ui::semantic_surface(
            &tokens,
            oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::InsetGroup)
                .padding(if is_sparkline {
                    oxideterm_gpui_ui::SurfacePadding::Compact
                } else {
                    oxideterm_gpui_ui::SurfacePadding::Normal
                }),
        )
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(header)
        .child(plot)
        .children(footer)
        .into_any_element()
    }

    pub(super) fn render_active_menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.plugin_ui_state(cx).open_menu.clone()?;
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let hairline = oxideterm_gpui_ui::hairline_divider_color(&tokens, false);
        let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
        let radius = if modern {
            tokens.radii.modern_menu()
        } else {
            tokens.radii.md
        };

        let mut list = material_surface(&tokens, div(), MaterialRole::Popover)
            .min_w(px(164.0))
            .max_w(px(260.0))
            .py(px(if modern { 4.0 } else { 2.0 }))
            .rounded(px(radius))
            .when(modern, |el| el.clip_rounded())
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
            } else {
                rgb(tokens.ui.border)
            })
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for (index, item) in menu.items.iter().enumerate() {
            if item.divider {
                list = list.child(div().my(px(3.0)).h(px(1.0)).w_full().bg(hairline));
                continue;
            }
            let is_danger =
                item.tone.as_deref() == Some("danger") || item.tone.as_deref() == Some("error");
            let text_color = if item.disabled {
                rgba((tokens.ui.text_muted << 8) | 0x77)
            } else if is_danger {
                rgb(tokens.ui.error)
            } else {
                rgb(tokens.ui.text)
            };
            let item_hover = if is_danger {
                rgba((tokens.ui.error << 8) | 0x1a)
            } else {
                hover_bg
            };
            let ctx = menu.context.clone();
            let event_name = menu.event_name;
            let item_id = item.id.clone();
            let row_key = menu.row_key.clone();
            let icon = item.icon.as_deref().map(LucideIcon::from_plugin_name);
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "plugin-menu-item-{}-{index}",
                        menu.control_key
                    )))
                    .mx(px(4.0))
                    .px(px(8.0))
                    .h(px(26.0))
                    .rounded(px(tokens.radii.sm))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(text_color)
                    .when(!item.disabled, |row| {
                        row.cursor_pointer()
                            .hover(move |style| style.bg(item_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.update_plugin_ui_state(cx, |ui| {
                                        ui.close_menu_overlay();
                                    });
                                    let payload = match &row_key {
                                        Some(rk) => json!({ "itemId": item_id, "rowKey": rk }),
                                        None => json!({ "itemId": item_id }),
                                    };
                                    this.host.dispatch(ctx.clone(), event_name, payload, cx);
                                    this.host.refresh(cx);
                                    cx.stop_propagation();
                                }),
                            )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .when_some(icon, |row, icon| {
                                row.child(
                                    svg()
                                        .path(icon.path())
                                        .size(px(13.0))
                                        .flex_none()
                                        .text_color(if is_danger {
                                            rgb(tokens.ui.error)
                                        } else {
                                            rgb(tokens.ui.text_muted)
                                        }),
                                )
                            })
                            .child(div().min_w_0().truncate().child(item.label.clone())),
                    )
                    .when_some(item.shortcut.clone(), |row, shortcut| {
                        row.child(
                            div()
                                .flex_none()
                                .font_family(self.mono_font.clone())
                                .text_size(px(10.5))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(shortcut),
                        )
                    }),
            );
        }

        Some(
            deferred(
                div()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.update_plugin_ui_state(cx, |ui| {
                                ui.close_menu_overlay();
                            });
                            this.host.refresh(cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        anchored()
                            .position(menu.position)
                            .snap_to_window_with_margin(px(8.0))
                            .child(list),
                    ),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }
}

pub(crate) fn chart_bounds(
    series: &[plugin_host::NativePluginDeclarativeUiChartSeries],
) -> (f64, f64) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for s in series {
        for &v in &s.values {
            if v.is_finite() {
                min = min.min(v);
                max = max.max(v);
            }
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return (0.0, 1.0);
    }
    if (max - min).abs() < f64::EPSILON {
        (min.min(0.0), max.max(min + 1.0))
    } else {
        (min, max)
    }
}

fn format_chart_value(value: f64, unit: &str) -> String {
    let formatted = if value.fract().abs() < 0.005 {
        format!("{value:.0}")
    } else if value.abs() >= 100.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    };
    if unit.is_empty() {
        formatted
    } else {
        format!("{formatted}{unit}")
    }
}
