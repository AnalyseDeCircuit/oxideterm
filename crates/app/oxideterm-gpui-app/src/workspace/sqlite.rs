// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_database::{
    SqliteHostRequest, SqliteWorkbenchEntity, SqliteWorkbenchView, SqliteWorkspaceEnvironment,
};
use oxideterm_gpui_settings_view::components::settings_mono_font_family;
use oxideterm_gpui_sftp::{SftpPane, SftpRemoteId, native::SftpRoutes};
use oxideterm_sftp::{SftpFileEntry, SftpFileType};
use oxideterm_sqlite::{
    DatabaseWorker, OpenedDatabase, SnapshotDir, SqliteDatabase, SqliteOpenMode,
};
use std::collections::HashMap;
use std::path::PathBuf;

pub(in crate::workspace) struct SqliteWorkbenchHandle {
    pub entity: Entity<SqliteWorkbenchEntity>,
    pub views: HashMap<TabId, Entity<SqliteWorkbenchView>>,
    pub _subscription: Subscription,
}

impl SqliteWorkbenchHandle {
    pub fn new(
        tokens: ThemeTokens,
        i18n: I18n,
        mono_font: SharedString,
        window_handle: gpui::AnyWindowHandle,
        cx: &mut Context<WorkspaceApp>,
    ) -> Self {
        let env = SqliteWorkspaceEnvironment {
            tokens,
            i18n,
            mono_font,
            has_background: false,
        };
        let path = default_settings_path().with_file_name("sqlite-snippets.json");
        let snippets = oxideterm_sqlite::SqlSnippetStore::load(path).unwrap_or_else(|_| {
            tracing::warn!("SQLite snippets unavailable; using an in-memory library");
            oxideterm_sqlite::SqlSnippetStore::in_memory()
        });
        let entity = cx.new(|_| SqliteWorkbenchEntity::new(env).with_snippet_store(snippets));
        let subscription =
            cx.subscribe(&entity, move |this, _, request: &SqliteHostRequest, cx| {
                this.handle_sqlite_host_request(request.clone(), window_handle, cx);
            });
        Self {
            entity,
            views: HashMap::new(),
            _subscription: subscription,
        }
    }
}

impl WorkspaceApp {
    fn sqlite_environment(&self) -> SqliteWorkspaceEnvironment {
        SqliteWorkspaceEnvironment {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            has_background: self.background_surface_active("sqlite"),
        }
    }

