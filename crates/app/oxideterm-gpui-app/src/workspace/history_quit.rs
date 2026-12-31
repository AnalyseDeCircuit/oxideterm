use super::*;
use futures_util::FutureExt;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::workspace) enum ExitIntent {
    #[default]
    Quit,
    Restart,
    Install,
}
impl gpui::Global for ExitIntent {}

pub(in crate::workspace) fn active_exit_intent(cx: &App) -> ExitIntent {
    cx.try_global::<ExitIntent>().copied().unwrap_or_default()
}

#[derive(Default)]
struct HistoryQuit {
    task: Option<gpui::Task<()>>,
    install: Option<tokio::sync::oneshot::Sender<bool>>,
}
impl gpui::Global for HistoryQuit {}

fn set_closing(cx: &App, value: bool) {
    if let Some(admission) = cx.try_global::<crate::single_instance::Admission>() {
        admission.set_closing(value);
    }
}

fn finish_exit(cx: &mut App, intent: ExitIntent) {
    oxideterm_desktop_presence::request_quit();
    if intent == ExitIntent::Restart {
        cx.restart();
    } else {
        cx.quit();
    }
}

/// All explicit exit paths leave the UI running while the database acknowledges its final changes.
pub(crate) fn request_app_quit(cx: &mut App) {
    // Quit can originate inside a workspace update; release its lease before reading it.
    cx.defer(start_app_quit);
}

