// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_settings_view::components::settings_mono_font_family;
use oxideterm_gpui_sftp::{SftpPane, SftpRemoteId, native::SftpRoutes};
use oxideterm_gpui_sqlite::{
    SqliteHostRequest, SqliteWorkbenchEntity, SqliteWorkbenchView, SqliteWorkspaceEnvironment,
};
use oxideterm_sftp::{SftpFileEntry, SftpFileType};
use oxideterm_sqlite::{SqliteLibraryStore, SqliteOpenMode};
use std::collections::HashMap;
use std::path::PathBuf;

pub(in crate::workspace) struct SqliteWorkbenchHandle {
    pub entity: Entity<SqliteWorkbenchEntity>,
    pub views: HashMap<TabId, Entity<SqliteWorkbenchView>>,
    pub library: SqliteLibraryStore,
    pub _subscription: Subscription,
}

impl SqliteWorkbenchHandle {
    pub fn new(
        library_path: PathBuf,
        tokens: ThemeTokens,
        i18n: I18n,
        mono_font: SharedString,
        window_handle: gpui::AnyWindowHandle,
        cx: &mut Context<WorkspaceApp>,
    ) -> Self {
        let library = SqliteLibraryStore::load(library_path);
        let env = SqliteWorkspaceEnvironment {
            tokens,
            i18n,
            mono_font,
            has_background: false,
            library_entries: library.entries().to_vec(),
        };
        let entity = cx.new(|_| SqliteWorkbenchEntity::new(env));
        let subscription =
            cx.subscribe(&entity, move |this, _, request: &SqliteHostRequest, cx| {
                this.handle_sqlite_host_request(request.clone(), window_handle, cx);
            });
        Self {
            entity,
            views: HashMap::new(),
            library,
            _subscription: subscription,
        }
    }
}

impl WorkspaceApp {
    fn sqlite_environment(&self) -> SqliteWorkspaceEnvironment {
        let mut library_entries: Vec<oxideterm_sqlite::SqliteBookmarkEntry> = self
            .connection_store
            .sqlite_profiles()
            .iter()
            .map(|profile| oxideterm_sqlite::SqliteBookmarkEntry {
                path: PathBuf::from(&profile.path),
                name: profile.name.clone(),
                default_read_only: profile.read_only,
                pinned: true,
                last_opened_unix: profile
                    .last_used_at
                    .map(|ts| ts.timestamp().max(0) as u64)
                    .unwrap_or(0),
            })
            .collect();
        for entry in self.sqlite.library.entries() {
            if !library_entries.iter().any(|saved| saved.path == entry.path) {
                library_entries.push(entry.clone());
            }
        }
        SqliteWorkspaceEnvironment {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()).into(),
            has_background: self.background_surface_active("sqlite"),
            library_entries,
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
        if let Some(ref id) = saved_id
            && launch
        {
            let _ = self.connection_store.mark_sqlite_profile_used(id);
        }
        self.close_new_connection_form(window, cx);
        if launch {
            self.open_sqlite_tab(path, Some(display_name), mode, window, cx);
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
        let _ = self.connection_store.mark_sqlite_profile_used(profile_id);
        let mode = if profile.read_only {
            SqliteOpenMode::ReadOnly
        } else {
            SqliteOpenMode::ReadWrite
        };
        self.open_sqlite_tab(
            PathBuf::from(&profile.path),
            Some(profile.name),
            mode,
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
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.open_sqlite_tab(path, None, SqliteOpenMode::ReadWrite, window, cx);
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

        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(PathBuf, PathBuf), String>>();
        runtime.spawn(async move {
            // Keep the SSH consumer lease alive for the duration of the download.
            let _lease = route_lease;
            let result = async {
                let session_tag = format!("sqlite-{}", uuid::Uuid::new_v4());
                let temp_dir = oxideterm_sftp::create_secure_edit_dir(&session_tag)
                    .map_err(|err| err.to_string())?;
                let local_path = temp_dir.join(&safe_name);
                let active_sftp = backend
                    .acquire_transfer_sftp()
                    .await
                    .map_err(|err| err.to_string())?;
                if let Err(err) = oxideterm_sftp::download_file_for_external_edit(
                    &active_sftp,
                    &remote_path,
                    &local_path,
                    oxideterm_sftp::SFTP_EXTERNAL_EDIT_MAX_BYTES,
                )
                .await
                {
                    let _ = std::fs::remove_dir_all(&temp_dir);
                    return Err(err.to_string());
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

    pub(in crate::workspace) fn open_sqlite_tab(
        &mut self,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sqlite_tab_with_origin(path, display_name, mode, None, None, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::workspace) fn open_sqlite_tab_with_origin(
        &mut self,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        remote_source_label: Option<String>,
        temp_cleanup_dir: Option<PathBuf>,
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
        let open_result = self.sqlite.entity.update(cx, |state, cx| {
            state.open_tab_with_origin(
                tab_id,
                path.clone(),
                display_name.clone(),
                mode,
                remote_source_label,
                temp_cleanup_dir,
                cx,
            )
        });
        if let Err(error) = open_result {
            self.push_sqlite_notice(error.to_string(), TerminalNoticeVariant::Error, cx);
            return;
        }
        if is_local {
            let _ = self
                .sqlite
                .library
                .record_open(path, Some(title.clone()), mode);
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
        self.reveal_active_tab(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn close_sqlite_tab(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        self.sqlite.views.remove(&tab_id);
        self.sqlite.entity.update(cx, |state, cx| {
            state.close_tab(tab_id, cx);
        });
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
            SqliteHostRequest::OpenFilePicker => {
                self.open_sqlite_file_picker_for_window(window_handle, cx);
            }
            SqliteHostRequest::CreateDatabasePicker => {
                self.create_sqlite_database_picker_for_window(window_handle, cx);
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
            SqliteHostRequest::TogglePin {
                path,
                display_name,
                default_read_only,
            } => {
                let _ =
                    self.sqlite
                        .library
                        .toggle_pin(&path, Some(display_name), default_read_only);
                let env = self.sqlite_environment();
                self.sqlite.entity.update(cx, |state, cx| {
                    state.sync_environment(env, cx);
                });
            }
            SqliteHostRequest::RemoveBookmark { path } => {
                let _ = self.sqlite.library.remove(&path);
                let env = self.sqlite_environment();
                self.sqlite.entity.update(cx, |state, cx| {
                    state.sync_environment(env, cx);
                });
            }
            SqliteHostRequest::ExportFile {
                suggested_name,
                content,
            } => {
                let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let receiver = cx.prompt_for_new_path(&dir, Some(&suggested_name));
                let saved_msg = self.i18n.t("sqlite.notify.exported");
                cx.spawn(async move |workspace, cx| {
                    let Some(Ok(Some(path))) = receiver.await.ok() else {
                        return;
                    };
                    let result = std::fs::write(&path, content);
                    let _ = workspace.update(cx, |this, cx| match result {
                        Ok(()) => {
                            this.push_sqlite_notice(
                                format!("{saved_msg}: {}", path.display()),
                                TerminalNoticeVariant::Success,
                                cx,
                            );
                        }
                        Err(error) => {
                            this.push_sqlite_notice(
                                error.to_string(),
                                TerminalNoticeVariant::Error,
                                cx,
                            );
                        }
                    });
                })
                .detach();
            }
        }
    }
}
