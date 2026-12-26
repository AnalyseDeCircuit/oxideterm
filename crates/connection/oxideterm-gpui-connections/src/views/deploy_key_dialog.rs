// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{
    AnyElement, Context, MouseButton, Render, Window, div, prelude::*, px, relative, rgb, rgba,
};
use oxideterm_connections::{ManagedSshKeyInfo, SshKeyGenerationAlgorithm};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions, icon_button, toolbar_button,
    },
    icons::LucideIcon,
    modal::{
        dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title,
        dismissible_dialog_backdrop, overlay_content_boundary,
    },
};
use oxideterm_i18n::I18n;
use oxideterm_ssh::{AuthorizedKeyDeployResult, AuthorizedKeyDeployStatus, NodeId};
use oxideterm_theme::ThemeTokens;

use super::{
    ConnectionsEnvironment, ConnectionsEnvironmentSource,
    desktop::{ConnectionsDispatch, ConnectionsWindowRequest},
};

pub struct DeployPublicKeyDialogTarget {
    pub node_id: NodeId,
    pub node_label: String,
    pub saved_connection_id: Option<String>,
    pub saved_connection_managed_key_id: Option<String>,
    pub keys: Vec<ManagedSshKeyInfo>,
}

/// Self-contained modal for deploying a managed SSH public key to a connected node.
pub struct DeployPublicKeyDialog {
    open: bool,
    node_id: Option<NodeId>,
    node_label: String,
    saved_connection_id: Option<String>,
    saved_connection_managed_key_id: Option<String>,
    keys: Vec<ManagedSshKeyInfo>,
    selected_key_id: Option<String>,
    generate_open: bool,
    generate_algorithm: SshKeyGenerationAlgorithm,
    generating: bool,
    deploying: bool,
    deploy_result: Option<Result<AuthorizedKeyDeployResult, String>>,
    switched_to_key_id: Option<String>,
    switch_error: Option<String>,
    copied_key_id: Option<String>,
    tokens: ThemeTokens,
    i18n: I18n,
    theme: ConnectionsEnvironmentSource,
    dispatch: ConnectionsDispatch,
}

