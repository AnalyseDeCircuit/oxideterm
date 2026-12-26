// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_discovery::{DiscoveryFailure, DiscoverySource};
use oxideterm_plugin_protocol::discovery::DiscoveryLaunch;
#[cfg(test)]
use plugin_entity::discovery::OpenInstance;
use plugin_entity::discovery::open::{DiscoverySshRequest, OpenStep, ReconnectDecision};
#[cfg(test)]
mod tests;
use crate::workspace::discovery::DiscoveryReconnect;

impl WorkspaceApp {
    pub(in crate::workspace) fn open_process_discovery_target(
        &mut self,
        source: DiscoverySource,
        target_id: String,
        open_request: Arc<()>,
        reconnect: Option<DiscoveryReconnect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_process_discovery(source, target_id, open_request, reconnect, None, window, cx);
    }

    pub(in crate::workspace) fn open_process_discovery(
        &mut self,
        mut source: DiscoverySource,
        target_id: String,
        open_request: Arc<()>,
        reconnect: Option<DiscoveryReconnect>,
        mcp: Option<oxideterm_public_mcp_host::DiscoveryTerminalOpen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(plugin) = source.plugin_id.as_deref() else {
            if let Some(op) = &mcp {
                op.fail("The discovery provider is unavailable");
            }
            return;
        };
        let Some(process) = self
            .plugin_entity
            .read(cx)
            .discovery_process(plugin, &source.provider_id)
        else {
            if let Some(op) = &mcp {
                op.fail("The discovery provider is unavailable");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::Unavailable, cx);
        };
        source.apply_ssh_policy(&process.definition);
        let Some(epoch) = self.discovery.epoch(&source.id) else {
            if let Some(op) = &mcp {
                op.fail("Access to the discovery provider is no longer available");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::PermissionDenied, cx);
        };
        let Some(target) = self
            .discovery
            .snapshot(&source.id)
            .and_then(|s| s.targets.iter().find(|t| t.id == target_id).cloned())
        else {
            if let Some(op) = &mcp {
                op.fail("The discovery target is no longer available");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
        };
        // Selections and the handoff must keep the directory grant that started this request.
        let selected_origin =
            oxideterm_discovery::DiscoveryOrigin::new(source.id.clone(), target_id.clone(), epoch)
                .with_target_revision(&self.discovery, target.target_revision.clone());
        let Some(tracking) = self.discovery.track_open(&source.id, epoch) else {
            if let Some(op) = &mcp {
                op.fail("The discovery target is no longer available");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
        };
        if let Some(op) = &mcp {
            if !op.target.is_current() || op.is_finished() {
                return;
            }
            op.bind_instance(selected_origin.instance_id.clone());
        }
        let validity = match &reconnect {
            Some(DiscoveryReconnect::Ssh(_, _, token)) => token.child_token(),
            _ => mcp
                .as_ref()
                .map(|op| op.cancel_transport.child_token())
                .unwrap_or_default(),
        };
        let waiting_pane = if let Some(DiscoveryReconnect::Terminal(pane_id, session)) = &reconnect
        {
            let Some(pane) = self
                .tab_host
                .read(cx)
                .terminal_pane_for_target(*pane_id, *session)
            else {
                return;
            };
            let cancel = validity.clone();
            let subscription = pane.update(cx, |pane, cx| {
                pane.set_ssh_reconnect_pending(true, cx);
                cx.on_release(move |_, _| cancel.cancel())
            });
            Some((pane.downgrade(), subscription))
        } else {
            None
        };

        let mut flow = self.plugin_entity.update(cx, |entity, _| {
            entity.begin_discovery_open(
                &process,
                selected_origin.clone(),
                validity.clone(),
                tracking,
            )
        });
        let i18n = self.i18n.clone();
        let discovery = self.discovery.clone();
        let secret_store = self.ai.state.read(cx).key_store().clone();
        let op_token = validity.child_token();
        let operation = op_token.clone().drop_guard();
        let open = cx.spawn_in(window, async move |workspace, cx| {
            let _operation = operation;
            let invalidated = async {
                tokio::select! {
                    _ = validity.cancelled() => {},
                    _ = process.live.cancelled() => {},
                    _ = selected_origin.binding_changed() => {},
                }
                op_token.cancel();
            };
            tokio::pin!(invalidated);
            let failure = loop {
                let step = tokio::select! {
                    _ = &mut invalidated => break DiscoveryFailure::StaleTarget,
                    result = flow.prepare(&source, &discovery, i18n.locale(), &op_token) => match result {
                        Ok(step) => step,
                        Err(reason) => break reason,
                    },
                };
                match step {
                    OpenStep::Choose { title, continuation, options } => {
                        let answer = if let Some(op) = &mcp {
                            let prompt = workspace.update_in(cx, |this, window, cx| {
                                if this.public_discovery_prompt_busy(window, None, cx) {
                                    return None;
                                }
                                use oxideterm_gpui_ui::choice_dialog::{ChoiceDialog, try_cancellable_choice_dialog};
                                try_cancellable_choice_dialog(this.tokens, ChoiceDialog {
                                    title, description: Some(source.name.clone()),
                                    choices: options.iter().map(|option| option.label.clone()).collect(),
                                    cancel: i18n.t("common.actions.cancel"),
                                    confirm: i18n.t("common.actions.confirm"),
                                }, window, cx)
                            });
                            let Ok(Some((response, dismiss))) = prompt else {
                                op.fail("The workspace is busy with another prompt");
                                return;
                            };
                            op.set_stage("waiting_for_user");
                            tokio::select! {
                                _ = &mut invalidated => {
                                    let _ = workspace.update(cx, |_, cx| dismiss(cx));
                                    break DiscoveryFailure::StaleTarget;
                                }
                                answer = response => answer,
                            }
                        } else {
                            let prompt = workspace.update_in(cx, |_, window, cx| {
                                let cancel = i18n.t("common.actions.cancel");
                                let mut answers = options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>();
                                answers.push(&cancel);
                                window.prompt(gpui::PromptLevel::Info, &title, Some(&source.name), &answers, cx)
                            });
                            let Ok(prompt) = prompt else { return; };
                            tokio::select! {
                                _ = &mut invalidated => break DiscoveryFailure::StaleTarget,
                                answer = prompt => answer.ok(),
                            }
                        };
                        let Some(option) = answer.and_then(|n| options.get(n)) else {
                            if let Some(op) = &mcp { op.cancel(); }
                            return;
                        };
                        flow.choose(continuation, option);
                    }
                    OpenStep::Ready(launch) => {
                        let mut reconnect_from = None;
                        if matches!((&reconnect, &launch), (Some(DiscoveryReconnect::Terminal(..)), DiscoveryLaunch::Ssh { .. })) {
                            break DiscoveryFailure::InvalidResponse;
                        }
                        if let Some(DiscoveryReconnect::Ssh(node, previous, _)) = &reconnect {
                            let decision = flow.reconnect(previous, &launch);
                            if matches!(decision, ReconnectDecision::Reuse) {
                                reconnect_from = Some((node.0.clone(), previous.instance_id.clone()));
                            } else if matches!(decision, ReconnectDecision::ConfirmSeparate) {
                                let Ok(prompt) = workspace.update_in(cx, |_, window, cx| {
                                    let cancel = i18n.t("common.actions.cancel");
                                    let open = i18n.t("settings_view.discovery.separate_session");
                                    window.prompt(gpui::PromptLevel::Info, &i18n.t("settings_view.discovery.identity_changed"),
                                        Some(&target.label), &[cancel.as_str(), open.as_str()], cx)
                                }) else { return; };
                                tokio::select! {
                                    _ = &mut invalidated => break DiscoveryFailure::StaleTarget,
                                    answer = prompt => if !matches!(answer, Ok(1)) { return; }
                                }
                            }
                            if !workspace.update_in(cx, |this, _, _| {
                                !this.node_connection_is_active_or_connecting(node)
                                    && this.node_router.runtime_store().discovery_origin(node).as_ref() == Some(previous)
                            }).unwrap_or(false) || !flow.current() {
                                break DiscoveryFailure::StaleTarget;
                            }
                        }
                        let title = match &mcp {
                            Some(op) => op.title.clone().unwrap_or_else(|| format!("{} · {}", op.target.source_name, op.target.label)),
                            None => format!("{} · {}", source.name, target.label),
                        };
                        match launch {
                            DiscoveryLaunch::Terminal { args } => {
                                let _ = workspace.update_in(cx, |this, window, cx| {
                                    if !flow.current() {
                                        if let Some(op) = &mcp { op.fail("The discovery target is no longer available"); }
                                        return this.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
                                    }
                                    let Some(lease) = this.discovery.acquire(&source.id, epoch) else {
                                        if let Some(op) = &mcp { op.fail("The discovery target is no longer available"); }
                                        return this.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
                                    };
                                    let path = this.plugin_entity.read(cx).discovery_terminal_path(&process);
                                    let Some(path) = path else {
                                        if let Some(op) = &mcp { op.fail("The discovery terminal program is unavailable"); }
                                        return this
                                            .report_discovery_open_failure(DiscoveryFailure::Unavailable, cx);
                                    };
                                    let shell =
                                        oxideterm_terminal::ShellInfo::new(&process.plugin, &title, path)
                                            .with_args(args);
                                    let config = LocalPtyConfig {
                                        shell: Some(shell),
                                        load_profile: false,
                                        ..Default::default()
                                    };
                                    let fresh = reconnect.is_none();
                                    let state = this.public_mcp.state.clone();
                                    let mut opened_session = None;
                                    let launch = |this: &mut WorkspaceApp, window: &mut Window, cx: &mut Context<WorkspaceApp>| {
                                        let (session, terminal) = if let Some(DiscoveryReconnect::Terminal(pane, session)) = reconnect {
                                            this.reconnect_discovery_terminal(pane, session, config, cx)
                                                .map(|terminal| (session, terminal))
                                        } else {
                                            this.create_discovery_terminal_tab(config, &source, target.label.clone(), title.clone(), window, cx)
                                                .map_err(|_| DiscoveryFailure::Unavailable)
                                        }?;
                                        opened_session = Some(session);
                                        this.plugin_entity.update(cx, |entity, _| {
                                            flow.attach_terminal(entity, terminal, lease)
                                        })?;
                                        Ok::<_, DiscoveryFailure>(session)
                                    };
                                    if let Some(op) = &mcp {
                                        // Cancellation and launch share one decision. A cancelled request cannot spawn a PTY.
                                        let delivered = op.finish(&state, || {
                                            let session = launch(this, window, cx)
                                                .map_err(|_| "The discovery provider terminal could not be opened")?;
                                            this.mark_public_mcp_terminal_created(session, &op.client, cx);
                                            let pane = this.terminal_pane_for_session(session, cx).ok_or("The new terminal is unavailable")?;
                                            let (cols, rows) = op.grid;
                                            pane.update(cx, |pane, cx| pane.resize_grid(cols.into(), rows.into(), cx))
                                                .map_err(|_| "The terminal could not apply its requested size")?;
                                            op.pty_delivery_authority(&state)?;
                                            this.register_public_mcp_discovery_terminal(&op.client, session, title.clone(), cx)
                                                .map_err(|_| "The new terminal could not be delivered")
                                        });
                                        if !delivered {
                                            if let Some(session) = opened_session { this.close_terminal_session(session, window, cx); }
                                            return;
                                        }
                                    } else {
                                        match launch(this, window, cx) {
                                            Ok(session) if fresh => this.mark_manual_terminal_created(session, cx),
                                            Ok(_) => {},
                                            Err(reason) => return this.report_discovery_open_failure(reason, cx),
                                        }
                                    }
                                    let Some(session_id) = opened_session else { return; };
                                    if let Some(location) =
                                        this.tab_host.read(cx).terminal_location(session_id)
                                        && let Some(pane) = this
                                            .tab_host
                                            .read(cx)
                                            .terminal_pane_for_target(location.pane_id, session_id)
                                    {
                                        pane.update(cx, |pane, cx| {
                                            pane.set_discovery_reopen_label(
                                                i18n.t("settings_view.discovery.reopen"),
                                                cx,
                                            )
                                        });
                                        this.refresh_terminal_trigger_pane(location.pane_id, cx);
                                    }
                                });
                            }
                            DiscoveryLaunch::Ssh {
                                endpoint,
                                username: login,
                                allow_reuse_on_open,
                                asset_session,
                                session_identity,
                            } => {
                                if let Some(op) = &mcp {
                                    if !workspace.update(cx, |this, _| op.require_ssh(&this.public_mcp.state)).unwrap_or(false) {
                                        return;
                                    }
                                    op.set_stage("connecting");
                                }
                                let passphrase = if let Some(account) = source.ssh_preferences.passphrase_account(&source.id) {
                                    let store = secret_store.clone();
                                    match process.runtime.spawn_blocking(move || store.get_provider_key(&account)).await {
                                        Ok(Ok(Some(value))) => Some(value),
                                        _ => {
                                            if let Some(op) = &mcp { op.fail("The configured SSH credential is unavailable"); }
                                            let _ = workspace.update_in(cx, |this, _, cx| {
                                                if flow.current() {
                                                    this.report_discovery_open_error(i18n.t("settings_view.discovery.passphrase_unavailable"), cx);
                                                }
                                            });
                                            return;
                                        }
                                    }
                                } else {
                                    None
                                };
                                let _ = workspace.update_in(cx, |this, window, cx| {
                                    if !flow.current() {
                                        if let Some(op) = &mcp { op.fail("The discovery target is no longer available"); }
                                        return this.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
                                    }

                                    let request = DiscoverySshRequest {
                                        endpoint, login, allow_reuse_on_open, asset_session,
                                        session_identity, title, passphrase, reconnect_from, open_request,
                                        observer: mcp.as_ref().map(|op| {
                                            Arc::new(op.clone()) as Arc<dyn oxideterm_discovery::DiscoveryOpenObserver>
                                        }),
                                    };
                                    let (form, use_preset) = match this.plugin_entity.update(cx, |plugins, _| {
                                        flow.ssh_form(plugins, &this.connection_store, &source.ssh_preferences, request)
                                    }) {
                                        Ok(result) => result,
                                        Err(key) => {
                                            if let Some(op) = &mcp { op.fail("The discovery SSH configuration is unavailable"); }
                                            return this.report_discovery_open_error(i18n.t(key), cx);
                                        }
                                    };
                                    if use_preset {
                                        return this.connect_discovery_with_preset(form, window, cx);
                                    }
                                    if let Some(op) = &mcp {
                                        if this.public_discovery_prompt_busy(window, None, cx) {
                                            return op.fail("The workspace is busy with another prompt");
                                        }
                                        op.set_stage("waiting_for_user");
                                    }
                                    this.prepare_modal_interaction_boundary(cx);
                                    this.update_connection_form_state(cx, |state| {
                                        state.replace_with_new_form(form)
                                    });
                                    this.show_active_input_caret(cx);
                                    this.needs_active_pane_focus = false;
                                    window.focus(&this.focus_handle, cx);
                                    cx.notify();
                                });
                            }
                        }
                        return;
                    }
                }
            };
            if let Some(op) = &mcp {
                op.fail(match &failure {
                    DiscoveryFailure::Unavailable => "The discovery provider is unavailable",
                    DiscoveryFailure::StaleTarget => "The discovery target is no longer available",
                    DiscoveryFailure::PermissionDenied => "Access to the discovery provider is no longer available",
                    DiscoveryFailure::InvalidResponse => "The discovery provider returned an invalid launch",
                    DiscoveryFailure::Provider(_) => "The discovery provider could not prepare this target",
                });
            }
            let _ = workspace.update_in(cx, |this, _, cx| this.report_discovery_open_failure(failure, cx));
        });
        if let Some((pane, release)) = waiting_pane {
            cx.spawn(async move |_, cx| {
                let _release = release;
                open.await;
                let _ = pane.update(cx, |pane, cx| pane.clear_ssh_reconnect_waiting(cx));
            })
            .detach();
        } else {
            open.detach();
        }
    }

    pub(in crate::workspace) fn reconnect_discovery_terminal(
        &mut self,
        pane_id: PaneId,
        session: TerminalSessionId,
        config: LocalPtyConfig,
        cx: &mut Context<Self>,
    ) -> Result<SharedTerminalSession, DiscoveryFailure> {
        let pane = self
            .tab_host
            .read(cx)
            .terminal_pane_for_target(pane_id, session)
            .ok_or(DiscoveryFailure::StaleTarget)?;
        let old = pane.read(cx).shared_session();
        let next = pane
            .update(cx, |pane, cx| pane.reconnect_discovery_pty(config, cx))
            .map_err(|_| DiscoveryFailure::Unavailable)?;
        self.stop_public_mcp_recordings_for_session(session, cx);
        self.plugin_entity
            .update(cx, |plugins, _| plugins.release_discovery_terminal(&old));
        self.install_native_plugin_terminal_hooks(std::slice::from_ref(&pane), cx);
        Ok(next)
    }
}
