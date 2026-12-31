use gpui::{Context, Window};
use oxideterm_connections::SecretString;
use oxideterm_ssh::{AuthMethod, NodeId, SshPasswordPrompt, SshPasswordResponse, SshPromptError};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use super::{SshConnectionWorkerResult, kbi_dialog::NativeSshPromptSender};
use crate::workspace::{TerminalNoticeVariant, WorkspaceApp};

pub(in crate::workspace) use oxideterm_gpui_connections::saved_auth::{
    SavedAuthSaveTarget, SavedPasswordTarget,
};
use oxideterm_gpui_connections::{launch::AuthReceipt, saved_auth::saved_password_target};
use oxideterm_gpui_ssh_runtime::nodes::PendingAuthSave;

impl WorkspaceApp {
    pub(in crate::workspace) fn record_profile_usage(
        &mut self,
        kind: oxideterm_connections::UsageKind,
        id: String,
        cx: &mut Context<Self>,
    ) {
        self.session_retention.recent_profiles.insert((kind, id));
        self.queue_ssh_open_writes(Vec::new(), false, cx);
    }

    pub(in crate::workspace) fn queue_ssh_open_writes(
        &mut self,
        used: Vec<(NodeId, String)>,
        tree: bool,
        cx: &mut Context<Self>,
    ) {
        if used.is_empty() && !tree && self.session_retention.recent_profiles.is_empty() {
            return;
        }
        let scheduled = self.tab_host.update(cx, |host, _| {
            host.ssh_usage.extend(used);
            host.ssh_tree_dirty |= tree;
            host.ssh_flush_task.is_some()
        });
        if scheduled {
            return;
        }
        // A fixed window bounds the delay even if new opens keep arriving.
        let task = cx.spawn(async move |weak, cx| {
            gpui::Timer::after(std::time::Duration::from_millis(120)).await;
            let _ = weak.update(cx, |workspace, cx| {
                use oxideterm_connections::UsageKind;
                let refresh_sync =
                    workspace
                        .session_retention
                        .recent_profiles
                        .iter()
                        .any(|(kind, _)| {
                            matches!(
                                kind,
                                UsageKind::Serial
                                    | UsageKind::Desktop
                                    | UsageKind::Container
                                    | UsageKind::Ble
                            )
                        });
                let tree = workspace.drain_ssh_writes(cx);
                if refresh_sync {
                    workspace.queue_cloud_sync_dirty_refresh(cx);
                }
                let usage = workspace.session_retention.usage_writer.clone();
                cx.background_executor()
                    .spawn(async move {
                        if let Err(error) = usage.flush() {
                            tracing::warn!(%error,"failed to persist connection usage");
                        }
                    })
                    .detach();
                if tree {
                    let writer = workspace.session_retention.tree_writer.clone();
                    cx.background_executor()
                        .spawn(async move { writer.flush() })
                        .detach();
                }
            });
        });
        self.tab_host
            .update(cx, |host, _| host.ssh_flush_task = Some(task));
    }

    pub(in crate::workspace) fn flush_ssh_open_writes(&mut self, cx: &mut gpui::App) -> bool {
        self.drain_ssh_writes(cx);
        let usage = self.session_retention.usage_writer.flush();
        if let Err(error) = &usage {
            tracing::warn!(%error,"failed to flush connection usage");
        }
        let standalone = self.standalone_connections.flush();
        self.session_retention.tree_writer.flush() && standalone && usage.is_ok()
    }

    fn drain_ssh_writes(&mut self, cx: &mut gpui::App) -> bool {
        let (used, tree) = self.tab_host.update(cx, |host, _| {
            host.ssh_flush_task = None;
            (
                std::mem::take(&mut host.ssh_usage),
                std::mem::take(&mut host.ssh_tree_dirty),
            )
        });
        self.mark_saved_connections_used(&used);
        tree && self.enqueue_session_tree_snapshot()
    }

