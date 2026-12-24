// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn configure_remote_shell_integration(
        &mut self,
        mode: RemoteShellIntegrationMode,
        awareness_enabled: bool,
        deferred: std::collections::BTreeMap<String, u32>,
    ) {
        self.remote_shell_integration
            .configure(mode, awareness_enabled);
        self.remote_shell_integration.set_deferred(deferred);
        if mode == RemoteShellIntegrationMode::Disabled || !awareness_enabled {
            for (_, (_, abort_handle)) in self.remote_shell_gate_tasks.drain() {
                abort_handle.abort();
            }
            self.remote_shell_integration.cancel_terminal_gates();
        }
    }

    pub fn remote_shell_integration_pending(&self) -> bool {
        self.remote_shell_integration.pending()
    }

    pub fn remote_shell_integration_confirm_snapshot(
        &self,
    ) -> Option<settings::RemoteShellIntegrationConfirmSnapshot> {
        self.remote_shell_integration.confirm_snapshot()
    }

    pub fn remote_shell_integration_confirm_open(&self) -> bool {
        self.remote_shell_integration.confirm_open()
    }

    pub fn remote_shell_integration_card_snapshot(
        &self,
        node_id: Option<&NodeId>,
    ) -> settings::RemoteShellIntegrationCardSnapshot {
        self.remote_shell_integration.card_snapshot(node_id)
    }

    pub fn open_remote_shell_integration_toolbar_confirm(&mut self, node_id: Option<NodeId>) {
        self.remote_shell_integration.open_toolbar_confirm(node_id);
    }

    pub fn toggle_remote_shell_integration_prompt_suppression(&mut self) {
        self.remote_shell_integration.toggle_prompt_suppression();
    }

    pub fn cancel_remote_shell_integration_confirm(&mut self) -> bool {
        self.remote_shell_integration.cancel_confirm()
    }

    pub fn accept_remote_shell_integration_confirm(
        &mut self,
    ) -> Option<(NodeId, settings::RemoteShellIntegrationConfirmSource)> {
        self.remote_shell_integration.accept_confirm()
    }

    pub fn remote_shell_integration_host_key(&self, node_id: &NodeId) -> Option<String> {
        let store = self.node_router.runtime_store();
        let mut route = Vec::new();
        for node in store.path_to_node(node_id).ok()? {
            let snapshot = store.snapshot(&node)?;
            if let Some(hops) = snapshot.config.proxy_chain.as_ref() {
                for hop in hops {
                    route.push((hop.host.clone(), hop.port, hop.username.clone()));
                }
            }
            route.push((
                snapshot.config.host,
                snapshot.config.port,
                snapshot.config.username,
            ));
        }
        // Only endpoint identity is persisted, never authentication or agent settings.
        serde_json::to_string(&route).ok()
    }

    pub fn start_remote_shell_integration_gate(
        &mut self,
        node_id: NodeId,
        force_install: bool,
    ) -> bool {
        use settings::RemoteShellIntegrationFailure;
        // The remote environment gate supplies HOME and the login shell, which
        // are unavailable when this profile disables post-connect detection.
        if self
            .node_router
            .node_runtime_snapshot(&node_id)
            .is_some_and(|snapshot| snapshot.config.disable_remote_env_detection)
        {
            return false;
        }
        if !force_install
            && self
                .remote_shell_integration_host_key(&node_id)
                .is_some_and(|key| self.remote_shell_integration.is_deferred(&key))
        {
            return false;
        }
        let Some(generation) = self
            .remote_shell_integration
            .begin_terminal_gate(&node_id, force_install)
        else {
            return false;
        };
        let mode = self.remote_shell_integration.deployment_mode();
        let router = self.node_router.clone();
        let result_tx = self.reconnect_worker_tx.clone();
        let task_node_id = node_id.clone();
        let task = self.task_runtime.spawn(async move {
            // The node owns this capability check independently from the
            // terminal pane, matching the IDE Agent deployment lifecycle.
            let result = async {
                let resolved = router
                    .resolve_connection(&task_node_id)
                    .await
                    .map_err(|_| RemoteShellIntegrationFailure::ConnectionUnavailable)?;
                // Detection starts only after the first visible Shell request,
                // preserving PAM, MOTD, and Last login output ordering.
                let mut remote_env = resolved.handle.remote_env();
                for _ in 0..80 {
                    if remote_env.is_some() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    remote_env = resolved.handle.remote_env();
                }
                let remote_env = remote_env.ok_or(RemoteShellIntegrationFailure::Integration(
                    oxideterm_terminal::RemoteShellIntegrationError::EnvironmentUnavailable,
                ))?;
                let sftp = router
                    .acquire_sftp(&task_node_id)
                    .await
                    .map_err(|_| RemoteShellIntegrationFailure::SftpUnavailable)?;
                let sftp = sftp.lock().await;
                let status =
                    oxideterm_terminal::inspect_remote_shell_integration(&sftp, Some(&remote_env))
                        .await
                        .map_err(RemoteShellIntegrationFailure::Integration)?;
                if should_install_remote_shell_integration(force_install, mode, status.state) {
                    oxideterm_terminal::install_remote_shell_integration(&sftp, Some(&remote_env))
                        .await
                        .map(|installed| (installed, Some(status.state)))
                        .map_err(RemoteShellIntegrationFailure::Integration)
                } else {
                    Ok((status, None))
                }
            }
            .await;
            let _ = result_tx.send(ReconnectWorkerResult::RemoteShellIntegrationGateFinished {
                node_id: task_node_id,
                generation,
                result,
            });
        });
        self.remote_shell_gate_tasks
            .insert(node_id, (generation, task.abort_handle()));
        true
    }

    pub fn start_remote_shell_integration_maintenance(
        &mut self,
        action: settings::RemoteShellIntegrationAction,
        node_id: NodeId,
    ) -> bool {
        use settings::RemoteShellIntegrationFailure;
        let Some(generation) = self
            .remote_shell_integration
            .begin_maintenance(action, node_id.clone())
        else {
            return false;
        };
        if let Some((_, _, abort_handle)) = self.remote_shell_maintenance_task.take() {
            abort_handle.abort();
        }
        let router = self.node_router.clone();
        let result_tx = self.reconnect_worker_tx.clone();
        let task_node_id = node_id.clone();
        let task = self.task_runtime.spawn(async move {
            let result = async {
                let resolved = router
                    .resolve_connection(&task_node_id)
                    .await
                    .map_err(|_| RemoteShellIntegrationFailure::ConnectionUnavailable)?;
                let remote_env = resolved.handle.remote_env();
                let sftp = router
                    .acquire_sftp(&task_node_id)
                    .await
                    .map_err(|_| RemoteShellIntegrationFailure::SftpUnavailable)?;
                let sftp = sftp.lock().await;
                match action {
                    settings::RemoteShellIntegrationAction::Inspect => {
                        oxideterm_terminal::inspect_remote_shell_integration(
                            &sftp,
                            remote_env.as_ref(),
                        )
                        .await
                    }
                    settings::RemoteShellIntegrationAction::Install => {
                        oxideterm_terminal::install_remote_shell_integration(
                            &sftp,
                            remote_env.as_ref(),
                        )
                        .await
                    }
                    settings::RemoteShellIntegrationAction::RemoveReference => {
                        oxideterm_terminal::remove_remote_shell_integration(
                            &sftp,
                            remote_env.as_ref(),
                            false,
                        )
                        .await
                    }
                    settings::RemoteShellIntegrationAction::RemoveAll => {
                        oxideterm_terminal::remove_remote_shell_integration(
                            &sftp,
                            remote_env.as_ref(),
                            true,
                        )
                        .await
                    }
                }
                .map_err(RemoteShellIntegrationFailure::Integration)
            }
            .await;
            let _ = result_tx.send(
                ReconnectWorkerResult::RemoteShellIntegrationMaintenanceFinished {
                    action,
                    node_id: task_node_id,
                    generation,
                    result,
                },
            );
        });
        self.remote_shell_maintenance_task = Some((node_id, generation, task.abort_handle()));
        true
    }
}