impl DeployPublicKeyDialog {
    pub(super) fn new(
        environment: &ConnectionsEnvironment,
        theme: ConnectionsEnvironmentSource,
        dispatch: ConnectionsDispatch,
    ) -> Self {
        Self {
            open: false,
            node_id: None,
            node_label: String::new(),
            saved_connection_id: None,
            saved_connection_managed_key_id: None,
            keys: Vec::new(),
            selected_key_id: None,
            generate_open: false,
            generate_algorithm: SshKeyGenerationAlgorithm::Ed25519,
            generating: false,
            deploying: false,
            deploy_result: None,
            switched_to_key_id: None,
            switch_error: None,
            copied_key_id: None,
            tokens: environment.tokens,
            i18n: environment.i18n.clone(),
            theme,
            dispatch,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, target: DeployPublicKeyDialogTarget, cx: &mut Context<Self>) {
        self.open = true;
        self.node_id = Some(target.node_id);
        self.node_label = target.node_label;
        self.saved_connection_id = target.saved_connection_id;
        self.saved_connection_managed_key_id = target.saved_connection_managed_key_id;
        self.selected_key_id = target.keys.first().map(|key| key.id.clone());
        self.generate_open = target.keys.is_empty();
        self.keys = target.keys;
        self.generate_algorithm = SshKeyGenerationAlgorithm::Ed25519;
        self.generating = false;
        self.deploying = false;
        self.deploy_result = None;
        self.switched_to_key_id = None;
        self.switch_error = None;
        self.copied_key_id = None;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.deploying = false;
        self.generating = false;
        self.generate_open = false;
        self.deploy_result = None;
        self.switched_to_key_id = None;
        self.switch_error = None;
        self.copied_key_id = None;
        cx.notify();
    }

    pub fn finish_generate(
        &mut self,
        result: Result<(Vec<ManagedSshKeyInfo>, String), String>,
        cx: &mut Context<Self>,
    ) {
        self.generating = false;
        match result {
            Ok((keys, new_key_id)) => {
                self.keys = keys;
                self.selected_key_id = Some(new_key_id);
                self.generate_open = false;
                self.deploy_result = None;
                self.switch_error = None;
            }
            Err(error) => {
                self.deploy_result = Some(Err(error));
            }
        }
        cx.notify();
    }

    pub fn finish_deploy(
        &mut self,
        node_id: &NodeId,
        result: Result<AuthorizedKeyDeployResult, String>,
        cx: &mut Context<Self>,
    ) {
        if self.node_id.as_ref() != Some(node_id) {
            return;
        }
        self.deploying = false;
        self.deploy_result = Some(result);
        self.switch_error = None;
        cx.notify();
    }

    pub fn finish_switch_auth(
        &mut self,
        key_id: String,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.saved_connection_managed_key_id = Some(key_id.clone());
                self.switched_to_key_id = Some(key_id);
                self.switch_error = None;
            }
            Err(error) => {
                self.switch_error = Some(error);
            }
        }
        cx.notify();
    }

    fn selected_key(&self) -> Option<&ManagedSshKeyInfo> {
        let selected_id = self.selected_key_id.as_deref()?;
        self.keys.iter().find(|key| key.id == selected_id)
    }

    fn render_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
        gpui::svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    fn render_result_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let result = self.deploy_result.as_ref()?;
        let theme = self.tokens.ui;
        match result {
            Ok(outcome) => {
                let (tint, icon, headline) = match outcome.status {
                    AuthorizedKeyDeployStatus::Deployed => (
                        theme.success,
                        LucideIcon::CheckCircle,
                        self.i18n.t("modals.deploy_key.deployed"),
                    ),
                    AuthorizedKeyDeployStatus::AlreadyPresent => (
                        theme.info,
                        LucideIcon::Info,
                        self.i18n.t("modals.deploy_key.already_present"),
                    ),
                };
                let mut detail_text = self
                    .i18n
                    .t("modals.deploy_key.remote_path")
                    .replace("{{path}}", &outcome.remote_path);
                if outcome.permissions_applied {
                    detail_text.push_str(" · 0700 / 0600");
                }
                let mut banner = div()
                    .w_full()
                    .pl(px(12.0))
                    .py(px(4.0))
                    .border_l_2()
                    .border_color(rgb(tint))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Self::render_icon(icon, 14.0, rgb(tint)))
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text))
                                    .child(headline),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(detail_text),
                    );

                if outcome.windows_admin_caveat {
                    banner = banner.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(6.0))
                            .child(div().mt(px(2.0)).flex_none().child(Self::render_icon(
                                LucideIcon::AlertTriangle,
                                13.0,
                                rgb(theme.warning),
                            )))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .line_height(px(17.0))
                                    .text_color(rgb(theme.warning))
                                    .child(self.i18n.t("modals.deploy_key.windows_admin_caveat")),
                            ),
                    );
                }

                if let (Some(conn_id), Some(selected_key_id)) = (
                    self.saved_connection_id.clone(),
                    self.selected_key_id.clone(),
                ) {
                    if self.switched_to_key_id.as_deref() == Some(selected_key_id.as_str()) {
                        banner = banner.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.success))
                                .child(Self::render_icon(
                                    LucideIcon::ShieldCheck,
                                    13.0,
                                    rgb(theme.success),
                                ))
                                .child(self.i18n.t("modals.deploy_key.switched_auth")),
                        );
                    } else if self.saved_connection_managed_key_id.as_deref()
                        != Some(selected_key_id.as_str())
                    {
                        let dispatch = self.dispatch.clone();
                        banner = banner.child(
                            div()
                                .pt(px(2.0))
                                .flex()
                                .items_center()
                                .child(
                                    toolbar_button(
                                        &self.tokens,
                                        self.i18n.t("modals.deploy_key.switch_auth"),
                                        Some(Self::render_icon(
                                            LucideIcon::ShieldCheck,
                                            13.0,
                                            rgb(theme.accent),
                                        )),
                                        ToolbarButtonOptions {
                                            button: ButtonOptions {
                                                variant: ButtonVariant::Outline,
                                                size: ButtonSize::Sm,
                                                radius: ButtonRadius::Md,
                                                disabled: false,
                                            },
                                            text_color: Some(rgb(theme.accent)),
                                            border: Some(rgba((theme.accent << 8) | 0x66)),
                                            ..ToolbarButtonOptions::default()
                                        },
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_this, _, window, cx| {
                                            dispatch(
                                                ConnectionsWindowRequest::SwitchSavedConnectionToManagedKey {
                                                    connection_id: conn_id.clone(),
                                                    key_id: selected_key_id.clone(),
                                                },
                                                Some(window),
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }),
                                    ),
                                ),
                        );
                    }
                }

                if let Some(error) = &self.switch_error {
                    banner = banner.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.error))
                            .child(error.clone()),
                    );
                }

                Some(banner.into_any_element())
            }
            Err(error) => Some(
                div()
                    .w_full()
                    .pl(px(12.0))
                    .py(px(4.0))
                    .border_l_2()
                    .border_color(rgb(theme.error))
                    .flex()
                    .items_start()
                    .gap(px(6.0))
                    .child(div().mt(px(2.0)).flex_none().child(Self::render_icon(
                        LucideIcon::AlertCircle,
                        14.0,
                        rgb(theme.error),
                    )))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(17.0))
                            .text_color(rgb(theme.error))
                            .child(error.clone()),
                    )
                    .into_any_element(),
            ),
        }
    }
}

