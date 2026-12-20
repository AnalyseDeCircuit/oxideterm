//! Localized SSH failure cards. Only the host can launch or edit a connection.
use crate::{
    ConnectionFormState, NewConnectionField, SshAuthTab, form_state::ConnectionFormDrawer,
};
use gpui::{AnyElement, App, MouseButton, Window, div, prelude::*, px, rgb, rgba, svg};
use oxideterm_gpui_ui::button::{ButtonOptions, ButtonSize, ButtonVariant, button_with};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_i18n::I18n;
use oxideterm_ssh::{SshFailureDiagnostic, SshFailureKind};
use oxideterm_theme::ThemeTokens;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Repair {
    Edit,
    EditHop(usize),
    Key,
    Algorithms,
    Interactive,
    Retry,
}

impl ConnectionFormState {
    pub fn focus_ssh_repair(&mut self, repair: Repair) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        match repair {
            Repair::Key => {
                form.select_login_credential(None);
                form.auth_tab = SshAuthTab::SshKey;
                form.active_drawer = None;
                form.focused_field = NewConnectionField::KeyPath;
                form.field_focused = true;
                form.selected_field = None;
            }
            Repair::Algorithms => form.active_drawer = Some(ConnectionFormDrawer::SshAlgorithms),
            Repair::EditHop(index) => {
                form.active_drawer = Some(ConnectionFormDrawer::Route);
                form.proxy_chain_expanded = true;
                self.edit_proxy_hop(index, false);
            }
            _ => {}
        }
    }
}

pub fn summary(i18n: &I18n, failure: &SshFailureDiagnostic) -> String {
    use SshFailureKind::*;
    let key = match failure.kind {
        Dns => "connections.trace.failure.dns",
        Refused => "connections.trace.failure.refused",
        Unreachable => "connections.trace.failure.unreachable",
        Timeout => "connections.trace.failure.timeout",
        Reset => "connections.trace.failure.reset",
        Algorithm => "connections.trace.failure.algorithm",
        HostKeyChanged => "connections.trace.failure.changed",
        HostKey => "connections.trace.failure.host_key",
        PasswordRejected => "connections.trace.failure.password",
        PublicKeyRejected => "connections.trace.failure.public_key",
        InteractiveRejected => "connections.trace.failure.interactive",
        AuthRejected => "connections.trace.failure.auth",
        MethodUnavailable if failure.public_key_only() => "connections.trace.failure.key_only",
        MethodUnavailable => "connections.trace.failure.unavailable",
        AdditionalAuth => "connections.trace.failure.additional",
        KeyUnavailable => "connections.trace.failure.key_missing",
        KeyPassphrase => "connections.trace.failure.passphrase",
        AgentUnavailable => "connections.trace.failure.agent",
        Pty => "connections.trace.failure.pty",
        Shell => "connections.trace.failure.shell",
        Unknown => "connections.trace.failure.unknown",
    };
    i18n.t(key)
}

#[derive(Clone, Copy)]
pub enum CardAction {
    Toggle,
    Copy,
    Repair(Repair),
}

pub struct FailureCard {
    pub summary: String,
    pub repairs: Vec<Repair>,
    pub details: Option<AnyElement>,
    pub copied: bool,
}

impl FailureCard {
    pub fn render(
        self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        dispatch: impl Fn(CardAction, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let theme = tokens.ui;
        let repair_button = |label: String, action, variant| {
            let dispatch = dispatch.clone();
            button_with(
                tokens,
                label,
                ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    ..Default::default()
                },
            )
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                dispatch(action, window, cx);
            })
        };
        let footer_control =
            |icon: LucideIcon, icon_color: u32, text_color: u32, label: String, action| {
                let dispatch = dispatch.clone();
                div()
                    .h(px(22.0))
                    .px(px(6.0))
                    .rounded(px(tokens.radii.sm))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .line_height(px(15.0))
                    .text_color(rgb(text_color))
                    .hover(|control| {
                        control
                            .bg(rgba((theme.bg_hover << 8) | 0xb3))
                            .text_color(rgb(theme.text))
                    })
                    .child(
                        svg()
                            .path(icon.path())
                            .size(px(12.0))
                            .text_color(rgb(icon_color)),
                    )
                    .child(label)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        dispatch(action, window, cx);
                    })
            };
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(tokens.spacing.icon_gap))
        };
        let show_details = self.details.is_some();
        div()
            .w_full()
            .pt(px(8.0))
            .border_t_1()
            .border_color(rgba((theme.border << 8) | 0x45))
            .flex()
            .flex_col()
            .gap(px(tokens.spacing.two))
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(18.0))
                    .text_color(rgb(theme.text))
                    .whitespace_normal()
                    .child(self.summary),
            )
            .when(!self.repairs.is_empty(), |body| {
                body.child(row().children(self.repairs.into_iter().enumerate().map(
                    |(index, repair)| {
                        let label = match repair {
                            Repair::Edit => i18n.t("connections.trace.failure.edit"),
                            Repair::EditHop(hop) => i18n
                                .t("connections.trace.failure.edit_hop")
                                .replace("{{hop}}", &(hop + 1).to_string()),
                            Repair::Key => i18n.t("connections.trace.failure.choose_key"),
                            Repair::Algorithms => i18n.t("connections.trace.failure.algorithms"),
                            Repair::Interactive => {
                                i18n.t("connections.trace.failure.try_interactive")
                            }
                            Repair::Retry => i18n.t("common.actions.retry"),
                        };
                        let variant = if index == 0 {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        };
                        repair_button(label, CardAction::Repair(repair), variant)
                    },
                )))
            })
            .when_some(self.details, |body, details| body.child(details))
            .child(
                div()
                    .w_full()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(rgba((theme.border << 8) | 0x30))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        footer_control(
                            if show_details {
                                LucideIcon::ChevronDown
                            } else {
                                LucideIcon::ChevronRight
                            },
                            theme.text_muted,
                            theme.text_muted,
                            i18n.t(if show_details {
                                "connections.trace.failure.collapse"
                            } else {
                                "connections.trace.failure.details"
                            }),
                            CardAction::Toggle,
                        )
                        .debug_selector(|| "ssh-diagnostic-details".into()),
                    )
                    .child(
                        footer_control(
                            if self.copied {
                                LucideIcon::Check
                            } else {
                                LucideIcon::Copy
                            },
                            if self.copied {
                                theme.success
                            } else {
                                theme.text_muted
                            },
                            if self.copied {
                                theme.success
                            } else {
                                theme.text_muted
                            },
                            i18n.t(if self.copied {
                                "connections.trace.failure.copied"
                            } else {
                                "connections.trace.failure.copy"
                            }),
                            CardAction::Copy,
                        )
                        .debug_selector(|| "ssh-diagnostic-copy".into()),
                    ),
            )
            .into_any_element()
    }
}
