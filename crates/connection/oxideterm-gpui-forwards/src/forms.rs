use gpui::Window;
use gpui::prelude::*;
use oxideterm_gpui_ui::scroll::ScrollableElement;

use super::helpers::{
    ForwardButtonVariant, forward_type_label, forwards_palette_alpha, forwards_theme_border,
    forwards_theme_border_half, forwards_theme_panel_bg, forwards_theme_sunken_bg,
    forwards_theme_with_alpha,
};
use super::{
    AnyElement, ConfirmDialogVariant, ConfirmDialogView, Context, FORWARDS_TW_ALPHA_30,
    FORWARDS_TW_ALPHA_50, ForwardInput, ForwardType, ForwardingRuntimeOperation, ForwardsView,
    LucideIcon, MouseButton, NodeId, TW_BLACK, TabId, TextInputView, confirm_dialog, div, px, rgb,
};

impl ForwardsView {
    pub(super) fn render_forward_create_form(
        &self,
        node_id: NodeId,
        tab_id: TabId,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let can_save = self.frame().can_save;
        let save_node_id = node_id.clone();
        let (form_visible, forward_type, error, pending) = {
            let forwarding_view = &self.state.read(cx).view;
            (
                forwarding_view.new_form_presence.phase()
                    == oxideterm_gpui_ui::motion::ExitPhase::Visible,
                forwarding_view.forward_type,
                forwarding_view.error.clone(),
                forwarding_view.pending,
            )
        };
        let modern = self.tokens.is_modern_shell();
        let form = div()
            .relative()
            .rounded(px(if modern {
                self.tokens.radii.lg.max(14.0)
            } else {
                self.tokens.radii.xs
            }))
            .when(modern, |form| form.clip_rounded())
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                forwards_theme_border(theme.border, has_background)
            })
            .bg(if modern && !has_background {
                rgb(theme.bg_card)
            } else {
                forwards_theme_with_alpha(theme.bg_panel, FORWARDS_TW_ALPHA_30)
            })
            .when(modern && !has_background, |form| {
                form.shadow(oxideterm_gpui_ui::modern_pill_shadow(&self.tokens))
            })
            .p_4()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(
                                self.render_forward_ui_text(self.i18n.t("forwards.form.new_title")),
                            ),
                    )
                    .child(
                        self.render_forward_button(
                            self.i18n.t("forwards.form.cancel"),
                            None,
                            ForwardButtonVariant::Ghost,
                            true,
                            has_background,
                            cx.listener(|this, _event, _window, cx| {
                                this.begin_forward_create_form_exit(cx);
                                this.state
                                    .update(cx, |forwarding, _cx| forwarding.clear_error());
                                cx.stop_propagation();
                            }),
                        )
                        .h(px(32.0))
                        .px_3()
                        .text_size(px(self.tokens.metrics.ui_text_xs)),
                    ),
            )
            .child(self.render_forward_type_picker(has_background, cx))
            .child(self.render_forward_address_form(false, has_background, cx))
            .when(
                self.preview_focus.is_none() && forward_type != ForwardType::Dynamic,
                |form| form.child(self.render_forward_skip_health_check(has_background, cx)),
            )
            .when_some(error.as_ref(), |form, error| {
                form.child(self.render_forwards_error(error))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .justify_end()
                    .when(can_save, |actions| {
                        actions.child(self.render_forward_button(
                            self.i18n.t("ssh.form.save"),
                            None,
                            ForwardButtonVariant::Secondary,
                            !pending,
                            has_background,
                            cx.listener(move |this, _, _, cx| {
                                this.submit_forward_create(tab_id, save_node_id.clone(), false, cx);
                                cx.stop_propagation();
                            }),
                        ))
                    })
                    .when(self.preview_focus.is_none(), |actions| {
                        actions.child(self.render_forward_button(
                            if pending {
                                self.i18n.t("forwards.form.creating")
                            } else if can_save {
                                self.i18n.t("forwards.form.save_and_start")
                            } else {
                                self.i18n.t("forwards.form.create_forward")
                            },
                            None,
                            ForwardButtonVariant::Primary,
                            !pending,
                            has_background,
                            cx.listener(move |this, _event, _window, cx| {
                                this.submit_forward_create(tab_id, node_id.clone(), true, cx);
                                cx.stop_propagation();
                            }),
                        ))
                    }),
            )
            .when(!form_visible, |form| {
                form.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        }),
                )
            });

        oxideterm_gpui_ui::motion::form_transition(
            &self.tokens,
            "forward-create-form-enter",
            form,
            form_visible,
        )
    }

    pub(super) fn render_forward_edit_modal(
        &self,
        node_id: NodeId,
        tab_id: TabId,
        has_background: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (editing, form_visible, error, pending) = {
            let forwarding_view = &self.state.read(cx).view;
            (
                forwarding_view.editing_forward.clone(),
                forwarding_view.edit_form_presence.phase()
                    == oxideterm_gpui_ui::motion::ExitPhase::Visible,
                forwarding_view.error.clone(),
                forwarding_view.pending,
            )
        };
        let Some(editing) = editing else {
            return div().into_any_element();
        };

        let modern = self.tokens.is_modern_shell();
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(forwards_palette_alpha(TW_BLACK, FORWARDS_TW_ALPHA_50))
            .child(oxideterm_gpui_ui::motion::form_transition(
                &self.tokens,
                "forward-edit-form-enter",
                div()
                    .w(px(
                        (f32::from(window.viewport_size().width) - 32.0).clamp(0.0, 560.0)
                    ))
                    .max_h(px(
                        (f32::from(window.viewport_size().height) - 32.0).max(0.0)
                    ))
                    .overflow_hidden()
                    .rounded(px(if modern {
                        self.tokens.radii.lg.max(16.0)
                    } else {
                        self.tokens.radii.lg
                    }))
                    .when(modern, |modal| modal.clip_rounded())
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::modern_popover_border_color(&self.tokens)
                    } else {
                        forwards_theme_border(theme.border, has_background)
                    })
                    .bg(if modern {
                        rgb(theme.bg_elevated)
                    } else {
                        forwards_theme_panel_bg(theme.bg_panel, has_background)
                    })
                    .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                        &self.tokens,
                    ))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w_full()
                            .max_h(px(
                                (f32::from(window.viewport_size().height) - 34.0).max(0.0)
                            ))
                            .p(px(24.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(self.tokens.metrics.ui_text_sm))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text_heading))
                                            .child(self.render_forward_ui_text(
                                                self.i18n.t("forwards.form.edit_title"),
                                            )),
                                    )
                                    .child(self.render_forward_icon_button(
                                        "forward-edit-close",
                                        LucideIcon::X,
                                        theme.text_muted,
                                        self.i18n.t("sftp.preview.close"),
                                        None,
                                        has_background,
                                        |this, _event, _window, cx| {
                                            this.begin_forward_edit_form_exit(cx);
                                            cx.stop_propagation();
                                        },
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!("{}:", self.i18n.t("forwards.form.type")))
                                    .child(forward_type_label(editing.clone(), &self.i18n))
                                    .child("|")
                                    .child("ID:")
                                    .child(div().font_family(self.forward_mono_font()).child(
                                        format!(
                                            "{}...",
                                            editing.id.chars().take(8).collect::<String>()
                                        ),
                                    )),
                            )
                            .child(self.render_forward_address_form(true, has_background, cx))
                            .when_some(error.as_ref(), |modal, error| {
                                modal.child(self.render_forwards_error(error))
                            })
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(self.render_forward_button(
                                        self.i18n.t("forwards.form.cancel"),
                                        None,
                                        ForwardButtonVariant::Ghost,
                                        true,
                                        has_background,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.begin_forward_edit_form_exit(cx);
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(self.render_forward_button(
                                        self.i18n.t("forwards.form.save_changes"),
                                        None,
                                        ForwardButtonVariant::Primary,
                                        !pending,
                                        has_background,
                                        cx.listener(move |this, _event, _window, cx| {
                                            this.submit_forward_edit(tab_id, node_id.clone(), cx);
                                            cx.stop_propagation();
                                        }),
                                    )),
                            )
                            .overflow_y_scrollbar()
                            .id("forward-edit-scroll")
                            .debug_selector(|| "forward-edit-scroll".into())
                            .stop_scroll_propagation(),
                    ),
                form_visible,
            ))
            .when(!form_visible, |backdrop| {
                backdrop.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        }),
                )
            })
            .into_any_element()
    }

    pub(super) fn begin_forward_create_form_exit(&mut self, cx: &mut Context<Self>) -> bool {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        self.state.update(cx, |forwarding, cx| {
            forwarding.begin_create_form_exit(delay, cx)
        })
    }

    pub(super) fn begin_forward_edit_form_exit(&mut self, cx: &mut Context<Self>) -> bool {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        self.state.update(cx, |forwarding, cx| {
            forwarding.begin_edit_form_exit(delay, cx)
        })
    }

    pub(super) fn render_forward_delete_confirm(
        &self,
        node_id: NodeId,
        tab_id: TabId,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(rule) = self.state.read(cx).view.pending_delete_forward.as_ref() else {
            return div().into_any_element();
        };
        let forward_id = rule.id.clone();
        let confirm_id = forward_id;
        confirm_dialog(
            &self.tokens,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: self
                    .render_forward_ui_text(self.i18n.t("forwards.actions.confirm_delete_title"))
                    .into_any_element(),
                description: Some(
                    self.render_forward_ui_text(
                        self.i18n.t("forwards.actions.confirm_delete_desc"),
                    )
                    .into_any_element(),
                ),
                cancel_label: self
                    .render_forward_ui_text(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: self
                    .render_forward_ui_text(self.i18n.t("common.actions.confirm"))
                    .into_any_element(),
            },
            cx.listener(|this, _event, _window, cx| {
                this.state.update(cx, |forwarding, cx| {
                    forwarding.clear_pending_delete();
                    cx.notify();
                });
                cx.stop_propagation();
            }),
            cx.listener(move |this, _event, _window, cx| {
                this.state.update(cx, |forwarding, cx| {
                    forwarding.clear_pending_delete();
                    cx.notify();
                });
                this.start_forward_operation(
                    tab_id,
                    node_id.clone(),
                    "forwards.messages.deleted",
                    true,
                    ForwardingRuntimeOperation::Delete {
                        forward_id: confirm_id.clone(),
                    },
                    cx,
                );
                cx.stop_propagation();
            }),
        )
    }

    fn render_forward_type_picker(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap(px(16.0))
            .child(self.render_forward_type_choice(
                ForwardType::Local,
                "forwards.form.type_local",
                has_background,
                cx,
            ))
            .child(self.render_forward_type_choice(
                ForwardType::Remote,
                "forwards.form.type_remote",
                has_background,
                cx,
            ))
            .child(self.render_forward_type_choice(
                ForwardType::Dynamic,
                "forwards.form.type_dynamic",
                has_background,
                cx,
            ))
            .into_any_element()
    }

    fn render_forward_type_choice(
        &self,
        forward_type: ForwardType,
        label_key: &'static str,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let selected = self.state.read(cx).view.forward_type == forward_type;
        let label = self.i18n.t(label_key);
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(theme.text))
            .child(oxideterm_gpui_ui::radio_group::radio_group_item(
                &self.tokens,
                selected,
                false,
            ))
            .child(self.render_forward_ui_text(label))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.state.update(cx, |forwarding, _cx| {
                        forwarding.select_forward_type(forward_type);
                    });
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    fn render_forward_skip_health_check(
        &self,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checked = self.state.read(cx).view.skip_health_check;
        div()
            .px_2()
            .child(
                oxideterm_gpui_ui::checkbox::checkbox(
                    &self.tokens,
                    "forward-skip-health-check",
                    self.i18n.t("forwards.form.skip_check"),
                    checked,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.state.update(cx, |forwarding, _cx| {
                            forwarding.toggle_skip_health_check();
                        });
                        cx.notify();
                        cx.stop_propagation();
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_forward_address_form(
        &self,
        editing: bool,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let forwarding_view = &self.state.read(cx).view;
        let forward_type = if editing {
            forwarding_view
                .editing_forward
                .as_ref()
                .map(|rule| rule.forward_type)
                .unwrap_or(ForwardType::Local)
        } else {
            forwarding_view.forward_type
        };

        let modern = self.tokens.is_modern_shell();
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(px(16.0))
            .p_4()
            .rounded(px(if modern {
                self.tokens.radii.lg.max(12.0)
            } else {
                self.tokens.radii.xs
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                forwards_theme_border_half(theme.border, has_background)
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
            } else {
                forwards_theme_sunken_bg(theme.bg_sunken, has_background)
            })
            .child(self.render_forward_address_side(
                if forward_type == ForwardType::Remote {
                    self.i18n.t("forwards.form.remote_server")
                } else {
                    self.i18n.t("forwards.form.local_client")
                },
                if editing {
                    ForwardInput::EditBindAddress
                } else {
                    ForwardInput::CreateBindAddress
                },
                if editing {
                    ForwardInput::EditBindPort
                } else {
                    ForwardInput::CreateBindPort
                },
                cx,
            ))
            .child(if forward_type == ForwardType::Dynamic {
                div()
                    .flex_1()
                    .flex_basis(px(240.0))
                    .min_w_0()
                    .pt(px(22.0))
                    .text_center()
                    .italic()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(theme.text_muted))
                    .child(self.render_forward_ui_text(self.i18n.t("forwards.form.socks5_mode")))
                    .into_any_element()
            } else {
                self.render_forward_address_side(
                    if forward_type == ForwardType::Remote {
                        self.i18n.t("forwards.form.local_client")
                    } else {
                        self.i18n.t("forwards.form.remote_server")
                    },
                    if editing {
                        ForwardInput::EditTargetHost
                    } else {
                        ForwardInput::CreateTargetHost
                    },
                    if editing {
                        ForwardInput::EditTargetPort
                    } else {
                        ForwardInput::CreateTargetPort
                    },
                    cx,
                )
            })
            .into_any_element()
    }

    fn render_forward_address_side(
        &self,
        label: String,
        host_input: ForwardInput,
        port_input: ForwardInput,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex_1()
            .flex_basis(px(240.0))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.render_forward_ui_text(label)),
            )
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.render_forward_text_input(
                                host_input,
                                self.i18n.t("forwards.form.host_placeholder"),
                                true,
                                cx,
                            )),
                    )
                    .child(div().w(px(80.0)).flex_shrink_0().child(
                        self.render_forward_text_input(
                            port_input,
                            self.i18n.t("forwards.form.port_placeholder"),
                            true,
                            cx,
                        ),
                    )),
            )
            .into_any_element()
    }

    fn render_forward_text_input(
        &self,
        input: ForwardInput,
        placeholder: String,
        fill: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use oxideterm_gpui_ui::text_input::{text_input_anchor_probe, text_input_with_viewport};
        let state = self.state.read(cx);
        if let Some(focus) = &self.preview_focus {
            return crate::view::PreviewField::new(self, focus.clone(), input, placeholder, cx)
                .into_any_element();
        }
        let Some(frame) = (self.bindings.ime)(input, cx) else {
            return div().into_any_element();
        };
        let text = text_input_with_viewport(
            &self.tokens,
            TextInputView {
                value: state.input_value(input),
                placeholder,
                focused: state.focused_input() == Some(input),
                caret_visible: frame.caret_visible,
                secret: false,
                selected_all: false,
                selected_range: frame.selection,
                marked_text: frame.composition.as_deref(),
            },
            &frame.viewport,
            frame.active_offset,
        );
        text_input_anchor_probe(
            frame.anchor,
            div()
                .when(fill, |wrapper| wrapper.w_full())
                .font_family(self.forward_mono_font())
                .cursor(gpui::CursorStyle::IBeam)
                .child(text)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.request(
                            crate::ForwardsRequest::FocusInput(input, event.clone()),
                            Some(window),
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(cx.listener(
                    move |this, event: &gpui::MouseMoveEvent, window, cx| {
                        this.request(
                            crate::ForwardsRequest::DragInput(event.clone()),
                            Some(window),
                            cx,
                        );
                    },
                )),
            move |anchor, _, _| (frame.place_anchor)(anchor),
        )
        .into_any_element()
    }
}