    pub(in crate::workspace) fn mark_saved_connections_used(
        &mut self,
        opened: &[(NodeId, String)],
    ) {
        let profiles = std::mem::take(&mut self.session_retention.recent_profiles);
        if opened.is_empty() && profiles.is_empty() {
            return;
        }
        // Only carry existing consent across our own timestamp changes.
        let refresh = opened
            .iter()
            .filter(|(node_id, id)| {
                self.ssh_nodes
                    .get(node_id)
                    .and_then(|node| node.pending_auth_save_target.as_ref())
                    .is_some_and(|pending| {
                        self.connection_store
                            .get(id)
                            .is_some_and(|connection| pending.target.is_current(connection))
                    })
            })
            .collect::<Vec<_>>();
        if !matches!(
            self.connection_store.queue_usage(
                opened.iter().map(|(_, id)| id.as_str()),
                &profiles,
                &self.session_retention.usage_writer
            ),
            Ok(true)
        ) {
            return;
        }
        for (node_id, id) in refresh {
            if let Some(connection) = self.connection_store.get(id)
                && let Some(pending) = self
                    .ssh_nodes
                    .get_mut(node_id)
                    .and_then(|node| node.pending_auth_save_target.as_mut())
            {
                pending.target = SavedAuthSaveTarget::new(connection);
            }
        }
    }

    pub(in crate::workspace) fn arm_saved_auth_save(
        &mut self,
        node_id: &NodeId,
        target: Option<SavedAuthSaveTarget>,
        cx: &mut Context<Self>,
    ) {
        // Live nodes retain their own credentials. A later form cannot attach
        // consent to a handshake already running for another launch.
        if !oxideterm_session_adapter::routes::saved_node_can_refresh_credentials(
            &self.node_router,
            node_id,
        ) || self
            .workspace_runtime
            .read(cx)
            .node_has_in_flight_connection(node_id)
        {
            if target.is_some() {
                self.notify_unconfirmed_credentials(cx);
            }
            return;
        }
        if let Some(node) = self.ssh_nodes.get_mut(node_id) {
            node.pending_auth_save_target = target.map(|target| PendingAuthSave {
                target,
                receipt: None,
            });
        }
    }

    pub(in crate::workspace) fn discard_unstarted_auth_save(&mut self, node_id: &NodeId) {
        if let Some(node) = self.ssh_nodes.get_mut(node_id) {
            let _ = node
                .pending_auth_save_target
                .take_if(|pending| pending.receipt.is_none());
        }
    }

    pub(super) fn notify_unconfirmed_credentials(&mut self, cx: &mut Context<Self>) {
        self.push_command_palette_toast(
            self.i18n.t("ssh.form.credentials_unconfirmed"),
            None,
            TerminalNoticeVariant::Warning,
            cx,
        );
    }

