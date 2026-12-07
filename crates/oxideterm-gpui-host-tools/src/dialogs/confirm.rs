use super::*;
use oxideterm_connection_monitor::container::ImageAction;
use oxideterm_gpui_ui::{
    confirm::confirm_dialog_with_focus_motion,
    motion::{MotionDuration, duration},
};

pub(super) enum ConfirmPortal {
    Process,
    Docker,
    RedisDelete,
    Service,
    Mux,
    Schedule,
}

pub(super) enum LogsPortal {
    Docker,
    Service,
    Schedule,
}

impl HostToolsDialogs {
    pub(super) fn render_existing_confirm(
        &self,
        portal: ConfirmPortal,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (tokens, i18n, focus) = (&self.tokens, &self.i18n, self.focus);
        let delay = duration(tokens, MotionDuration::Control);
        self.host_tools.update(cx, |host, cx| match portal {
            ConfirmPortal::Process => {
                host.render_host_process_confirm_dialog(tokens, i18n, focus, cx)
            }
            ConfirmPortal::Docker => {
                host.render_host_docker_confirm_dialog(tokens, i18n, focus, cx)
            }
            ConfirmPortal::RedisDelete => {
                host.render_host_redis_delete_dialog(tokens, i18n, focus, cx)
            }
            ConfirmPortal::Service => {
                host.render_host_service_confirm_dialog(tokens, i18n, focus, delay, cx)
            }
            ConfirmPortal::Mux => host.render_mux_confirm_view(tokens, i18n, focus, cx),
            ConfirmPortal::Schedule => {
                host.render_host_schedule_confirm_dialog(tokens, i18n, focus, delay, cx)
            }
        })
    }

    pub(super) fn render_logs_dialog(
        &self,
        portal: LogsPortal,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let host = self.host_tools.read(cx);
        let connection_id = match portal {
            LogsPortal::Docker => host.docker_logs_connection_id(),
            LogsPortal::Service => host.service_logs_connection_id(),
            LogsPortal::Schedule => host.schedule_logs_connection_id(),
        }?;
        let available = self.window.terminal_available(connection_id, cx);
        let (tokens, i18n, font) = (&self.tokens, &self.i18n, self.mono_font.clone());
        self.host_tools.update(cx, |host, cx| match portal {
            LogsPortal::Docker => {
                host.render_host_docker_logs_dialog(available, tokens, i18n, font, cx)
            }
            LogsPortal::Service => {
                host.render_host_service_logs_dialog(available, tokens, i18n, font, cx)
            }
            LogsPortal::Schedule => {
                host.render_host_schedule_logs_dialog(available, tokens, i18n, font, cx)
            }
        })
    }

    pub(super) fn render_container_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (request, phase) = self.host_tools.read(cx).container_confirm_view()?;
        // Both prune controls share an operation; the scope distinguishes dangling from unused images.
        let description_key = if matches!(
            request.kind,
            HostContainerConfirmKind::Image(ImageAction::Prune)
        ) && request.target_id == IMAGE_PRUNE_ALL_SCOPE
        {
            "sidebar.host_container.confirms.prune_all_images"
        } else {
            confirm_description_key(request.kind)
        };
        let view = ConfirmDialogView {
            variant: if kind_is_destructive(request.kind) {
                ConfirmDialogVariant::Danger
            } else {
                ConfirmDialogVariant::Default
            },
            title: div()
                .child(self.i18n.t("sidebar.host_container.confirm.title"))
                .into_any_element(),
            description: Some(
                div()
                    .child(
                        self.i18n
                            .t(description_key)
                            .replace("{{name}}", &request.label),
                    )
                    .into_any_element(),
            ),
            cancel_label: div()
                .child(self.i18n.t("sidebar.host_container.confirm.cancel"))
                .into_any_element(),
            confirm_label: div()
                .child(self.i18n.t(confirm_label_key(request.kind)))
                .into_any_element(),
        };
        let delay = duration(&self.tokens, MotionDuration::Control);
        Some(confirm_dialog_with_focus_motion(
            &self.tokens,
            "host-container-confirm-motion",
            phase,
            view,
            self.focus,
            cx.listener(move |this, _, _, cx| {
                this.window.clear_confirm_focus(cx);
                this.host_tools
                    .update(cx, |host, cx| host.begin_container_confirm_exit(delay, cx));
            }),
            cx.listener(move |this, _, _, cx| {
                this.window.clear_confirm_focus(cx);
                this.host_tools.update(cx, |host, cx| {
                    host.confirm_container_action_from_view(delay, cx)
                });
            }),
        ))
    }

    pub(super) fn render_package_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (package_name, phase) = self.host_tools.read(cx).package_confirm_label()?;
        let description = self
            .i18n
            .t("sidebar.host_packages.confirm.uninstall_description")
            .replace("{{name}}", package_name);
        let view = ConfirmDialogView {
            variant: ConfirmDialogVariant::Default,
            title: div()
                .child(self.i18n.t("sidebar.host_packages.confirm.uninstall_title"))
                .into_any_element(),
            description: Some(div().child(description).into_any_element()),
            cancel_label: div().child(self.i18n.t("common.cancel")).into_any_element(),
            confirm_label: div()
                .child(self.i18n.t("sidebar.host_packages.confirm.uninstall"))
                .into_any_element(),
        };
        let delay = duration(&self.tokens, MotionDuration::Control);
        Some(confirm_dialog_with_focus_motion(
            &self.tokens,
            "host-package-confirm-motion",
            phase,
            view,
            self.focus,
            cx.listener(move |this, _, _, cx| {
                this.window.clear_confirm_focus(cx);
                this.host_tools
                    .update(cx, |host, cx| host.begin_package_confirm_exit(delay, cx));
            }),
            cx.listener(move |this, _, window, cx| {
                this.window.clear_confirm_focus(cx);
                this.host_tools.update(cx, |host, cx| {
                    host.confirm_package_uninstall_in_terminal(&this.i18n, delay, window, cx)
                });
            }),
        ))
    }

    pub(super) fn render_tmux_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (phase, view) = self
            .host_tools
            .read(cx)
            .render_host_tmux_confirm_view(&self.i18n)?;
        let delay = duration(&self.tokens, MotionDuration::Control);
        Some(confirm_dialog_with_focus_motion(
            &self.tokens,
            "host-tmux-confirm-motion",
            phase,
            view,
            self.focus,
            cx.listener(move |this, _, _, cx| {
                this.window.clear_confirm_focus(cx);
                this.host_tools
                    .update(cx, |host, cx| host.begin_tmux_confirm_exit(delay, cx));
            }),
            cx.listener(move |this, _, _, cx| {
                this.window.clear_confirm_focus(cx);
                this.host_tools
                    .update(cx, |host, cx| host.confirm_tmux_action_from_view(delay, cx));
            }),
        ))
    }
}
