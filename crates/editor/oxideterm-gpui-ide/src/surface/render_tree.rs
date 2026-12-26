#[cfg(not(target_family = "wasm"))]
impl IdeLabels {
    pub(crate) fn probe_failure_text(
        &self,
        stage: oxideterm_ide_fs::IdeBindStage,
        kind: IdeFileErrorKind,
        login_configured: bool,
    ) -> (String, String) {
        let failure = SshStartupFailure {
            access: None,
            stage,
            kind,
            login_configured,
            expanded: false,
            blocked_transport: None,
        };
        (failure.title(self), failure.description(self))
    }
}

#[cfg(not(target_family = "wasm"))]
impl SshStartupFailure {
    fn from_channel(handle: &oxideterm_ssh::SshConnectionHandle) -> Option<Self> {
        Some(Self {
            access: None,
            stage: oxideterm_ide_fs::IdeBindStage::ProbeChannels(handle.command_stream_failures()?),
            kind: IdeFileErrorKind::Disconnected,
            login_configured: handle.has_shell_login(),
            expanded: false,
            blocked_transport: Some(handle.transport_identity()?),
        })
    }

    fn title(&self, labels: &IdeLabels) -> String {
        use oxideterm_ide_fs::IdeBindStage;
        let last = match &self.stage {
            IdeBindStage::ProbeChannels(attempts) => attempts.last().map(|(_, probe)| probe),
            _ => None,
        };
        if let Some(probe) = last {
            match probe.failure {
                oxideterm_ssh::RemoteEnvFailure::CredentialRequired => {
                    return labels.i18n.t("profiler.probe.credential_required");
                }
                oxideterm_ssh::RemoteEnvFailure::InvalidLogin => {
                    return labels.i18n.t("profiler.probe.invalid_login");
                }
                _ => {}
            }
        }
        match self.stage {
            IdeBindStage::ProbeChannels(_) => labels.i18n.t("terminal.shell_ide.ssh_probe_failed"),
            _ => labels.ssh_unavailable.clone(),
        }
    }

    fn hint(&self, labels: &IdeLabels) -> Option<String> {
        use oxideterm_ide_fs::{IdeBindStage, RemoteAccess};
        match self.stage {
            IdeBindStage::ProbeChannels(_) => {
                Some(labels.i18n.t("terminal.shell_ide.ssh_login_hint"))
            }
            // Unsupported also covers unavailable channels, before any tool checks ran.
            IdeBindStage::StartService(_)
                if self.access == Some(RemoteAccess::Commands)
                    && self.kind == IdeFileErrorKind::Unsupported =>
            {
                Some(labels.backend_requirements.clone())
            }
            _ => None,
        }
    }