impl Render for DeployPublicKeyDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        if let Some(env) = (self.theme)(cx) {
            self.tokens = env.tokens;
            self.i18n = env.i18n;
        }
        let theme = self.tokens.ui;
        let busy = self.deploying || self.generating;
        let can_deploy = !busy && self.selected_key().is_some() && self.node_id.is_some();

        let backdrop = dismissible_dialog_backdrop().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if !this.deploying && !this.generating {
                    this.close(cx);
                }
                cx.stop_propagation();
            }),
        );

        let mut key_section = div().w_full().flex().flex_col().gap(px(10.0)).child(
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
                        .text_color(rgb(theme.text))
                        .child(self.i18n.t("modals.deploy_key.select_key")),
                )
                .child(
                    toolbar_button(
                        &self.tokens,
                        self.i18n.t("modals.deploy_key.generate_inline"),
                        Some(Self::render_icon(
                            LucideIcon::KeyRound,
                            13.0,
                            rgb(if self.generate_open {
                                theme.accent
                            } else {
                                theme.text
                            }),
                        )),
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: busy,
                            },
                            height: Some(26.0),
                            padding_x: Some(10.0),
                            font_size: Some(self.tokens.metrics.ui_text_xs),
                            ..ToolbarButtonOptions::default()
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if !this.deploying && !this.generating {
                                this.generate_open = !this.generate_open;
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    ),
                ),
        );

        if self.generate_open {
            let mut gen_bar = div()
                .w_full()
                .pl(px(10.0))
                .border_l_2()
                .border_color(rgba((theme.accent << 8) | 0x66))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0));
            for (alg, label) in [
                (SshKeyGenerationAlgorithm::Ed25519, "Ed25519"),
                (SshKeyGenerationAlgorithm::EcdsaP256, "ECDSA P-256"),
                (SshKeyGenerationAlgorithm::Rsa4096, "RSA 4096"),
            ] {
                let active = alg == self.generate_algorithm;
                gen_bar = gen_bar.child(
                    div()
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(self.tokens.radii.sm))
                        .border_1()
                        .border_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.border)
                        })
                        .bg(if active {
                            rgba((theme.accent << 8) | 0x1f)
                        } else {
                            rgb(theme.bg_panel)
                        })
                        .flex()
                        .items_center()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text_muted)
                        })
                        .when(!busy, |el| {
                            el.cursor_pointer().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.generate_algorithm = alg;
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                        })
                        .child(label),
                );
            }
            let dispatch = self.dispatch.clone();
            gen_bar = gen_bar.child(
                toolbar_button(
                    &self.tokens,
                    if self.generating {
                        self.i18n.t("modals.managed_key.generate.generating")
                    } else {
                        self.i18n.t("ssh.form.generate_key_confirm")
                    },
                    None,
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Default,
                            size: ButtonSize::Sm,
                            radius: ButtonRadius::Sm,
                            disabled: busy,
                        },
                        height: Some(26.0),
                        padding_x: Some(10.0),
                        font_size: Some(self.tokens.metrics.ui_text_xs),
                        ..ToolbarButtonOptions::default()
                    },
                )
                .ml_auto()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        if this.generating || this.deploying {
                            cx.stop_propagation();
                            return;
                        }
                        this.generating = true;
                        let algorithm = this.generate_algorithm;
                        dispatch(
                            ConnectionsWindowRequest::GenerateKeyForDeploy { algorithm },
                            Some(window),
                            cx,
                        );
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
            );
            key_section = key_section.child(gen_bar);
        }

        if self.keys.is_empty() {
            key_section = key_section.child(
                div()
                    .w_full()
                    .py(px(16.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("modals.deploy_key.empty_keys")),
            );
        } else {
            let mut list = div()
                .id("deploy-public-key-list")
                .w_full()
                .max_h(px(220.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.0));
            for key in self.keys.clone() {
                let selected = self.selected_key_id.as_deref() == Some(key.id.as_str());
                let copied = self.copied_key_id.as_deref() == Some(key.id.as_str());
                let key_id_select = key.id.clone();
                let key_id_copy = key.id.clone();
                let public_key = key.public_key.clone();
                list = list.child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(if selected {
                            rgb(theme.accent)
                        } else {
                            rgba((theme.border << 8) | 0x66)
                        })
                        .bg(if selected {
                            rgba((theme.accent << 8) | 0x14)
                        } else {
                            rgba((theme.bg_panel << 8) | 0x80)
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .when(!busy, |row| {
                            row.cursor_pointer()
                                .hover(|row| row.bg(rgb(theme.bg_hover)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.selected_key_id = Some(key_id_select.clone());
                                        this.deploy_result = None;
                                        this.switch_error = None;
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                )
                        })
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(Self::render_icon(
                                    if selected {
                                        LucideIcon::CheckCircle
                                    } else {
                                        LucideIcon::Circle
                                    },
                                    15.0,
                                    rgb(if selected {
                                        theme.accent
                                    } else {
                                        theme.text_muted
                                    }),
                                ))
                                .child(
                                    div()
                                        .min_w(px(0.0))
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(theme.text))
                                                .child(key.name),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                                .text_color(rgb(theme.text_muted))
                                                .child(key.fingerprint),
                                        ),
                                ),
                        )
                        .child(
                            icon_button(
                                &self.tokens,
                                Self::render_icon(
                                    if copied {
                                        LucideIcon::Check
                                    } else {
                                        LucideIcon::Copy
                                    },
                                    13.0,
                                    rgb(if copied {
                                        theme.success
                                    } else {
                                        theme.text_muted
                                    }),
                                ),
                                IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Sm),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        public_key.clone(),
                                    ));
                                    this.copied_key_id = Some(key_id_copy.clone());
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                        ),
                );
            }
            key_section = key_section.child(list);
        }

        let dispatch_deploy = self.dispatch.clone();
        let deploy_button = toolbar_button(
            &self.tokens,
            if self.deploying {
                self.i18n.t("modals.deploy_key.deploying")
            } else {
                self.i18n.t("modals.deploy_key.confirm")
            },
            Some(Self::render_icon(
                if self.deploying {
                    LucideIcon::LoaderCircle
                } else {
                    LucideIcon::Upload
                },
                14.0,
                rgb(theme.bg),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: !can_deploy,
                },
                ..ToolbarButtonOptions::default()
            },
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                if this.deploying || this.generating {
                    cx.stop_propagation();
                    return;
                }
                let (Some(node_id), Some(key)) =
                    (this.node_id.clone(), this.selected_key().cloned())
                else {
                    cx.stop_propagation();
                    return;
                };
                this.deploying = true;
                this.deploy_result = None;
                this.switch_error = None;
                dispatch_deploy(
                    ConnectionsWindowRequest::DeployPublicKey {
                        node_id,
                        key_id: key.id,
                        public_key: key.public_key,
                    },
                    Some(window),
                    cx,
                );
                cx.stop_propagation();
                cx.notify();
            }),
        );

        let close_button = toolbar_button(
            &self.tokens,
            self.i18n.t("settings_view.help.legal_notice_close"),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: busy,
                },
                ..ToolbarButtonOptions::default()
            },
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if !this.deploying && !this.generating {
                    this.close(cx);
                }
                cx.stop_propagation();
            }),
        );

        let modal = overlay_content_boundary(
            dialog_content(&self.tokens)
                .w(px(540.0))
                .max_w(relative(0.92))
                .flex()
                .flex_col()
                .child(
                    dialog_header(&self.tokens)
                        .child(dialog_title(
                            &self.tokens,
                            self.i18n.t("modals.deploy_key.title"),
                        ))
                        .child(dialog_description(&self.tokens, self.node_label.clone())),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(20.0))
                        .py(px(16.0))
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .child(key_section)
                        .children(self.render_result_banner(cx)),
                )
                .child(
                    dialog_footer(&self.tokens)
                        .child(close_button)
                        .child(deploy_button),
                ),
        );

        backdrop
            .child(oxideterm_gpui_ui::modal::dialog_enter(
                &self.tokens,
                "deploy-key-dialog",
                modal,
            ))
            .into_any_element()
    }
}