fn start_app_quit(cx: &mut App) {
    if !cx.has_global::<HistoryQuit>() {
        cx.set_global(HistoryQuit::default());
    }
    if cx.global::<HistoryQuit>().task.is_some() {
        return;
    }
    let intent = cx.try_global::<ExitIntent>().copied().unwrap_or_default();
    cx.set_global(ExitIntent::Quit);
    let mut sessions = Vec::new();
    for window in cx.windows() {
        let session = window
            .downcast::<WorkspaceWindowShell>()
            .and_then(|window| window.read(cx).ok().map(|shell| shell.session_entity()))
            .or_else(|| {
                window
                    .downcast::<detached_tab_window::DetachedTabWindow>()
                    .and_then(|window| window.read(cx).ok().map(|shell| shell.session.clone()))
            });
        if let Some(session) = session
            && !sessions.contains(&session)
        {
            sessions.push(session);
        }
    }
    let Some(first) = sessions.first().cloned() else {
        set_closing(cx, true);
        finish_exit(cx, intent);
        return;
    };
    let i18n = first.read(cx).i18n.clone();
    let dirty = sessions.iter().any(|session| {
        session.update(cx, |ws, cx| {
            ws.sftp_views().any(|view| {
                view.update(cx, |sftp, cx| {
                    if let Some(editor) = sftp.preview_editor.clone() {
                        sftp.sync_preview_editor_state(&editor, cx);
                    }
                    sftp.preview_editor_dirty || sftp.preview_editor_saving
                })
            }) || ws
                .ide_workspace
                .clone()
                .update(cx, |ide, cx| ide.has_unsaved_changes(cx))
                || ws
                    .plugin_entity
                    .read(cx)
                    .connections
                    .has_unsaved_or_busy_sessions()
                || ws.sqlite.entity.read(cx).has_unsaved_changes()
        })
    });
    let task = cx.spawn(async move |cx| {
        if dirty {
            let prompt = cx.update(|cx| {
                let locked = sessions
                    .iter()
                    .any(|session| session.read(cx).app_lock.locked);
                let window = cx
                    .active_window()
                    .or_else(|| cx.windows().first().copied())?;
                window
                    .update(cx, |_, window, cx| {
                        let buttons = [
                            gpui::PromptButton::cancel(i18n.t("ai.history.cancel_quit")),
                            gpui::PromptButton::new(i18n.t("ai.history.discard_quit")),
                        ];
                        window.prompt(
                            gpui::PromptLevel::Warning,
                            &if locked {
                                i18n.t("menu.unlock_to_finish_quit")
                            } else {
                                i18n.t("ide.unsaved_changes")
                            },
                            None,
                            if locked { &buttons[..1] } else { &buttons },
                            cx,
                        )
                    })
                    .ok()
            });
            let discard = match prompt {
                Some(prompt) => matches!(prompt.await, Ok(1)),
                None => false,
            };
            if !discard || cx.update(|cx| sessions.iter().any(|s| s.read(cx).app_lock.locked)) {
                cx.update(|cx| {
                    cx.global_mut::<HistoryQuit>().task.take();
                });
                return;
            }
        }
        cx.update(|cx| {
            set_closing(cx, true);
            for session in &sessions {
                session.update(cx, |workspace, cx| {
                    workspace.finish_settings_slider_drag(cx);
                    workspace.stop_ai_for_quit(cx);
                });
            }
        });
        let mut approved = loop {
            let state_saved = cx.update(|cx| {
                let mut saved = true;
                for session in &sessions {
                    session.update(cx, |workspace, cx| {
                        saved &= workspace.flush_ssh_open_writes(cx);
                        saved &= workspace.flush_main_window_state(cx);
                        saved &= workspace.flush_workspace_layout(cx);
                        saved &= workspace.flush_palette_mru(cx);
                    });
                }
                saved
            });
            let waits = cx.update(|cx| {
                sessions
                    .iter()
                    .map(|session| {
                        session.update(cx, |workspace, cx| {
                            workspace.ai.state.update(cx, |ai, _| {
                                ai.persist_chat_state();
                                let (sender, receiver) = tokio::sync::oneshot::channel();
                                ai.history_barrier(sender);
                                receiver
                            })
                        })
                    })
                    .collect::<Vec<_>>()
            });
            let saved = futures_util::future::join_all(
                waits
                    .into_iter()
                    .map(|wait| async move { wait.await.unwrap_or(false) }),
            )
            .boxed_local();
            let timeout = Timer::after(Duration::from_secs(5)).boxed_local();
            if let futures_util::future::Either::Left((saved, _)) =
                futures_util::future::select(saved, timeout).await
            {
                if state_saved && saved.iter().all(|saved| *saved) {
                    break true;
                }
            }
            let prompt = cx.update(|cx| {
                let window = cx
                    .active_window()
                    .or_else(|| cx.windows().first().copied())?;
                window
                    .update(cx, |_, window, cx| {
                        window.prompt(
                            gpui::PromptLevel::Warning,
                            &if state_saved {
                                i18n.t("ai.history.quit_title")
                            } else {
                                i18n.t("ide.save_failed")
                            },
                            Some(&i18n.t("ai.history.quit_detail")),
                            &[
                                gpui::PromptButton::new(i18n.t("common.actions.retry")),
                                gpui::PromptButton::cancel(i18n.t("ai.history.cancel_quit")),
                                gpui::PromptButton::new(i18n.t("ai.history.discard_quit")),
                            ],
                            cx,
                        )
                    })
                    .ok()
            });
            match prompt {
                Some(prompt) => match prompt.await {
                    Ok(0) => {
                        cx.update(|cx| {
                            for session in &sessions {
                                session.update(cx, |workspace, cx| {
                                    workspace
                                        .ai
                                        .state
                                        .update(cx, |ai, _| ai.retry_history_write())
                                });
                            }
                        });
                    }
                    Ok(2) => break true,
                    _ => break false,
                },
                None => break false,
            }
        };
        if approved && intent == ExitIntent::Install {
            let result = cx.update(|cx| {
                let (tx, rx) = tokio::sync::oneshot::channel();
                cx.global_mut::<HistoryQuit>().install = Some(tx);
                first.update(cx, |ws, cx| {
                    ws.dispatch_native_update(
                        oxideterm_gpui_settings_view::native_update::NativeUpdateAction::Install,
                        cx,
                    );
                    if let Some(result) = ws.settings_workspace.read(cx).install_exit_result() {
                        ws.finish_install_request(result, cx);
                    }
                });
                rx
            });
            approved = result.await.unwrap_or(false);
        }
        if approved {
            let drains = cx.update(|cx| {
                sessions
                    .iter()
                    .map(|session| session.update(cx, |ws, cx| ws.begin_session_exit(cx)))
                    .collect::<Vec<_>>()
            });
            for drain in drains {
                if drain.await.is_err() {
                    tracing::warn!("Workspace cleanup task failed");
                }
            }
            let retirements = cx.update(|cx| {
                sessions
                    .iter()
                    .map(|session| {
                        session.update(cx, |ws, cx| {
                            ws.release_exit_consumers();
                            ws.workspace_runtime
                                .update(cx, |runtime, _| runtime.retire_transports())
                        })
                    })
                    .collect::<Vec<_>>()
            });
            for retirement in retirements {
                match retirement.await {
                    Ok(0) => {}
                    Ok(remaining) => tracing::warn!(remaining, "SSH shutdown deadline reached"),
                    Err(_) => tracing::warn!("SSH shutdown task failed"),
                }
            }
            cx.update(|cx| finish_exit(cx, intent));
            return;
        }
        cx.update(|cx| set_closing(cx, false));
        cx.update(|cx| {
            for session in &sessions {
                session.update(cx, |workspace, cx| {
                    workspace.ai.state.update(cx, |ai, cx| {
                        ai.history.quitting = false;
                        cx.notify();
                    })
                });
            }
            cx.global_mut::<HistoryQuit>().task.take();
        });
    });
    cx.global_mut::<HistoryQuit>().task = Some(task);
}