    fn description(&self, labels: &IdeLabels) -> String {
        use oxideterm_ide_fs::{IdeBindStage, RemoteAccess};
        use oxideterm_ssh::{RemoteEnvFailure, SshCommandChannel};

        let i18n = &labels.i18n;
        let method = |channel| {
            i18n.t(match channel {
                SshCommandChannel::Exec => "profiler.probe.exec",
                SshCommandChannel::Shell => "profiler.probe.shell",
                SshCommandChannel::PtyShell => "profiler.probe.pty_shell",
            })
        };
        let access = self
            .access
            .map(|access| labels.agent_choices[usize::from(access == RemoteAccess::Agent)].as_str())
            .unwrap_or_default();
        let attempt = |channel, probe: &oxideterm_ssh::RemoteEnvProbe| {
            let mut stage = i18n.t(&format!("profiler.probe.{}", probe.stage.code()));
            if let oxideterm_ssh::RemoteEnvStage::LoginAction(step) = probe.stage {
                stage = stage.replace("{{step}}", &step.to_string());
            }
            let mut reason = i18n.t(&format!("profiler.probe.{}", probe.failure.code()));
            if let RemoteEnvFailure::Exit(code) = probe.failure {
                reason = reason.replace("{{code}}", &code.to_string());
            }
            let mut text = format!("\n\n{} · {stage} · {reason}", method(channel));
            if let Some(line) = probe.last_line() {
                text.push('\n');
                text.push_str(&i18n.t("profiler.probe.last_line").replace("{{line}}", line));
            }
            text
        };
        let (stage, fallback) = match self.stage {
            IdeBindStage::ProbeChannels(ref attempts) => {
                let mut text = String::new();
                if !attempts
                    .iter()
                    .any(|(_, probe)| probe.failure == RemoteEnvFailure::CredentialRequired)
                {
                    text.push_str(&i18n.ssh_login_actions_hint(self.login_configured));
                }
                if !access.is_empty() {
                    text.push_str("\n\n");
                    text.push_str(access);
                }
                for (channel, probe) in attempts {
                    text.push_str(&attempt(*channel, probe));
                }
                return text.trim_start().to_owned();
            }
            IdeBindStage::Connect => (
                i18n.t("profiler.probe.connect"),
                "terminal.ssh_latency.unavailable",
            ),
            IdeBindStage::StartService(channel) => (
                format!(
                    "{} · {}",
                    method(channel),
                    i18n.t("profiler.probe.start_service")
                ),
                "profiler.probe.service_failed",
            ),
            IdeBindStage::Handshake(channel) => (
                format!(
                    "{} · {}",
                    method(channel),
                    i18n.t("profiler.probe.handshake")
                ),
                "profiler.probe.handshake_failed",
            ),
        };
        let reason = i18n.t(match self.kind {
            IdeFileErrorKind::Timeout => "profiler.probe.timeout",
            IdeFileErrorKind::PermissionDenied => "sftp.toast.permission_denied",
            IdeFileErrorKind::Unsupported => "profiler.probe.unsupported",
            IdeFileErrorKind::Disconnected => "profiler.probe.channel",
            _ => fallback,
        });
        format!("{access}\n\n{stage} · {reason}")
    }
}