    pub(in crate::workspace) fn browse_sqlite_file_for_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = self.i18n.t("sqlite.open_database");
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let window_handle = window.window_handle();
        cx.spawn(async move |workspace, cx| {
            let Some(Ok(Some(paths))) = receiver.await.ok() else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = cx.update_window(window_handle, |_, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.connections.flow.update(cx, |flow, cx| {
                        if let Some(form) = flow.form.form.as_mut() {
                            form.sqlite_path = path.display().to_string();
                            if form.name.trim().is_empty()
                                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                            {
                                form.name = stem.to_string();
                            }
                            form.error = None;
                            cx.notify();
                        }
                    });
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn create_sqlite_file_for_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&dir, Some("database.db"));
        let window_handle = window.window_handle();
        cx.spawn(async move |workspace, cx| {
            let Some(Ok(Some(mut path))) = receiver.await.ok() else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("db");
            }
            let output = path.clone();
            if let Err(err) = cx
                .background_executor()
                .spawn(async move { SqliteDatabase::create(&output).map(drop) })
                .await
            {
                let _ = workspace.update(cx, |this, cx| {
                    this.push_sqlite_notice(err.to_string(), TerminalNoticeVariant::Error, cx)
                });
                return;
            }
            let _ = cx.update_window(window_handle, |_, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.connections.flow.update(cx, |flow, cx| {
                        if let Some(form) = flow.form.form.as_mut() {
                            form.sqlite_path = path.display().to_string();
                            form.sqlite_read_only = false;
                            if form.name.trim().is_empty()
                                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                            {
                                form.name = stem.to_string();
                            }
                            form.error = None;
                            cx.notify();
                        }
                    });
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn open_sqlite_from_form(
        &mut self,
        plan: oxideterm_gpui_connections::submission::SqliteFormSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = PathBuf::from(plan.path());
        let display_name = plan.display_name();
        let mode = if plan.read_only() {
            SqliteOpenMode::ReadOnly
        } else {
            SqliteOpenMode::ReadWrite
        };
        let launch = plan.launch;
        let saved_id = match self.connections.flow.update(cx, |flow, cx| {
            flow.persist_sqlite_form(plan, &mut self.connection_store, cx)
        }) {
            Ok(id) => id,
            Err(error) => {
                self.connections.flow.update(cx, |flow, cx| {
                    flow.set_local_form_error(error.to_string(), cx);
                });
                return;
            }
        };
        self.close_new_connection_form(window, cx);
        if launch {
            self.open_sqlite_tab_with_origin(
                path,
                Some(display_name),
                mode,
                None,
                None,
                saved_id,
                None,
                window,
                cx,
            );
        } else {
            let env = self.sqlite_environment();
            self.sqlite.entity.update(cx, |state, cx| {
                state.sync_environment(env, cx);
            });
            cx.notify();
        }
    }

    pub(in crate::workspace) fn open_saved_sqlite_profile(
        &mut self,
        profile_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self
            .connection_store
            .get_sqlite_profile(profile_id)
            .cloned()
        else {
            return;
        };

        let mode = if profile.read_only {
            SqliteOpenMode::ReadOnly
        } else {
            SqliteOpenMode::ReadWrite
        };
        self.open_sqlite_tab_with_origin(
            PathBuf::from(&profile.path),
            Some(profile.name),
            mode,
            None,
            None,
            Some(profile.id),
            None,
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn open_sqlite_file_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sqlite_file_picker_for_window(window.window_handle(), cx);
    }

    fn open_sqlite_file_picker_for_window(
        &mut self,
        window_handle: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let prompt = self.i18n.t("sqlite.open_database");
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |workspace, cx| {
            let Some(Ok(Some(paths))) = receiver.await.ok() else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_sqlite_tab(path, None, SqliteOpenMode::ReadOnly, window, cx);
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn create_sqlite_database_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_sqlite_database_picker_for_window(window.window_handle(), cx);
    }

    fn create_sqlite_database_picker_for_window(
        &mut self,
        window_handle: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&dir, Some("database.db"));
        cx.spawn(async move |workspace, cx| {
            let Some(Ok(Some(mut path))) = receiver.await.ok() else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("db");
            }
            let output = path.clone();
            if let Err(err) = cx
                .background_executor()
                .spawn(async move { SqliteDatabase::create(&output).map(drop) })
                .await
            {
                let _ = workspace.update(cx, |this, cx| {
                    this.push_sqlite_notice(err.to_string(), TerminalNoticeVariant::Error, cx)
                });
                return;
            }
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_sqlite_tab(path, None, SqliteOpenMode::ReadWrite, window, cx);
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn open_local_sqlite_preview_active_window(
        &mut self,
        path: PathBuf,
        display_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(window_handle) = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next())
        else {
            return;
        };
        cx.spawn(async move |workspace, cx| {
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_sqlite_tab(
                        path,
                        Some(display_name),
                        SqliteOpenMode::ReadOnly,
                        window,
                        cx,
                    );
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn open_ide_sqlite_snapshot_active_window(
        &mut self,
        node_id: &NodeId,
        snapshot_dir: oxideterm_ide_fs::IdeSqliteSnapshotDir,
        local_path: PathBuf,
        file_name: String,
        is_shell_ide: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(temp_dir) = snapshot_dir.take() else {
            return;
        };
        let snapshot_dir = SnapshotDir::new(temp_dir);
        let source_badge = if is_shell_ide {
            "Shell IDE".to_string()
        } else {
            let host = self
                .ssh_nodes
                .get(node_id)
                .map(|node| node.title.clone())
                .unwrap_or_else(|| "SSH".to_string());
            format!("IDE · {host}")
        };
        let Some(window_handle) = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next())
        else {
            return;
        };
        cx.spawn(async move |workspace, cx| {
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_sqlite_tab_with_origin(
                        local_path,
                        Some(file_name),
                        SqliteOpenMode::ReadOnly,
                        Some(source_badge),
                        Some(snapshot_dir),
                        None,
                        None,
                        window,
                        cx,
                    );
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn open_sftp_file_in_sqlite_active_window(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        cx: &mut Context<Self>,
    ) {
        let Some(window_handle) = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next())
        else {
            return;
        };
        let file = file.clone();
        cx.spawn(async move |workspace, cx| {
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_sftp_file_in_sqlite(pane, &file, window, cx);
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn open_sftp_file_in_sqlite(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if file.file_type == SftpFileType::Directory {
            return;
        }
        if pane == SftpPane::Local {
            self.open_sqlite_tab(
                PathBuf::from(&file.path),
                Some(file.name.clone()),
                SqliteOpenMode::ReadOnly,
                window,
                cx,
            );
            return;
        }

        let Some(remote_id) = self.visible_sftp_remote_id(cx) else {
            return;
        };
        let Some(backend) = self.sftp_pane_backend(pane, &remote_id, cx) else {
            self.push_sqlite_notice(
                self.i18n.t("sftp.preview.network_error"),
                TerminalNoticeVariant::Error,
                cx,
            );
            return;
        };

        let remote_label = match &remote_id {
            SftpRemoteId::Node(node_id) => self
                .ssh_nodes
                .get(node_id)
                .map(|node| node.title.clone())
                .unwrap_or_else(|| "SSH".to_string()),
            _ => "SFTP".to_string(),
        };
        let remote_path = file.path.clone();
        let file_name = file.name.clone();
        let safe_name = oxideterm_sftp::sanitize_external_edit_filename(&file_name);
        let route_lease = self.lease_elevation_consumer(&remote_id);
        let window_handle = window.window_handle();
        let runtime = self.forwarding_runtime.clone();

        self.push_sqlite_notice(
            self.i18n
                .t("sqlite.notify.downloading_remote")
                .replace("{{name}}", &file_name),
            TerminalNoticeVariant::Default,
            cx,
        );

        let wal_notice = self.i18n.t("file_preview.sqlite_snapshot_required");
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(SnapshotDir, PathBuf), String>>();
        runtime.spawn(async move {
            // Keep the SSH consumer lease alive for the duration of the download.
            let _lease = route_lease;
            let result = async {
                let session_tag = format!("sqlite-{}", uuid::Uuid::new_v4());
                let temp_dir = oxideterm_sftp::create_secure_edit_dir(&session_tag)
                    .map_err(|err| err.to_string())?;
                let temp_dir = SnapshotDir::new(temp_dir);
                let local_path = temp_dir.path().join(&safe_name);
                let active_sftp = backend.acquire_transfer_sftp().await?;
                // SFTP cannot take a SQLite lock. Reject live journal files and changes
                // during transfer rather than pairing unrelated main/WAL generations.
                let check = || async {
                    let main = active_sftp
                        .stat(&remote_path)
                        .await
                        .map_err(|e| e.to_string())?;
                    if !active_sftp
                        .sqlite_snapshot_ready(&main.path)
                        .await
                        .map_err(|e| e.to_string())?
                    {
                        return Err(wal_notice.clone());
                    }
                    Ok::<_, String>((main.path, main.size, main.modified))
                };
                let before = check().await?;
                oxideterm_sftp::download_file_for_external_edit(
                    &active_sftp,
                    &remote_path,
                    &local_path,
                    oxideterm_sftp::SFTP_EXTERNAL_EDIT_MAX_BYTES,
                )
                .await
                .map_err(|e| e.to_string())?;
                if check().await? != before
                    || std::fs::metadata(&local_path)
                        .map_err(|err| err.to_string())?
                        .len()
                        != before.1
                {
                    return Err(wal_notice);
                }
                Ok((temp_dir, local_path))
            }
            .await;
            let _ = tx.send(result);
        });

        cx.spawn(async move |workspace, cx| {
            let Ok(download_res) = rx.await else {
                return;
            };
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| match download_res {
                    Ok((temp_dir, local_path)) => {
                        let source_badge = format!("SFTP · {remote_label}");
                        this.open_sqlite_tab_with_origin(
                            local_path,
                            Some(file_name),
                            SqliteOpenMode::ReadOnly,
                            Some(source_badge),
                            Some(temp_dir),
                            None,
                            None,
                            window,
                            cx,
                        );
                    }
                    Err(error) => {
                        this.push_sqlite_notice(error, TerminalNoticeVariant::Error, cx);
                    }
                });
            });
        })
        .detach();
    }

    fn push_sqlite_notice(&self, title: String, variant: TerminalNoticeVariant, cx: &App) {
        self.push_workspace_notice(
            TerminalNotice {
                title,
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }

    pub(in crate::workspace) fn mount_database_backend_tab(
        &mut self,
        tab_id: TabId,
        title: String,
        source_badge: Option<String>,
        backend: Arc<dyn oxideterm_db_core::DatabaseBackend>,
        cx: &mut Context<Self>,
    ) {
        self.sqlite.entity.update(cx, |state, cx| {
            state.open_backend_session(tab_id, title.clone(), source_badge, backend, cx);
        });
        let env = self.sqlite_environment();
        self.sqlite.entity.update(cx, |state, cx| {
            state.sync_environment(env, cx);
        });
        let entity = self.sqlite.entity.clone();
        let view = cx.new(|cx| SqliteWorkbenchView::new(tab_id, entity, cx));
        self.sqlite.views.insert(tab_id, view);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::Sqlite,
                title,
                title_source: TabTitleSource::Static,
                root_pane: None,
                active_pane_id: None,
            },
            cx,
        );
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        cx.notify();
    }

    pub(in crate::workspace) fn open_sqlite_tab(
        &mut self,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sqlite_tab_with_origin(
            path,
            display_name,
            mode,
            None,
            None,
            None,
            None,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::workspace) fn open_sqlite_tab_with_origin(
        &mut self,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        remote_source_label: Option<String>,
        temp_cleanup_dir: Option<SnapshotDir>,
        profile_id: Option<String>,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = window.window_handle();
        cx.spawn(async move |workspace, cx| {
            let result = DatabaseWorker::open(path.clone(), mode, temp_cleanup_dir).await;
            let _ = cx.update_window(handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| match result {
                    Ok(opened) => {
                        if let Some(ref attempt_id) = connection_attempt_id
                            && !this
                                .standalone_connections
                                .is_connecting_attempt(attempt_id)
                        {
                            return;
                        }
                        this.mount_sqlite_tab(
                            path,
                            display_name,
                            mode,
                            remote_source_label,
                            opened,
                            profile_id,
                            connection_attempt_id,
                            window,
                            cx,
                        );
                    }
                    Err(e) => {
                        if let Some(attempt_id) = connection_attempt_id {
                            this.standalone_connections.mark_attempt_error(&attempt_id);
                            this.sync_session_retention(cx);
                        }
                        this.push_sqlite_notice(format!("{e:#}"), TerminalNoticeVariant::Error, cx)
                    }
                });
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn mount_sqlite_tab(
        &mut self,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        remote_source_label: Option<String>,
        opened: OpenedDatabase,
        profile_id: Option<String>,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_local = remote_source_label.is_none();
        let tab_id = self.alloc_tab_id(cx);
        let title = display_name.clone().unwrap_or_else(|| {
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("SQLite")
                .to_string()
        });
        let resolved_profile_id = if is_local {
            profile_id.or_else(|| {
                self.connection_store
                    .sqlite_profiles()
                    .iter()
                    .find(|p| {
                        std::path::Path::new(&p.path) == path
                            && p.name == title
                            && p.read_only == (mode == SqliteOpenMode::ReadOnly)
                    })
                    .map(|p| p.id.clone())
            })
        } else {
            None
        };
        self.sqlite.entity.update(cx, |state, cx| {
            state.open_tab_with_origin(
                tab_id,
                path.clone(),
                display_name.clone(),
                mode,
                remote_source_label.clone(),
                opened,
                cx,
            )
        });
        if let Some(id) = resolved_profile_id.as_ref() {
            self.record_profile_usage(oxideterm_connections::UsageKind::Sqlite, id.clone(), cx);
        }
        let env = self.sqlite_environment();
        self.sqlite.entity.update(cx, |state, cx| {
            state.sync_environment(env, cx);
        });
        let entity = self.sqlite.entity.clone();
        let view = cx.new(|cx| SqliteWorkbenchView::new(tab_id, entity, cx));
        self.sqlite.views.insert(tab_id, view);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::Sqlite,
                title: title.clone(),
                title_source: TabTitleSource::Static,
                root_pane: None,
                active_pane_id: None,
            },
            cx,
        );
        let surface = standalone_connections::StandaloneConnectionSurface::Sqlite(tab_id);
        if let Some(attempt_id) = connection_attempt_id {
            self.standalone_connections
                .bind_surface_for_attempt(&attempt_id, surface);
        } else {
            let read_only = mode == SqliteOpenMode::ReadOnly;
            let launch = match resolved_profile_id {
                Some(profile_id) => {
                    standalone_connections::StandaloneConnectionLaunch::SavedSqlite {
                        profile_id,
                        path,
                        read_only,
                    }
                }
                None => standalone_connections::StandaloneConnectionLaunch::Sqlite {
                    path,
                    read_only,
                    remote_source_label,
                },
            };
            self.standalone_connections.insert(
                standalone_connections::StandaloneConnectionKind::Sqlite,
                title,
                launch,
                surface,
            );
        }
        self.sync_session_retention(cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        self.reveal_active_tab(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn guard_sqlite_close(
        &mut self,
        id: TabId,
        detached: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sqlite.entity.read(cx).tab_has_unsaved_changes(id) {
            return false;
        }
        let handle = window.window_handle();
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            &self.i18n.t("sqlite.work.discard"),
            None,
            &[
                gpui::PromptButton::cancel(self.i18n.t("common.actions.cancel")),
                gpui::PromptButton::new(self.i18n.t("sqlite.edits.discard")),
            ],
            cx,
        );
        cx.spawn(async move |workspace, cx| {
            if let Ok(1) = prompt.await {
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        if detached {
                            if this
                                .tab_host
                                .read(cx)
                                .detached_window_handle(id)
                                .is_some_and(|h| h.window_id() == handle.window_id())
                            {
                                window.remove_window();
                            }
                        } else if let Some(index) = this.tabs(cx).iter().position(|t| t.id == id) {
                            this.close_checked_tab_at_index(index, window, cx);
                        }
                    });
                });
            }
        })
        .detach();
        true
    }

    pub(in crate::workspace) fn close_sqlite_tab(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        self.sqlite.views.remove(&tab_id);
        self.sqlite.entity.update(cx, |state, cx| {
            state.close_tab(tab_id, cx);
        });
    }

    pub(in crate::workspace) fn handle_sqlite_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.active_content_tab(cx) else {
            return false;
        };
        if tab.kind != TabKind::Sqlite {
            return false;
        }
        let Some(view) = self.sqlite.views.get(&tab.id).cloned() else {
            return false;
        };
        view.update(cx, |v, cx| v.handle_key_down(event, window, cx))
    }

    pub(in crate::workspace) fn render_sqlite_surface(
        &mut self,
        tab_id: TabId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let env = self.sqlite_environment();
        self.sqlite.entity.update(cx, |state, cx| {
            state.sync_environment(env, cx);
        });
        if let Some(view) = self.sqlite.views.get(&tab_id) {
            return view.clone().into_any_element();
        }
        let entity = self.sqlite.entity.clone();
        let view = cx.new(|cx| SqliteWorkbenchView::new(tab_id, entity, cx));
        self.sqlite.views.insert(tab_id, view.clone());
        view.into_any_element()
    }

    fn handle_sqlite_host_request(
        &mut self,
        request: SqliteHostRequest,
        window_handle: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        match request {
            SqliteHostRequest::PickCompareDbFile { tab_id } => {
                self.pick_sqlite_input(
                    "sqlite.compare.select_target",
                    move |state, path, cx| state.set_compare_target_db(tab_id, path, cx),
                    cx,
                );
            }
            SqliteHostRequest::SaveTextFile {
                tab_id,
                suggested_name,
                content,
            } => {
                self.save_sqlite_output(
                    tab_id,
                    suggested_name,
                    move |path| {
                        Ok(oxideterm_atomic_file::durable_write(
                            &path,
                            content.as_bytes(),
                        )?)
                    },
                    cx,
                );
            }
            SqliteHostRequest::SaveQueryFile {
                tab_id,
                inner_id,
                path,
                suggested_name,
                content,
            } => {
                self.save_sqlite_query_file(tab_id, inner_id, path, suggested_name, content, cx);
            }
            SqliteHostRequest::OpenQueryFile { tab_id } => {
                self.open_sqlite_query_file(tab_id, cx);
            }
            SqliteHostRequest::ExportChartPng {
                tab_id,
                suggested_name,
                data,
                config,
            } => {
                self.save_sqlite_output(
                    tab_id,
                    suggested_name,
                    move |path| oxideterm_sqlite::export_chart_png(&data, &config, 960, 560, &path),
                    cx,
                );
            }
            SqliteHostRequest::PickImportFile {
                tab_id,
                default_table,
            } => {
                self.pick_sqlite_input(
                    "sqlite.import.title",
                    move |state, path, cx| {
                        state.open_import_preview(tab_id, path, default_table, cx);
                    },
                    cx,
                );
            }
            SqliteHostRequest::PickRestoreSqlFile { tab_id } => {
                self.pick_sqlite_input(
                    "sqlite.restore.title",
                    move |state, path, cx| {
                        state.run_restore_sql(tab_id, path, cx);
                    },
                    cx,
                );
            }
            SqliteHostRequest::Notify { message, is_error } => {
                self.push_sqlite_notice(
                    message,
                    if is_error {
                        TerminalNoticeVariant::Error
                    } else {
                        TerminalNoticeVariant::Success
                    },
                    cx,
                );
            }
            SqliteHostRequest::OpenPath {
                path,
                display_name,
                mode,
            } => {
                cx.spawn(async move |workspace, cx| {
                    let _ = cx.update_window(window_handle, |_, window, cx| {
                        let _ = workspace.update(cx, |this, cx| {
                            this.open_sqlite_tab(path, display_name, mode, window, cx);
                        });
                    });
                })
                .detach();
            }
            SqliteHostRequest::ExportFile {
                tab_id,
                table,
                source,
                format,
                suggested_name,
            } => {
                let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let receiver = cx.prompt_for_new_path(&dir, Some(&suggested_name));
                let entity = self.sqlite.entity.downgrade();
                cx.spawn(async move |_, cx| {
                    if let Some(Ok(Some(path))) = receiver.await.ok() {
                        let _ = entity.update(cx, |state, cx| {
                            state.write_export(tab_id, path, table, source, format, cx)
                        });
                    }
                })
                .detach();
            }
        }
    }

    fn save_sqlite_query_file(
        &self,
        tab_id: TabId,
        inner_id: u64,
        existing_path: Option<PathBuf>,
        suggested_name: String,
        content: String,
        cx: &mut Context<Self>,
    ) {
        let receiver = if existing_path.is_none() {
            let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            Some(cx.prompt_for_new_path(&dir, Some(&suggested_name)))
        } else {
            None
        };
        cx.spawn(async move |workspace, cx| {
            let target = if let Some(path) = existing_path {
                path
            } else if let Some(rx) = receiver {
                match rx.await {
                    Ok(Ok(Some(path))) => path,
                    Ok(Err(err)) => {
                        let _ = workspace.update(cx, |this, cx| {
                            this.push_sqlite_notice(
                                err.to_string(),
                                TerminalNoticeVariant::Error,
                                cx,
                            );
                        });
                        return;
                    }
                    _ => return,
                }
            } else {
                return;
            };

            let Ok(Some(databases)) = workspace.update(cx, |this, cx| {
                let state = this.sqlite.entity.read(cx);
                state.session(tab_id)?;
                Some(
                    this.sqlite
                        .views
                        .keys()
                        .filter_map(|id| state.session(*id))
                        .map(|s| s.path.clone())
                        .collect::<Vec<_>>(),
                )
            }) else {
                return;
            };

            let write_path = target.clone();
            let write_content = content.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Ok(dest) = write_path.canonicalize() {
                        anyhow::ensure!(
                            !databases
                                .iter()
                                .any(|db| db.canonicalize().ok().as_ref() == Some(&dest)),
                            "sqlite.work.conflict"
                        );
                    }
                    oxideterm_atomic_file::durable_write(&write_path, write_content.as_bytes())?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;

            let _ = workspace.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.sqlite.entity.update(cx, |state, cx| {
                        state.mark_query_saved(tab_id, inner_id, target, content, cx);
                    });
                    this.push_sqlite_notice(
                        this.i18n.t("sqlite.notify.query_saved"),
                        TerminalNoticeVariant::Success,
                        cx,
                    );
                }
                Err(err) => {
                    let msg = err.to_string();
                    let msg = if msg.starts_with("sqlite.work.") {
                        this.i18n.t(&msg)
                    } else {
                        msg
                    };
                    this.push_sqlite_notice(msg, TerminalNoticeVariant::Error, cx);
                }
            });
        })
        .detach();
    }

    fn open_sqlite_query_file(&self, tab_id: TabId, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.i18n.t("sqlite.query.open_sql").into()),
        });
        cx.spawn(async move |workspace, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(p) => p,
                    None => return,
                },
                Ok(Err(err)) => {
                    let _ = workspace.update(cx, |this, cx| {
                        this.push_sqlite_notice(err.to_string(), TerminalNoticeVariant::Error, cx);
                    });
                    return;
                }
                _ => return,
            };
            let read_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    const MAX_SQL_FILE_BYTES: u64 = 8 * 1024 * 1024;
                    let meta = std::fs::metadata(&read_path)?;
                    anyhow::ensure!(meta.len() <= MAX_SQL_FILE_BYTES, "sqlite.work.limit");
                    let sql = std::fs::read_to_string(&read_path)?;
                    Ok::<String, anyhow::Error>(sql)
                })
                .await;
            let _ = workspace.update(cx, |this, cx| match result {
                Ok(sql) => {
                    this.sqlite.entity.update(cx, |state, cx| {
                        state.open_query_file(tab_id, path, sql, cx);
                    });
                }
                Err(err) => {
                    let msg = err.to_string();
                    let msg = if msg.starts_with("sqlite.work.") {
                        this.i18n.t(&msg)
                    } else {
                        msg
                    };
                    this.push_sqlite_notice(msg, TerminalNoticeVariant::Error, cx);
                }
            });
        })
        .detach();
    }

    fn save_sqlite_output(
        &self,
        tab_id: TabId,
        suggested_name: String,
        write: impl FnOnce(PathBuf) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&dir, Some(&suggested_name));
        cx.spawn(async move |workspace, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    let Ok(Some(databases)) = workspace.update(cx, |this, cx| {
                        let state = this.sqlite.entity.read(cx);
                        state.session(tab_id)?;
                        Some(
                            this.sqlite
                                .views
                                .keys()
                                .filter_map(|id| state.session(*id))
                                .map(|s| s.path.clone())
                                .collect::<Vec<_>>(),
                        )
                    }) else {
                        return;
                    };
                    cx.background_executor()
                        .spawn(async move {
                            if let Ok(dest) = path.canonicalize() {
                                anyhow::ensure!(
                                    !databases
                                        .iter()
                                        .any(|db| db.canonicalize().ok().as_ref() == Some(&dest)),
                                    "sqlite.work.conflict"
                                );
                            }
                            write(path)
                        })
                        .await
                }
                Ok(Err(err)) => Err(err),
                _ => return,
            };
            let _ = workspace.update(cx, |this, cx| {
                let (message, variant) = match result {
                    Ok(()) => (
                        this.i18n.t("sqlite.notify.exported"),
                        TerminalNoticeVariant::Success,
                    ),
                    Err(err) => {
                        let msg = err.to_string();
                        let msg = if msg.starts_with("sqlite.work.") {
                            this.i18n.t(&msg)
                        } else {
                            msg
                        };
                        (msg, TerminalNoticeVariant::Error)
                    }
                };
                this.push_sqlite_notice(message, variant, cx);
            });
        })
        .detach();
    }

    fn pick_sqlite_input(
        &self,
        title: &str,
        picked: impl FnOnce(&mut SqliteWorkbenchEntity, PathBuf, &mut Context<SqliteWorkbenchEntity>)
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.i18n.t(title).into()),
        });
        let entity = self.sqlite.entity.downgrade();
        cx.spawn(async move |workspace, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = entity.update(cx, |state, cx| picked(state, path, cx));
                }
            }
            Ok(Err(err)) => {
                let _ = workspace.update(cx, |this, cx| {
                    this.push_sqlite_notice(err.to_string(), TerminalNoticeVariant::Error, cx)
                });
            }
            _ => {}
        })
        .detach();
    }
}