impl WorkspaceApp {
    pub(crate) fn request_application_quit(&mut self, cx: &mut Context<Self>) {
        self.request_exit(ExitIntent::Quit, cx);
    }

    pub(super) fn request_restart(&mut self, cx: &mut Context<Self>) {
        self.request_exit(ExitIntent::Restart, cx);
    }

    pub(super) fn request_install_exit(&mut self, cx: &mut Context<Self>) {
        self.request_exit(ExitIntent::Install, cx);
    }

    pub(super) fn finish_install_request(&self, result: bool, cx: &mut App) {
        if cx.has_global::<HistoryQuit>()
            && let Some(tx) = cx.global_mut::<HistoryQuit>().install.take()
        {
            let _ = tx.send(result);
        }
    }

    fn request_exit(&mut self, intent: ExitIntent, cx: &mut Context<Self>) {
        if cx
            .try_global::<HistoryQuit>()
            .is_some_and(|q| q.task.is_some())
        {
            return;
        }
        cx.set_global(intent);
        if self.tab_host.read(cx).close_confirm() != Some(&TabCloseConfirm::ApplicationQuit) {
            self.skip_future_ssh_close_confirmations = false;
            self.tab_host.update(cx, |host, cx| {
                host.open_close_confirm(TabCloseConfirm::ApplicationQuit, cx);
            });
        }
        // The close dialog is mounted by the main shell, including for tray and detached-window quits.
        oxideterm_desktop_presence::show_main_window();
        if let Some(handle) = self
            .window_registry
            .handle_for_role(window_registry::WindowRole::Main)
        {
            let _ = handle.update(cx, |_root, window, _cx| window.activate_window());
        }
        cx.notify();
    }

    /// Continues an approved exit while preserving the unsaved-document guard.
    pub(in crate::workspace) fn quit_after_confirmation(&mut self, cx: &mut Context<Self>) {
        if !self.guard_dirty_knowledge_app_quit(cx) {
            request_app_quit(cx);
        }
    }

    fn begin_session_exit(&mut self, cx: &mut Context<Self>) -> tokio::task::JoinHandle<()> {
        self.stop_session_retention();
        self.workspace_runtime
            .update(cx, |runtime, _| runtime.begin_shutdown());
        self.mosh_plugin_sessions.block_new_sessions();
        self.et_plugin_sessions.block_new_sessions();
        self.app_lock.pending_launches.clear();
        self.suspend_public_mcp_runtime(cx);
        self.ai.authority.update(cx, |authority, _| {
            authority.stop_accepting_and_finish_tool_sessions()
        });
        self.shutdown_terminal_trigger_runtime();
        self.terminal_command_sender
            .update(cx, |sender, cx| sender.stop_all(cx));
        self.standalone_connections.cancel_pending_starts();
        self.connections
            .flow
            .update(cx, |flow, _| flow.stop_for_exit());
        self.ssh_tunnels.stop_pending_starts();
        self.tab_host.update(cx, |host, _| {
            host.container_reopens.clear();
            host.saved_starts.clear();
            host.local_starts.clear();
        });
        self.ide_workspace
            .update(cx, |ide, cx| ide.release_sessions(cx));
        self.remote_desktop
            .update(cx, |desktop, cx| desktop.shutdown_sessions(cx));
        for view in self.sftp_views() {
            view.update(cx, |view, _| view.stop_workspace_delivery());
        }
        for id in self.sftp_consoles.keys().copied().collect::<Vec<_>>() {
            self.close_sftp_console_for_session(id);
        }
        // This is final workspace shutdown, not a pane close. Include IDE-owned
        // PTYs and detached shells, without forgetting their program resume tokens.
        let panes = self
            .tab_host
            .read(cx)
            .panes()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for pane in panes {
            pane.read(cx).shared_session().lock().shutdown();
        }
        for (_, detached) in self.detached_local_terminals.drain() {
            drop(detached._drain);
            detached.session.lock().shutdown();
        }
        self.drain_session_services()
    }

    fn release_exit_consumers(&mut self) {
        for ftp in self.ftp_sessions.values() {
            ftp.cancel.cancel();
        }
        for container in self.container_file_sessions.values() {
            container.cancel.cancel();
        }
        self.sftp_surface_leases.clear();
        self.dedicated_sftp_connections.lock().clear();
        for (_, session) in self.standalone_sftp_sessions.drain() {
            self.ssh_registry
                .release(&session.connection_id, &session.consumer);
        }
    }