impl IdeSurface {
    #[cfg(not(target_family = "wasm"))]
    fn render_ssh_startup_details(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let failure = self.desktop.ssh_failure.as_ref()?;
        let toggle = button_with(
            &self.tokens,
            self.labels.i18n.t(if failure.expanded {
                "connections.trace.failure.collapse"
            } else {
                "profiler.probe.details"
            }),
            ButtonOptions {
                variant: ButtonVariant::Link,
                size: ButtonSize::Sm,
                ..Default::default()
            },
        )
        .id("ide-ssh-details-toggle")
        .debug_selector(|| "ide-ssh-details-toggle".into())
        .text_color(rgb(self.tokens.ui.accent))
        .hover(|button| button.underline())
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            if let Some(failure) = &mut this.desktop.ssh_failure {
                failure.expanded = !failure.expanded;
                cx.notify();
            }
        }));
        Some(
            div()
                .min_w_0()
                .max_w_full()
                .child(div().flex().justify_center().child(toggle))
                .when(failure.expanded, |view| {
                    view.child(
                        div()
                            .id("ide-ssh-details")
                            .debug_selector(|| "ide-ssh-details".into())
                            .max_h(px(240.0))
                            .max_w(px(560.0))
                            .overflow_y_scroll()
                            .p_3()
                            .whitespace_normal()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_secondary))
                            .child(failure.description(&self.labels)),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_empty_project(&self, _cx: &mut Context<Self>) -> AnyElement {
        #[cfg(not(target_family = "wasm"))]
        if self.desktop.access_request.is_some() {
            let mut choices = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.labels.access_title.clone());
            for index in 0..self.labels.access_modes.len() {
                let disabled = index == 1 && self.ssh_access_blocked();
                choices = choices.child(
                    button_with(
                        &self.tokens,
                        self.labels.access_modes[index].clone(),
                        ButtonOptions {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Default,
                            radius: ButtonRadius::Md,
                            disabled,
                        },
                    )
                    .debug_selector(move || format!("ide-access-{index}"))
                    .on_mouse_down(
                        MouseButton::Left,
                        _cx.listener(move |this, _, window, cx| {
                            if disabled {
                                cx.stop_propagation();
                                return;
                            } else if index == 1 {
                                this.select_ssh_access(window, cx);
                            } else {
                                this.select_access(oxideterm_ide_fs::RemoteAccess::Sftp, cx);
                            }
                            cx.stop_propagation();
                        }),
                    ),
                );
            }
            if let Some(failure) = &self.desktop.ssh_failure {
                choices = choices
                    .max_w(px(560.0))
                    .min_w_0()
                    .child(
                        oxideterm_gpui_ui::state_notice(
                            &self.tokens,
                            oxideterm_gpui_ui::UiStateTone::Error,
                            self.icon(
                                "lucide/circle-alert.svg",
                                IDE_ICON_SIZE,
                                self.tokens.ui.error,
                            ),
                            failure.title(&self.labels),
                            failure.hint(&self.labels),
                        )
                        .debug_selector(|| "ide-ssh-failure".into())
                        .flex_none(),
                    )
                    .children(self.render_ssh_startup_details(_cx));
            } else if let Some(key) = Self::pending_ssh_access(self.access_connection().as_ref()) {
                let message = self.labels.i18n.t(key);
                choices = choices.child(
                    div()
                        .debug_selector(|| message.clone())
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(message),
                );
            }
            if let Some(error) = &self.last_error
                && self
                    .desktop
                    .ssh_failure
                    .as_ref()
                    .is_none_or(|failure| failure.blocked_transport.is_some())
            {
                choices = choices.child(error.clone());
            }
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    choices
                        .id("ide-access-choices")
                        .max_h_full()
                        .overflow_y_scroll(),
                )
                .into_any_element();
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.labels.no_project.clone())
            .into_any_element()
    }

    fn render_loading_project(&self, _cx: &mut Context<Self>) -> AnyElement {
        #[cfg(not(target_family = "wasm"))]
        let install = self
            .desktop
            .agent_install_progress
            .map(|progress| self.labels.agent_install_status(progress));
        #[cfg(target_family = "wasm")]
        let install: Option<(String, Option<f32>)> = None;
        let installing = install.is_some();
        let (label, percent) =
            install.unwrap_or_else(|| (self.labels.loading_project.clone(), None));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .items_center()
            .justify_center()
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.spinner_icon("ide-project-loading", 24.0, self.tokens.ui.accent))
            .child(label)
            .when(installing, |view| {
                view.child(
                    div()
                        .w(px(280.0))
                        .child(oxideterm_gpui_ui::progress::progress(
                            &self.tokens,
                            percent,
                            percent.is_none(),
                        )),
                )
            })
            .into_any_element()
    }

    fn render_project_error(&self, message: String, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        #[cfg(not(target_family = "wasm"))]
        let details = self.render_ssh_startup_details(cx);
        #[cfg(not(target_family = "wasm"))]
        let hint = self
            .desktop
            .ssh_failure
            .as_ref()
            .and_then(|failure| failure.hint(&self.labels));
        #[cfg(target_family = "wasm")]
        let details: Option<AnyElement> = None;
        #[cfg(target_family = "wasm")]
        let hint: Option<String> = None;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .items_center()
            .justify_center()
            .text_color(rgb(tokens.ui.text_muted))
            .child(self.icon("lucide/alert-triangle.svg", 28.0, tokens.ui.warning))
            .child(
                div()
                    .text_color(rgb(tokens.ui.text_heading))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{}: {message}", self.labels.open_failed)),
            )
            .children(hint)
            .children(details)
            .child(
                button_with(
                    tokens,
                    self.labels.retry.clone(),
                    ButtonOptions {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Default,
                        radius: ButtonRadius::Md,
                        disabled: false,
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.retry_open_project(cx);
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_workspace(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(self.last_error.clone(), |body, error| {
                body.child(
                    oxideterm_gpui_ui::state_notice(
                        &self.tokens,
                        oxideterm_gpui_ui::UiStateTone::Error,
                        self.icon(
                            "lucide/circle-alert.svg",
                            IDE_ICON_SIZE,
                            self.tokens.ui.error,
                        ),
                        error,
                        None,
                    )
                    .debug_selector(|| "ide-workspace-error".into())
                    .relative()
                    .flex_none()
                    .pr(px(self.tokens.metrics.ui_toast_padding * 2.0))
                    .child(
                        oxideterm_gpui_ui::toast::toast_close(&self.tokens)
                            .id("ide-dismiss-error")
                            .debug_selector(|| "ide-dismiss-error".into())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.last_error = None;
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(self.render_tree_panel(cx))
                    .child(self.render_editor_area(cx)),
            )
            .child(self.render_status_bar(cx))
            .into_any_element()
    }

    fn render_tree_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let width = self
            .tree_width
            .clamp(IDE_TREE_MIN_WIDTH, IDE_TREE_MAX_WIDTH);
        let seam = oxideterm_gpui_ui::chrome_seam_color(
            &self.tokens,
            self.runtime_settings.background_active,
        );
        let mut tree = div()
            .debug_selector(|| "ide-tree-panel".into())
            .relative()
            .flex_none()
            .w(px(width))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(seam)
            .bg(self.ide_bg(self.tokens.ui.shell_bg(), IDE_BG_HALF_ALPHA));

        let (Some(root), Some(title)) = (
            self.workspace.project_root(),
            self.workspace.project_title(),
        ) else {
            return tree.into_any_element();
        };
        let root = root.clone();
        let root_location = root.clone();
        let root_title = title.to_owned();
        let tree_scrollbar_handle = self.tree_scroll_handle.0.borrow().base_handle.clone();
        tree = tree
            .child(
                div()
                    .h(px(IDE_WORKSPACE_HEADER_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(seam)
                    .text_size(px(self.tokens.metrics.sidebar_title_font_size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.icon(
                                "lucide/folder-open.svg",
                                IDE_ICON_SIZE,
                                self.tokens.ui.info,
                            ))
                            .child(div().truncate().child(snapshot.project.title.clone())),
                    )
                    .child({
                        let remote_disabled = !self.remote_actions_ready();
                        let folder_disabled = self.workspace.has_dirty_buffers()
                            || matches!(self.load_state, IdeLoadState::Loading)
                            || remote_disabled;
                        let refresh_disabled =
                            matches!(self.load_state, IdeLoadState::Loading) || remote_disabled;
                        let search_disabled =
                            matches!(self.load_state, IdeLoadState::Loading) || remote_disabled;
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child({
                                use oxideterm_gpui_ui::button::{IconButtonOptions, icon_button};
                                icon_button(
                                    &self.tokens,
                                    self.icon(
                                        "lucide/list-filter.svg",
                                        IDE_TREE_TOOLBAR_ICON_SIZE,
                                        self.tokens.ui.text_muted,
                                    ),
                                    IconButtonOptions {
                                        disabled: search_disabled,
                                        ..IconButtonOptions::opaque_toolbar(
                                            IDE_TREE_TOOLBAR_BUTTON_SIZE,
                                            ButtonRadius::Sm,
                                        )
                                    },
                                )
                                .id("ide-tree-quick-open")
                                .debug_selector(|| "ide-tree-quick-open".into())
                                .tooltip({
                                    let tokens = self.tokens;
                                    let label = self.labels.find_file_by_name.clone();
                                    move |_, cx| {
                                        let shortcut = if cx.platform_info().is_mac() {
                                            "⌘P"
                                        } else {
                                            "Ctrl+P"
                                        };
                                        oxideterm_gpui_ui::tooltip::tooltip_view(
                                            tokens,
                                            label.clone(),
                                            Some(shortcut.into()),
                                            cx,
                                        )
                                    }
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        if !search_disabled {
                                            this.open_quick_open(window, cx);
                                        }
                                        cx.stop_propagation();
                                    }),
                                )
                            })
                            .child(
                                div()
                                    .id("ide-tree-search")
                                    .size(px(IDE_TREE_TOOLBAR_BUTTON_SIZE))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(self.tokens.radii.sm))
                                    .opacity(if search_disabled { 0.5 } else { 1.0 })
                                    .hover(|style| {
                                        if search_disabled {
                                            style
                                        } else {
                                            style.bg(rgba(
                                                (self.tokens.ui.bg_hover << 8) | IDE_HOVER_ALPHA,
                                            ))
                                        }
                                    })
                                    .child(self.icon(
                                        "lucide/search.svg",
                                        IDE_TREE_TOOLBAR_ICON_SIZE,
                                        self.tokens.ui.text_muted,
                                    ))
                                    .tooltip({
                                        let tokens = self.tokens;
                                        let label = self.labels.search.clone();
                                        move |_window, cx| {
                                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                                tokens,
                                                label.clone(),
                                                None,
                                                cx,
                                            )
                                        }
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _event, window, cx| {
                                            if !search_disabled {
                                                this.open_project_search(window, cx);
                                            }
                                            cx.stop_propagation();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ide-tree-open-folder")
                                    .size(px(IDE_TREE_TOOLBAR_BUTTON_SIZE))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(self.tokens.radii.sm))
                                    .opacity(if folder_disabled { 0.5 } else { 1.0 })
                                    .hover(|style| {
                                        if folder_disabled {
                                            style
                                        } else {
                                            style.bg(rgba(
                                                (self.tokens.ui.bg_hover << 8) | IDE_HOVER_ALPHA,
                                            ))
                                        }
                                    })
                                    .child(self.icon(
                                        "lucide/folder-input.svg",
                                        IDE_TREE_TOOLBAR_ICON_SIZE,
                                        self.tokens.ui.text_muted,
                                    ))
                                    .tooltip({
                                        let tokens = self.tokens;
                                        let label = self.labels.open_folder.clone();
                                        move |_window, cx| {
                                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                                tokens,
                                                label.clone(),
                                                None,
                                                cx,
                                            )
                                        }
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _event, _window, cx| {
                                            if !folder_disabled {
                                                this.request_open_folder_picker(cx);
                                            }
                                            cx.stop_propagation();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ide-tree-refresh")
                                    .size(px(IDE_TREE_TOOLBAR_BUTTON_SIZE))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(self.tokens.radii.sm))
                                    .opacity(if refresh_disabled { 0.5 } else { 1.0 })
                                    .hover(|style| {
                                        if refresh_disabled {
                                            style
                                        } else {
                                            style.bg(rgba(
                                                (self.tokens.ui.bg_hover << 8) | IDE_HOVER_ALPHA,
                                            ))
                                        }
                                    })
                                    .child(self.icon(
                                        "lucide/refresh-cw.svg",
                                        IDE_TREE_TOOLBAR_ICON_SIZE,
                                        self.tokens.ui.text_muted,
                                    ))
                                    .tooltip({
                                        let tokens = self.tokens;
                                        let label = self.labels.refresh.clone();
                                        move |_window, cx| {
                                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                                tokens,
                                                label.clone(),
                                                None,
                                                cx,
                                            )
                                        }
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _event, _window, cx| {
                                            if !refresh_disabled {
                                                this.refresh_project_tree_root(cx);
                                            }
                                            cx.stop_propagation();
                                        }),
                                    ),
                            )
                    }),
            )
            .child(
                div()
                    .id("ide-tree-scroll")
                    .relative()
                    // Leave the existing scrollbar outside the divider's hit target.
                    .mr(px(SIDEBAR_RESIZE_HOTZONE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .py_1()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            let _ = this.workspace.select_tree_entry(None);
                            this.tree_context_menu = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.open_tree_context_menu(
                                root_location.clone(),
                                true,
                                root_title.clone(),
                                event.position,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    // Tauri's tree is a native browser scroller over fixed-height
                    // rows. GPUI needs `uniform_list` here to keep the same
                    // trackpad feel without laying out every file on each frame.
                    .child(self.render_tree_rows(snapshot.project.root, cx))
                    // UniformList owns the actual scroll range through its base
                    // handle; share that handle so the visible thumb and drag
                    // interaction always follow the virtualized file tree.
                    .child(
                        Scrollbar::new(&tree_scrollbar_handle).id("ide-tree-vertical-scrollbar"),
                    ),
            );
        tree.child(
            sidebar_resize_hotzone_chrome(
                "ide-tree-resize",
                if self.tree_resize.is_some() {
                    rgb(self.tokens.ui.accent)
                } else {
                    rgba((self.tokens.ui.border << 8) | IDE_BORDER_HALF_ALPHA)
                },
                true,
            )
            .right_0()
            .top_0()
            .bottom_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.tree_resize = Some((event.position.x, width));
                    this.tree_resize_activation =
                        Some(cx.observe_window_activation(window, |this, window, cx| {
                            if !window.is_window_active() {
                                this.finish_tree_resize(cx);
                            }
                        }));
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            ),
        )
        .into_any_element()
    }

    fn update_tree_resize(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((start_x, start_width)) = self.tree_resize else {
            return;
        };
        if !event.dragging() {
            self.finish_tree_resize(cx);
            return;
        }
        let width = (start_width + f32::from(event.position.x - start_x))
            .clamp(IDE_TREE_MIN_WIDTH, IDE_TREE_MAX_WIDTH);
        if self.tree_width != width {
            self.tree_width = width;
            cx.notify();
        }
    }

    fn finish_tree_resize(&mut self, cx: &mut Context<Self>) {
        if self.tree_resize.take().is_some() {
            self.tree_resize_activation = None;
            cx.notify();
        }
    }

    fn render_tree_rows(&mut self, root: IdeLocation, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.flatten_tree_rows(root);
        if rows.is_empty() {
            return div()
                .id("ide-tree-scroll-content")
                .size_full()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.labels.no_subfolders.clone()),
                )
                .into_any_element();
        }

        let row_count = rows.len();
        let selected = self
            .workspace
            .file_tree()
            .selection()
            .iter()
            .cloned()
            .collect::<HashSet<_>>();
        let loading_paths = Arc::new(self.loading_paths.clone());
        let tokens = self.tokens;
        let entity = cx.entity();

        uniform_list(
            "ide-tree-scroll-content",
            row_count,
            move |range, _window, _cx| {
                range
                    .filter_map(|index| rows.get(index).cloned())
                    .map(|row| {
                        render_tree_row_virtual(
                            row,
                            &selected,
                            loading_paths.as_ref(),
                            &tokens,
                            entity.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&self.tree_scroll_handle)
        .size_full()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .into_any_element()
    }

    fn flatten_tree_rows(&mut self, root: IdeLocation) -> Arc<Vec<TreeRenderRow>> {
        let root_key = root.stable_key();
        let tree_revision = self.workspace.file_tree().revision();
        if let Some(cache) = self.tree_rows_cache.as_ref()
            && cache.root_key == root_key
            && cache.tree_revision == tree_revision
        {
            return cache.rows.clone();
        }

        let mut rows = Vec::new();
        self.push_flattened_tree_rows(root, 0, &mut rows);
        // FileTreeState owns a revision counter, so the GPUI surface can keep
        // the expensive flattened tree stable across renders while selection
        // and loading state continue to resolve live per row.
        let rows = Arc::new(rows);
        self.tree_rows_cache = Some(TreeRowsCache {
            root_key,
            tree_revision,
            rows: rows.clone(),
        });
        rows
    }

    fn push_flattened_tree_rows(
        &self,
        directory: IdeLocation,
        depth: usize,
        rows: &mut Vec<TreeRenderRow>,
    ) {
        let children = self
            .workspace
            .file_tree()
            .children(&directory)
            .map(|children| children.to_vec())
            .unwrap_or_default();
        for entry in children {
            let expanded = self.workspace.file_tree().is_expanded(&entry.location);
            rows.push(TreeRenderRow {
                entry: entry.clone(),
                depth,
                expanded,
            });
            if expanded && matches!(entry.kind, FileKind::Directory) {
                self.push_flattened_tree_rows(entry.location, depth + 1, rows);
            }
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tree_resize_tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, point, size};

    struct OffsetIdeView(Entity<IdeSurface>);

    impl Render for OffsetIdeView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().pl(px(100.0)).child(self.0.clone())
        }
    }

    #[gpui::test]
    fn workspace_file_errors_are_visible_and_dismissible(cx: &mut TestAppContext) {
        let (surface, cx) = cx.add_window_view(|_, cx| {
            let router =
                oxideterm_ssh::NodeRouter::new(oxideterm_ssh::SshConnectionRegistry::default());
            let backend = Arc::new(
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap(),
            );
            let mut surface = IdeSurface::new(
                NodeAgentIdeFileSystem::new(router, NodeAgentMode::Disabled),
                oxideterm_theme::default_tokens(),
                IdeLabels::default(),
                IdeRuntimeSettings::default(),
                backend,
                cx,
            );
            surface
                .workspace
                .open_project(IdeLocation::local("/repo"), "repo");
            surface.load_state = IdeLoadState::Ready;
            let error = IdeFileError::new(IdeFileErrorKind::Binary, "File is binary");
            assert_eq!(
                surface.file_error_message(&error),
                "This is a binary file and cannot be opened in the text editor."
            );
            surface.last_error = Some(surface.file_error_message(&error));
            surface
        });
        cx.simulate_resize(size(px(1100.0), px(700.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("ide-workspace-error").is_some());
        let close = cx.debug_bounds("ide-dismiss-error").unwrap().center();
        cx.simulate_mouse_down(close, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(close, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("ide-workspace-error").is_none());
        surface.read_with(cx, |surface, _| {
            assert_eq!(surface.load_state, IdeLoadState::Ready);
        });
    }

    #[gpui::test]
    fn tree_divider_drag_resizes_layout_and_stops_on_release(cx: &mut TestAppContext) {
        let surface = cx.new(|cx| {
            let router =
                oxideterm_ssh::NodeRouter::new(oxideterm_ssh::SshConnectionRegistry::default());
            let backend = Arc::new(
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap(),
            );
            let mut surface = IdeSurface::new(
                NodeAgentIdeFileSystem::new(router, NodeAgentMode::Disabled),
                oxideterm_theme::default_tokens(),
                IdeLabels::default(),
                IdeRuntimeSettings::default(),
                backend,
                cx,
            );
            surface
                .workspace
                .open_project(IdeLocation::local("/repo"), "repo");
            surface
                .workspace
                .set_tree_children(
                    IdeLocation::local("/repo"),
                    (0..60)
                        .map(|index| FileTreeEntry {
                            location: IdeLocation::local(format!("/repo/{index:02}.rs")),
                            is_symlink: false,
                            name: format!("{index:02}_long_filename_for_resize.rs"),
                            kind: FileKind::File,
                            version: SavedFileVersion::unknown(),
                        })
                        .collect(),
                )
                .unwrap();
            surface.load_state = IdeLoadState::Ready;
            surface
        });
        let (_, cx) = cx.add_window_view(|_, _| OffsetIdeView(surface.clone()));
        cx.simulate_resize(size(px(1100.0), px(700.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let modifiers = Modifiers::default();
        // Use an offset IDE surface and grab inside the hotzone, not on its edge.
        for (delta, expected) in [(100.0, 380.0), (400.0, 500.0), (-400.0, 200.0)] {
            let bounds = cx.debug_bounds("ide-tree-panel").unwrap();
            let start = point(bounds.right() - px(3.0), bounds.top() + px(80.0));
            let end = point(start.x + px(delta), start.y);
            cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
            cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(
                cx.debug_bounds("ide-tree-panel").unwrap().size.width,
                px(expected)
            );
            cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
            cx.simulate_mouse_move(start, None, modifiers);
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(
                cx.debug_bounds("ide-tree-panel").unwrap().size.width,
                px(expected)
            );
        }
        let bounds = cx.debug_bounds("ide-tree-panel").unwrap();
        let start = point(bounds.right() - px(3.0), bounds.top() + px(80.0));
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            start + point(px(110.0), px(0.0)),
            MouseButton::Left,
            modifiers,
        );
        cx.simulate_mouse_up(point(px(-10.0), px(-10.0)), MouseButton::Left, modifiers);
        cx.simulate_mouse_move(start, None, modifiers);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            cx.debug_bounds("ide-tree-panel").unwrap().size.width,
            px(310.0)
        );
        surface.read_with(cx, |surface, _| assert!(surface.tree_resize.is_none()));

        // Missing mouse-up must not leave a captured drag after re-entering.
        let start = point(px(407.0), px(80.0));
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(start + point(px(90.0), px(0.0)), None, modifiers);
        surface.read_with(cx, |surface, _| assert!(surface.tree_resize.is_none()));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // The adjacent scrollbar must still drag without resizing the tree.
        let thumb = point(px(396.0), px(80.0));
        let end = point(thumb.x, px(350.0));
        cx.simulate_mouse_down(thumb, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            thumb + point(px(0.0), px(10.0)),
            MouseButton::Left,
            modifiers,
        );
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        surface.read_with(cx, |surface, _| {
            assert_eq!(surface.tree_width, 310.0);
            assert!(surface.tree_scroll_handle.0.borrow().base_handle.offset().y < px(0.0));
        });
    }
}