    pub(in crate::workspace) fn save_confirmed_connection_auth(
        &mut self,
        node_id: &NodeId,
        authenticated_connection_id: &str,
        receipt: &AuthReceipt,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.ssh_nodes.get_mut(node_id) else {
            return;
        };
        let Some(pending) = node.pending_auth_save_target.take_if(|pending| {
            pending
                .receipt
                .as_ref()
                .is_some_and(|armed| armed.same_attempt(receipt))
        }) else {
            return;
        };
        let confirmed = receipt.confirmed();
        if !confirmed {
            self.notify_unconfirmed_credentials(cx);
            return;
        }
        let Some(snapshot) = self.node_router.node_runtime_snapshot(node_id) else {
            return;
        };
        let saved = SavedAuthSaveTarget::persist_confirmed_auth(
            &mut Some(pending.target),
            &mut self.connection_store,
            snapshot.config,
            snapshot.connection_id.as_deref(),
            authenticated_connection_id,
            confirmed,
        );
        if saved == Some(true) {
            self.queue_cloud_sync_dirty_refresh(cx);
            self.push_command_palette_toast(
                self.i18n.t("ssh.form.credentials_saved"),
                None,
                TerminalNoticeVariant::Success,
                cx,
            );
        } else {
            tracing::warn!("Unable to save confirmed SSH authentication information");
            self.push_command_palette_toast(
                self.i18n.t("ssh.form.save_credentials_failed"),
                None,
                TerminalNoticeVariant::Error,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn open_password_prompt(
        &mut self,
        node_id: Option<NodeId>,
        prompt: SshPasswordPrompt,
        response_tx: oneshot::Sender<Result<SshPasswordResponse, SshPromptError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = node_id.and_then(|node_id| {
            let node = self.node_router.node_metadata(&node_id)?;
            if node.host != prompt.host
                || node.port != prompt.port
                || node.username != prompt.username
            {
                return None;
            }
            let saved_id = node.origin.saved_connection_id().or_else(|| {
                self.ssh_nodes
                    .get(&node_id)
                    .and_then(|node| node.saved_connection_id.as_deref())
            })?;
            let connection = self.connection_store.get(saved_id)?;
            saved_password_target(connection, node_id, &node.origin, prompt.clone())
        });
        let tx = self.ssh_worker_sender(cx);
        let on_authenticated = target.map(|target| {
            Box::new(move |password| {
                // The completed authentication transfers its only pending secret owner to UI persistence.
                let _ =
                    tx.send(SshConnectionWorkerResult::PasswordAuthenticated { target, password });
            }) as Box<dyn FnOnce(Zeroizing<String>) + Send>
        });
        let opened = self.connections.flow.update(cx, |flow, cx| {
            flow.open_keyboard_interactive_challenge(
                prompt.challenge(),
                NativeSshPromptSender::Password {
                    response_tx,
                    on_authenticated,
                },
                cx,
            )
        });
        if opened {
            self.prepare_modal_interaction_boundary(cx);
            self.show_active_input_caret(cx);
            self.needs_active_pane_focus = false;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    pub(super) fn save_authenticated_prompt_password(
        &mut self,
        target: SavedPasswordTarget,
        password: Zeroizing<String>,
        cx: &mut Context<Self>,
    ) {
        let secret = SecretString::from(password);
        let saved = target.persist(&mut self.connection_store, &secret);
        if !saved {
            // Storage errors can contain protected-store paths; only a fixed message reaches diagnostics.
            tracing::warn!("Unable to save authenticated SSH prompt password");
            self.push_command_palette_toast(
                self.i18n.t("ssh.kbi.save_password_failed"),
                None,
                TerminalNoticeVariant::Error,
                cx,
            );
            return;
        }
        if let Some(connection) = self.connection_store.get(&target.connection_id) {
            for node in self.ssh_nodes.values_mut() {
                if let Some(pending) = node.pending_auth_save_target.as_mut() {
                    pending
                        .target
                        .refresh_after_password_save(&target, connection);
                }
            }
        }
        if let Some(mut node) = self.node_router.node_runtime_snapshot(&target.node_id)
            && node.config.host == target.prompt.host
            && node.config.port == target.prompt.port
            && node.config.username == target.prompt.username
        {
            // Reconnect and additional terminals read the node-owned credential, not the old prompt policy.
            let auth = match &mut node.config.auth {
                AuthMethod::KerberosPreferred { fallback, .. } => fallback.as_mut(),
                auth => auth,
            };
            if matches!(auth, AuthMethod::Password { prompt: true, .. }) {
                *auth = AuthMethod::password_secret(secret.into_zeroizing());
                self.node_router
                    .upsert_node_with_origin(target.node_id, node.config, node.origin);
            }
        }
        self.queue_cloud_sync_dirty_refresh(cx);
        self.push_command_palette_toast(
            self.i18n.t("ssh.kbi.password_saved"),
            None,
            TerminalNoticeVariant::Success,
            cx,
        );
        cx.notify();
    }
}