    fn stop_ai_for_quit(&mut self, cx: &mut Context<Self>) {
        self.ai.state.update(cx, |ai, _| {
            ai.history.quitting = true;
            ai.history
                .migration_cancel
                .store(true, std::sync::atomic::Ordering::Release);
            let ids: Vec<_> = ai
                .conversation_state()
                .conversations
                .iter()
                .map(|conversation| conversation.id.clone())
                .collect();
            for id in ids {
                ai.cancel_chat_stream_for(&id);
                let stopped = ai
                    .conversation_state_mut()
                    .conversations
                    .iter_mut()
                    .find(|conversation| conversation.id == id)
                    .map(oxideterm_ai::stream_state::finalize_streaming_ai_messages_on_cancel)
                    .unwrap_or_default();
                for message in stopped {
                    if message.retained {
                        ai.history_message_changed(&id, &message.message_id);
                    } else {
                        ai.history_message_deleted(&id, &message.message_id);
                    }
                }
            }
            ai.persist_chat_state();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn workspace_quit_requires_confirmation_from_keyboard_and_window_close(
        cx: &mut TestAppContext,
    ) {
        let executable = std::env::current_exe().unwrap();
        let fixture_key = "OXIDETERM_HISTORY_QUIT_TEST_DIR";
        let Some(fixture_dir) = std::env::var_os(fixture_key) else {
            // Workspace storage is process-wide; isolate it from the user's installation.
            let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
            let child = directory.path().join(executable.file_name().unwrap());
            std::fs::hard_link(&executable, &child).unwrap();
            std::fs::write(directory.path().join("portable"), []).unwrap();
            let output = std::process::Command::new(child)
                .arg(cx.test_function_name().unwrap())
                .arg("--nocapture")
                .env(fixture_key, directory.path())
                .env_remove("APPIMAGE")
                .current_dir(directory.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let settings_path = default_settings_path();
        assert!(settings_path.starts_with(PathBuf::from(fixture_dir)));
        let mut store = SettingsStore::load_from_path(&settings_path).unwrap();
        store.settings_mut().ssh_config.auto_load_hosts = false;
        store.settings_mut().onboarding_completed = true;
        store.settings_mut().general.minimize_to_tray_on_close = false;
        store.settings_mut().appearance.animation_speed = oxideterm_settings::AnimationSpeed::Off;
        store.save().unwrap();
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.run_until_parked();

        let close_session = workspace.clone();
        cx.update(|window, cx| {
            oxideterm_desktop_presence::set_keep_running_on_close(false);
            oxideterm_desktop_presence::install_main_window_close_guard(
                window,
                cx,
                move |_, cx| {
                    close_session
                        .update(cx, |workspace, cx| workspace.request_application_quit(cx));
                    false
                },
            );
            cx.bind_keys(crate::keybindings::startup_key_bindings(&Default::default()));
        });
        // No click precedes the shortcut: startup must provide a working keyboard dispatch path.
        for close_window in [false, true] {
            if close_window {
                cx.update(|window, cx| window.request_close(cx));
            } else {
                cx.simulate_keystrokes(if cfg!(target_os = "macos") {
                    "cmd-q"
                } else {
                    "ctrl-q"
                });
            }
            cx.update(|window, cx| window.draw(cx).clear(cx));
            workspace.read_with(cx, |workspace, cx| {
                assert_eq!(
                    workspace.tab_host.read(cx).close_confirm(),
                    Some(&TabCloseConfirm::ApplicationQuit)
                );
                assert!(!workspace.ai.state.read(cx).history.quitting);
            });
            cx.simulate_keystrokes("escape");
            cx.update(|window, cx| window.draw(cx).clear(cx));
            workspace.read_with(cx, |workspace, cx| {
                assert_eq!(workspace.tab_host.read(cx).close_confirm(), None);
                assert!(!cx.has_global::<HistoryQuit>());
            });
        }
        let retained_root =
            cx.update(|window, _| window.root::<WorkspaceWindowShell>().flatten().unwrap());
        assert_eq!(retained_root, shell);
        knowledge::tests::assert_locked_quit_preserves_draft(&workspace, cx);
        cx.update(|window, cx| window.request_close(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_keystrokes("enter");
        let task = cx.update(|_, cx| cx.global_mut::<HistoryQuit>().task.take().unwrap());
        cx.foreground_executor().block_test(task);
        workspace.read_with(cx, |workspace, cx| {
            assert!(workspace.ai.state.read(cx).history.quitting);
        });
    }
}
