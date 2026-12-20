// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{NewConnectionField, NewConnectionSelect, views::ConnectionsViews};
use oxideterm_connections::ConnectionStore;

pub trait ManagedKeyHost: Sized + 'static {
    fn key_store(&mut self) -> &mut ConnectionStore;
    fn key_views(&self) -> &ConnectionsViews;
    fn managed_keys_changed(&mut self, cx: &mut gpui::Context<Self>);

    fn generate_managed_key_for_connection_form(
        &mut self,
        target: NewConnectionSelect,
        algorithm: oxideterm_connections::SshKeyGenerationAlgorithm,
        cx: &mut gpui::Context<Self>,
    ) {
        let suggested_name = self
            .key_views()
            .flow
            .read(cx)
            .form
            .form
            .as_ref()
            .and_then(|form| {
                let label = match target {
                    NewConnectionSelect::JumpManagedKey => form
                        .jump_server_form
                        .as_ref()
                        .map(|jump| jump.host.trim())
                        .unwrap_or(""),
                    _ => {
                        let name = form.name.trim();
                        if !name.is_empty() {
                            name
                        } else {
                            form.host.trim()
                        }
                    }
                };
                (!label.is_empty()).then(|| label.to_string())
            });
        cx.spawn(async move |workspace, cx| {
            let generated = cx
                .background_executor()
                .spawn(async move {
                    oxideterm_connections::generate_openssh_keypair(algorithm, None, None)
                })
                .await;
            let _ = workspace.update(cx, |app, cx| {
                match generated.and_then(|material| {
                    app.key_store().create_generated_managed_ssh_key(
                        material.private_key,
                        suggested_name,
                        None,
                    )
                }) {
                    Ok(info) => {
                        app.managed_keys_changed(cx);
                        let key_id = info.id.clone();
                        app.key_views().flow.update(cx, |flow, cx| {
                            if let Some(form) = flow.form.form.as_mut() {
                                match target {
                                    NewConnectionSelect::ManagedKey => {
                                        form.managed_key_id = key_id;
                                        form.focused_field = NewConnectionField::ManagedKeyId;
                                    }
                                    NewConnectionSelect::StandaloneSftpSecondaryManagedKey => {
                                        form.standalone_sftp_secondary.managed_key_id = key_id;
                                        form.focused_field =
                                            NewConnectionField::StandaloneSftpSecondaryManagedKeyId;
                                    }
                                    NewConnectionSelect::JumpManagedKey => {
                                        if let Some(jump) = form.jump_server_form.as_mut() {
                                            jump.managed_key_id = key_id;
                                            form.focused_field =
                                                NewConnectionField::JumpManagedKeyId;
                                        }
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            }
                        });
                        app.key_views().notify_form_input(cx);
                        cx.notify();
                    }
                    Err(error) => {
                        app.key_views().flow.update(cx, |flow, cx| {
                            flow.set_form_feedback(None, Some(error.to_string()), cx);
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn show_deploy_dialog(
        &mut self,
        node_id: oxideterm_ssh::NodeId,
        node_title: String,
        saved_connection_id: Option<String>,
        router: &oxideterm_ssh::NodeRouter,
        privacy: bool,
        cx: &mut gpui::Context<Self>,
    ) {
        let meta = router.node_metadata(&node_id);
        let endpoint = meta.as_ref().map(|meta| {
            let raw = format!("{}@{}:{}", meta.username, meta.host, meta.port);
            if privacy {
                oxideterm_gpui_ui::mask_endpoint(&raw)
            } else {
                raw
            }
        });
        let title = if privacy {
            oxideterm_gpui_ui::mask_display_name(
                &node_title,
                meta.as_ref().map(|meta| meta.host.as_str()),
            )
        } else {
            node_title
        };
        let node_label = match endpoint {
            Some(endpoint) if endpoint != title => format!("{title} · {endpoint}"),
            _ => title,
        };

        let saved_connection_managed_key_id = saved_connection_id
            .as_deref()
            .and_then(|id| self.key_store().get(id))
            .and_then(|saved| saved.auth.managed_key_id().map(str::to_owned));
        let keys = self.key_store().managed_ssh_keys();
        self.key_views()
            .deploy_public_key_dialog
            .update(cx, |dialog, cx| {
                dialog.open(
                    crate::views::DeployPublicKeyDialogTarget {
                        node_id,
                        node_label,
                        saved_connection_id,
                        saved_connection_managed_key_id,
                        keys,
                    },
                    cx,
                );
            });
        cx.notify();
    }

    fn start_deploy_public_key(
        &mut self,
        node_id: oxideterm_ssh::NodeId,
        public_key: String,
        router: oxideterm_ssh::NodeRouter,
        runtime: std::sync::Arc<tokio::runtime::Runtime>,
        cx: &mut gpui::Context<Self>,
    ) {
        let node_id_for_task = node_id.clone();
        cx.spawn(async move |workspace, cx| {
            let join = runtime.spawn(async move {
                router
                    .deploy_public_key(&node_id_for_task, &public_key)
                    .await
            });
            let result = match join.await {
                Ok(Ok(outcome)) => Ok(outcome),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            let _ = workspace.update(cx, |app, cx| {
                app.key_views()
                    .deploy_public_key_dialog
                    .update(cx, |dialog, cx| {
                        dialog.finish_deploy(&node_id, result, cx);
                    });
                cx.notify();
            });
        })
        .detach();
    }

    fn generate_managed_key_for_deploy_dialog(
        &mut self,
        algorithm: oxideterm_connections::SshKeyGenerationAlgorithm,
        cx: &mut gpui::Context<Self>,
    ) {
        cx.spawn(async move |workspace, cx| {
            let generated = cx
                .background_executor()
                .spawn(async move {
                    oxideterm_connections::generate_openssh_keypair(algorithm, None, None)
                })
                .await;
            let _ = workspace.update(cx, |app, cx| {
                let outcome = generated
                    .and_then(|material| {
                        app.key_store().create_generated_managed_ssh_key(
                            material.private_key,
                            None,
                            None,
                        )
                    })
                    .map(|info| {
                        app.managed_keys_changed(cx);
                        (app.key_store().managed_ssh_keys(), info.id)
                    })
                    .map_err(|error| error.to_string());
                app.key_views()
                    .deploy_public_key_dialog
                    .update(cx, |dialog, cx| {
                        dialog.finish_generate(outcome, cx);
                    });
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_saved_connection_to_managed_key(
        &mut self,
        connection_id: String,
        key_id: String,
        cx: &mut gpui::Context<Self>,
    ) {
        let outcome = self
            .key_store()
            .set_connection_managed_ssh_key(&connection_id, &key_id)
            .map(|_| {
                self.managed_keys_changed(cx);
            })
            .map_err(|error| error.to_string());
        self.key_views()
            .deploy_public_key_dialog
            .update(cx, |dialog, cx| {
                dialog.finish_switch_auth(key_id, outcome, cx);
            });
        cx.notify();
    }
}
