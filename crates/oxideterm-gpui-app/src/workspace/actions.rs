use super::ime::WorkspaceImeTarget;
use super::tabs::TabCloseConfirmKeyAction;
use super::*;
use gpui::EntityInputHandler;
use oxideterm_gpui_editor::{EditorContextMenuLabels, TextEditorView};
use oxideterm_gpui_ui::search_bar::{
    search_action_button, search_input_height, search_mode_button, search_mode_group, search_panel,
    search_row,
};
use oxideterm_quick_commands::{
    PreparedQuickCommand, QuickCommand, QuickCommandContextValues, QuickCommandRisk,
    QuickCommandTargetContext, QuickCommandTargetProtocol,
    classify_command_risk as classify_quick_command_risk, prepare_quick_command,
};
use oxideterm_terminal::TerminalSessionKind;
use zeroize::Zeroizing;

const TERMINAL_FONT_SIZE_MIN: i64 = 8;
const TERMINAL_FONT_SIZE_MAX: i64 = 32;
const TERMINAL_FONT_SIZE_DEFAULT: i64 = 14;
const TERMINAL_FONT_SIZE_HUD_DURATION: Duration = Duration::from_millis(1200);

fn dispatch_quick_command_batch(
    command_id: &str,
    targets: impl IntoIterator<Item = (PaneId, Zeroizing<String>)>,
    target_count: usize,
    active_pane_id: Option<PaneId>,
    mut send: impl FnMut(PaneId, &str, TerminalCommandMarkDetectionSource, Option<&str>) -> bool,
) -> usize {
    let mut batch = oxideterm_audit::AuditOperation::begin(
        oxideterm_audit::AuditCategory::Automation,
        "quick_command_batch",
        None,
        Some(command_id),
    );
    let parent_id = batch.id().map(str::to_string);
    let mut sent_count = 0usize;
    for (pane_id, command) in targets {
        let source = if Some(pane_id) == active_pane_id {
            TerminalCommandMarkDetectionSource::QuickCommand
        } else {
            TerminalCommandMarkDetectionSource::Broadcast
        };
        if send(pane_id, &command, source, parent_id.as_deref()) {
            sent_count += 1;
        }
    }
    batch.summary(&format!(
        "config={command_id}; targets={target_count}; sent={sent_count}"
    ));
    batch.finish(
        if sent_count == target_count && target_count > 0 {
            oxideterm_audit::AuditOutcome::Sent
        } else if sent_count > 0 {
            oxideterm_audit::AuditOutcome::Partial
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Dispatch,
        None,
        None,
    );
    sent_count
}

fn adjusted_terminal_font_size(current: i64, delta: i64) -> Option<i64> {
    let next = (current + delta).clamp(TERMINAL_FONT_SIZE_MIN, TERMINAL_FONT_SIZE_MAX);
    (next != current).then_some(next)
}

#[derive(Clone, Copy)]
pub(super) enum TerminalBroadcastMenuPlacement {
    Bottom(f32),
    Top(f32),
}

#[derive(Clone)]
pub(in crate::workspace) struct TerminalBroadcastEntry {
    pub(in crate::workspace) pane_id: PaneId,
    pub(in crate::workspace) label: String,
    pub(in crate::workspace) kind: TabKind,
    pub(in crate::workspace) saved_connection:
        Option<oxideterm_settings::TerminalBroadcastTargetRef>,
}

pub(in crate::workspace) fn terminal_broadcast_target_ref(
    saved: &oxideterm_terminal_triggers::SavedConnectionRef,
) -> oxideterm_settings::TerminalBroadcastTargetRef {
    let kind = match saved.kind {
        oxideterm_terminal_triggers::SavedConnectionKind::Ssh => {
            oxideterm_settings::TerminalBroadcastTargetKind::Ssh
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Mosh => {
            oxideterm_settings::TerminalBroadcastTargetKind::Mosh
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Et => {
            oxideterm_settings::TerminalBroadcastTargetKind::Et
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Telnet => {
            oxideterm_settings::TerminalBroadcastTargetKind::Telnet
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Serial => {
            oxideterm_settings::TerminalBroadcastTargetKind::Serial
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Ble => {
            oxideterm_settings::TerminalBroadcastTargetKind::Ble
        }
    };
    oxideterm_settings::TerminalBroadcastTargetRef {
        kind,
        saved_connection_id: saved.id.clone(),
    }
}

fn resolve_terminal_broadcast_entries(
    members: &[oxideterm_settings::TerminalBroadcastTargetRef],
    entries: Vec<TerminalBroadcastEntry>,
) -> Vec<PaneId> {
    // Membership is durable, but delivery borrows only currently registered pane consumers.
    let members = members.iter().collect::<HashSet<_>>();
    entries
        .into_iter()
        .filter_map(|entry| {
            entry
                .saved_connection
                .as_ref()
                .filter(|target| members.contains(target))
                .map(|_| entry.pane_id)
        })
        .collect()
}

#[derive(Default)]
pub(super) struct TerminalSearchState {
    pub(super) panes: HashMap<PaneId, SearchBarState>,
    pub(super) focused: Option<PaneId>,
}

impl TerminalSearchState {
    fn open(&mut self, pane_id: PaneId) {
        let entry = self.panes.entry(pane_id).or_default();
        entry.visible = true;
        entry.exiting = false;
        entry.presence.reopen();
        self.focused = Some(pane_id);
    }

    pub(super) fn blur(&mut self) -> bool {
        self.focused.take().is_some()
    }

    fn close(&mut self, pane_id: PaneId) -> bool {
        if let Some(search) = self.panes.get_mut(&pane_id) {
            search.visible = false;
            search.clear_match_state();
        }
        self.focused == Some(pane_id) && self.blur()
    }

    fn begin_exit(&mut self, pane_id: PaneId) -> Option<u64> {
        let search = self.panes.get_mut(&pane_id)?;
        search.exiting = true;
        search.presence.begin_exit()
    }

    fn finish_exit(&mut self, pane_id: PaneId, generation: u64) -> bool {
        let Some(search) = self.panes.get_mut(&pane_id) else {
            return false;
        };
        if !search.visible && search.presence.finish_exit(generation) {
            search.exiting = false;
            return true;
        }
        false
    }

    pub(super) fn remove(&mut self, pane_id: PaneId) {
        self.panes.remove(&pane_id);
        if self.focused == Some(pane_id) {
            self.focused = None;
        }
    }
}

pub(super) struct SearchBarState {
    pub(super) visible: bool,
    pub(super) exiting: bool,
    presence: oxideterm_gpui_ui::motion::ExitPresence,
    pub(super) query: String,
    pub(super) options: oxideterm_terminal::TerminalSearchOptions,
    editor: Option<Entity<TextEditorView>>,
    _editor_subscription: Option<Subscription>,
    editor_version: u64,
    pub(super) active_match: Option<usize>,
    pub(super) match_count: usize,
    invalid_regex: bool,
}

impl Default for SearchBarState {
    fn default() -> Self {
        Self {
            visible: false,
            exiting: false,
            presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            query: String::new(),
            options: oxideterm_terminal::TerminalSearchOptions::default(),
            editor: None,
            _editor_subscription: None,
            editor_version: 0,
            active_match: None,
            match_count: 0,
            invalid_regex: false,
        }
    }
}

impl SearchBarState {
    pub(super) fn sync_from_terminal(&mut self, status: TerminalSearchStatus) {
        self.active_match = status.active_match;
        self.match_count = status.match_count;
        self.invalid_regex = status.invalid_regex;
    }

    fn clear_match_state(&mut self) {
        self.active_match = None;
        self.match_count = 0;
    }
}

fn terminal_tab_capture_keystroke(keystroke: &gpui::Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    // Plain Tab and Shift+Tab are terminal protocol keys, but some platforms
    // also treat them as focus traversal keys. Capture only that collision;
    // Ctrl+Tab and other chords stay owned by the normal keybinding registry.
    keystroke.key.as_str() == "tab" && !modifiers.platform && !modifiers.control && !modifiers.alt
}

#[cfg(test)]
mod terminal_search_tests {
    use super::*;

    #[cfg(unix)]
    fn terminal_input_workspace(
        cx: &mut gpui::TestAppContext,
    ) -> Option<(Entity<WorkspaceApp>, PaneId, &mut gpui::VisualTestContext)> {
        crate::workspace::session_manager::tests::isolated_workspace_fixture(
            cx,
            "OXIDETERM_SEARCH_INPUT_TEST_DIR",
        )?;
        let settings_path = default_settings_path();
        let mut settings = SettingsStore::load_from_path(settings_path).unwrap();
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        cx.update(|cx| {
            cx.bind_keys(crate::platform::app_key_bindings(settings.settings()));
            crate::keybindings::install_context_keybindings(
                &settings.settings().keybindings.overrides,
                cx,
            );
        });
        cx.executor().allow_parking();
        let pane_id = PaneId(100);
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            workspace.update(cx, |workspace, cx| {
                let pane = cx.new(|cx| {
                    TerminalPane::new_local_with_config_and_preferences(
                        oxideterm_terminal::LocalPtyConfig {
                            shell: Some(oxideterm_terminal::ShellInfo::new(
                                "test-cat", "cat", "/bin/cat",
                            )),
                            load_profile: false,
                            ..Default::default()
                        },
                        Default::default(),
                        window,
                        cx,
                    )
                    .unwrap()
                });
                let session = oxideterm_workspace::TerminalSessionId(100);
                workspace.tab_host.update(cx, |host, cx| {
                    host.register_terminal_pane(pane_id, session, pane, window.window_handle(), cx);
                    host.insert_and_select_main_tab(Tab {
                        id: TabId(100),
                        kind: TabKind::LocalTerminal,
                        title: "Terminal".into(),
                        title_source: TabTitleSource::Static,
                        root_pane: Some(oxideterm_workspace::PaneNode::leaf(pane_id, session)),
                        active_pane_id: Some(pane_id),
                    });
                });
            });
            crate::workspace::window_shell::WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        Some((workspace, pane_id, cx))
    }

    #[cfg(unix)]
    #[gpui::test]
    fn sender_and_sidebar_transfer_edit_shortcuts_without_changing_the_other_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workspace::sftp::{SftpInput, SftpPane, SftpRemoteId, SftpSurfaceId};
        let Some((workspace, _, cx)) = terminal_input_workspace(cx) else {
            return;
        };
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                let node = NodeId::new("sidebar");
                ws.set_sidebar_section(SidebarSection::Sessions, cx);
                ws.node_router
                    .upsert_node(node.clone(), SshConfig::default());
                ws.embedded_sftp_node_id = Some(node.clone());
                ws.embedded_sftp_pinned = true;
                ws.sftp_view.update(cx, |sftp, cx| {
                    sftp.current_surface_id = Some(SftpSurfaceId::Sidebar);
                    sftp.current_remote_id = Some(SftpRemoteId::Node(node));
                    sftp.remote_path = "/draft".into();
                    sftp.start_path_edit(SftpPane::Remote, cx);
                });
                assert_eq!(
                    ws.active_ime_target(cx),
                    Some(WorkspaceImeTarget::Sftp(
                        SftpSurfaceId::Sidebar,
                        SftpInput::RemotePath,
                    ))
                );
                let id = ws.terminal_command_sender.read(cx).active_document_id();
                ws.focus_terminal_command_sender_input(id, window, cx);
                assert_eq!(ws.sftp_view.read(cx).focused_input(), None);
            });
            window.draw(cx).clear(cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("one".into()));
        });
        cx.simulate_keystrokes(&format!("{modifier}-v shift-enter"));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("two".into()));
        });
        cx.simulate_keystrokes(&format!("{modifier}-v {modifier}-a {modifier}-c"));
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                "one\ntwo"
            );
        });
        cx.simulate_keystrokes(&format!("{modifier}-x"));
        let editor = workspace.read_with(cx, |ws, cx| {
            ws.terminal_command_sender
                .read(cx)
                .active_document_snapshot()
                .unwrap()
                .editor
        });
        assert_eq!(editor.read_with(cx, |editor, _| editor.buffer().text()), "");
        cx.simulate_keystrokes(&format!("{modifier}-z"));
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                assert_eq!(ws.sftp_view.read(cx).remote_path_input, "/draft");
                ws.terminal_command_sender
                    .update(cx, |sender, cx| sender.set_expanded(false, cx));
                let id = ws.terminal_command_sender.read(cx).active_document_id();
                ws.focus_terminal_command_sender_input(id, window, cx);
                ws.sftp_view
                    .update(cx, |sftp, cx| sftp.start_path_edit(SftpPane::Remote, cx));
            });
            window.draw(cx).clear(cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("/other".into()));
        });
        cx.simulate_keystrokes(&format!("{modifier}-a {modifier}-v"));
        workspace.read_with(cx, |ws, cx| {
            let sender = ws.terminal_command_sender.read(cx);
            assert!(!sender.compact_focused());
            assert_eq!(sender.active_compact_draft(), Some("one\ntwo"));
            assert_eq!(ws.sftp_view.read(cx).remote_path_input, "/other");
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn terminal_search_accepts_multiline_paste_without_inserting_newlines(
        cx: &mut gpui::TestAppContext,
    ) {
        let Some((workspace, pane_id, cx)) = terminal_input_workspace(cx) else {
            return;
        };
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_search_for_pane(pane_id, window, cx)
            });
            window.draw(cx).clear(cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("α\r\nβ".into()));
        });
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(&format!("{modifier}-v"));
        cx.simulate_keystrokes(&format!("{modifier}-enter"));
        cx.simulate_input("γ");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            let search = &workspace.search.panes[&pane_id];
            assert_eq!(search.query, "α\nβγ");
            assert_eq!(
                search.editor.as_ref().unwrap().read(cx).buffer().text(),
                "α\nβγ"
            );
            assert_eq!(workspace.active_ime_target(cx), None);
        });
        cx.simulate_keystrokes("enter");
        workspace.read_with(cx, |workspace, _| {
            assert_eq!(workspace.search.panes[&pane_id].query, "α\nβγ")
        });
        cx.simulate_keystrokes("escape");
        workspace.read_with(cx, |workspace, _| {
            assert!(!workspace.search.panes[&pane_id].visible)
        });
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_search_for_pane(pane_id, window, cx)
            });
        });
        cx.simulate_input("替换");
        workspace.read_with(cx, |workspace, _| {
            assert_eq!(workspace.search.panes[&pane_id].query, "替换");
        });
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.detach_tab_to_window(TabId(100), None, window, cx);
            });
        });
        cx.run_until_parked();
        let detached = workspace.read_with(cx, |workspace, cx| {
            workspace
                .tab_host
                .read(cx)
                .detached_window_handle(TabId(100))
                .unwrap()
        });
        let mut detached_cx = gpui::VisualTestContext::from_window(detached, cx);
        detached_cx.run_until_parked();
        detached_cx.update(|window, cx| {
            // Detached content mounts on the first platform frame.
            window.simulate_next_frame(cx);
            workspace.update(cx, |workspace, cx| {
                workspace.open_search_for_pane(pane_id, window, cx);
            });
            window.draw(cx).clear(cx);
        });
        detached_cx.simulate_keystrokes("tab");
        detached_cx.update(|window, cx| {
            let workspace = workspace.read(cx);
            let pane = &workspace.tab_host.read(cx).panes()[&pane_id];
            assert!(pane.read(cx).focus_handle(cx).is_focused(window));
            assert!(workspace.search.panes[&pane_id].visible);
            assert_eq!(workspace.search.focused, None);
        });
    }

    #[test]
    fn pane_searches_keep_their_queries_and_matches_across_focus_and_close() {
        let mut searches = TerminalSearchState::default();
        let first = PaneId(10);
        let second = PaneId(20);
        searches.open(first);
        searches.panes.get_mut(&first).unwrap().query = "错误日志".into();
        searches
            .panes
            .get_mut(&first)
            .unwrap()
            .sync_from_terminal(TerminalSearchStatus {
                query: Some("错误🦀".into()),
                active_match: Some(2),
                match_count: 4,
                invalid_regex: false,
            });
        searches.blur();
        assert!(searches.panes[&first].visible);
        assert_eq!(searches.focused, None);
        searches.open(second);
        searches.panes.get_mut(&second).unwrap().query = "warning".into();
        searches
            .panes
            .get_mut(&second)
            .unwrap()
            .sync_from_terminal(TerminalSearchStatus {
                query: Some("warning".into()),
                active_match: Some(0),
                match_count: 1,
                invalid_regex: false,
            });
        searches.open(first);
        assert_eq!(
            (
                &*searches.panes[&first].query,
                searches.panes[&first].active_match,
                searches.panes[&first].match_count
            ),
            ("错误日志", Some(2), 4)
        );
        assert_eq!(
            (
                &*searches.panes[&second].query,
                searches.panes[&second].active_match,
                searches.panes[&second].match_count
            ),
            ("warning", Some(0), 1)
        );
        searches.close(first);
        searches.open(first);
        assert_eq!(searches.panes[&first].query, "错误日志");
        searches.remove(first);
        assert_eq!(searches.focused, None);
        assert_eq!(
            searches.panes.keys().copied().collect::<Vec<_>>(),
            vec![second]
        );
    }

    #[test]
    fn pane_search_exit_rejects_stale_completion_after_reopen() {
        let mut searches = TerminalSearchState::default();
        let pane = PaneId(11);
        searches.open(pane);
        searches.close(pane);
        assert!(!searches.panes[&pane].visible);

        let first_exit = searches.begin_exit(pane).expect("first exit generation");
        assert!(searches.panes[&pane].exiting);

        searches.open(pane);
        assert!(searches.panes[&pane].visible);
        assert!(!searches.panes[&pane].exiting);
        assert!(!searches.finish_exit(pane, first_exit));
        assert!(searches.panes[&pane].visible);

        searches.close(pane);
        let second_exit = searches.begin_exit(pane).expect("second exit generation");
        assert!(searches.finish_exit(pane, second_exit));
        assert!(!searches.panes[&pane].exiting);
    }
}

#[cfg(all(test, unix))]
mod knowledge_dialog_key_tests {
    use super::*;

    /// Re-enters the current test inside a portable child process so the
    /// workspace fixture cannot poison the shared test process during teardown.
    ///
    /// Returns `false` in the parent process, where the test must stop after the
    /// child reported its result.
    fn enter_portable_fixture(cx: &mut gpui::TestAppContext) -> bool {
        let executable = std::env::current_exe().unwrap();
        let fixture_key = "OXIDETERM_KNOWLEDGE_DIALOG_TEST_DIR";
        let Some(fixture_dir) = std::env::var_os(fixture_key) else {
            let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
            let child = directory.path().join(executable.file_name().unwrap());
            std::fs::hard_link(&executable, &child).unwrap();
            std::fs::write(directory.path().join("portable"), []).unwrap();
            let test_name = std::thread::current()
                .name()
                .expect("libtest must name the test thread")
                .to_owned();
            let test_function = cx
                .test_function_name()
                .expect("GPUI must name the current test function");
            assert!(
                test_name == test_function || test_name.ends_with(&format!("::{test_function}")),
                "test thread name {test_name:?} does not match GPUI test function {test_function:?}"
            );
            let output = std::process::Command::new(child)
                .arg(test_name)
                .arg("--exact")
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
            return false;
        };
        cx.executor().allow_parking();
        assert!(default_settings_path().starts_with(std::path::PathBuf::from(fixture_dir)));
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        true
    }

    #[gpui::test]
    fn knowledge_document_title_enter_creates_document(cx: &mut gpui::TestAppContext) {
        if !enter_portable_fixture(cx) {
            return;
        }

        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            crate::workspace::window_shell::WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let collection_id = workspace.read_with(cx, |workspace, cx| {
            let store = workspace.ai.state.read(cx).rag_store();
            oxideterm_ai::rag_create_collection(
                &store,
                oxideterm_ai::RagCreateCollectionRequest {
                    name: "Notes".into(),
                    scope: oxideterm_ai::RagDocScopeRequest::Global,
                },
            )
            .unwrap()
            .id
        });

        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_knowledge_workspace_tab(window, cx);
                workspace.open_knowledge_document_dialog(collection_id.clone(), true, window, cx);
                workspace.knowledge_page(cx).update(cx, |ai, cx| {
                    assert!(ai.focus_settings_input(SettingsInput::KnowledgeDocumentTitle, cx));
                    assert!(ai.replace_settings_input(
                        SettingsInput::KnowledgeDocumentTitle,
                        None,
                        "Runbook",
                        cx,
                    ));
                });
            });
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        workspace.read_with(cx, |workspace, cx| {
            assert!(
                !workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_document_dialog_open()
            );
            let store = workspace.knowledge_page(cx).read(cx).rag_store();
            let documents =
                oxideterm_ai::rag_list_documents(&store, &collection_id, None, None).unwrap();
            assert_eq!(documents.documents.len(), 1);
            assert_eq!(documents.documents[0].title, "Runbook");
        });

        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_knowledge_document_dialog(collection_id.clone(), true, window, cx);
                workspace.knowledge_page(cx).update(cx, |ai, cx| {
                    assert!(ai.focus_settings_input(SettingsInput::KnowledgeDocumentTitle, cx));
                });
            });
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_document_dialog_open()
            );
        });

        cx.update(|_window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.knowledge_page(cx).update(cx, |ai, cx| {
                    assert!(ai.replace_settings_input(
                        SettingsInput::KnowledgeDocumentTitle,
                        Some(0..0),
                        "Second",
                        cx,
                    ));
                });
                assert!(workspace.set_ime_selection_from_anchor(
                    WorkspaceImeTarget::Settings(SettingsInput::KnowledgeDocumentTitle),
                    0,
                    1,
                ));
            });
        });
        cx.simulate_keystrokes("ctrl-enter");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_document_dialog_open()
            );
            let store = workspace.knowledge_page(cx).read(cx).rag_store();
            let documents =
                oxideterm_ai::rag_list_documents(&store, &collection_id, None, None).unwrap();
            assert_eq!(documents.documents.len(), 1);
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                Some(SettingsInput::KnowledgeDocumentTitle),
                "a modified Enter must keep focus in the dialog input"
            );
        });

        // Tab enters the footer at Cancel, cycles to Confirm, then wraps back to
        // the input; Shift+Tab walks the same cycle backwards.
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace.standard_confirm_focus_owner(),
                Some(ConfirmDialogAction::Cancel)
            );
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                None
            );
        });
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, _| {
            assert_eq!(
                workspace.standard_confirm_focus_owner(),
                Some(ConfirmDialogAction::Confirm)
            );
        });
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(workspace.standard_confirm_focus_owner(), None);
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                Some(SettingsInput::KnowledgeDocumentTitle)
            );
        });
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace.standard_confirm_focus_owner(),
                Some(ConfirmDialogAction::Confirm)
            );
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                None
            );
        });
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, _| {
            assert_eq!(
                workspace.standard_confirm_focus_owner(),
                Some(ConfirmDialogAction::Cancel)
            );
        });
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                Some(SettingsInput::KnowledgeDocumentTitle)
            );
            assert_eq!(workspace.standard_confirm_focus_owner(), None);
        });

        // Confirming an empty title from the footer must return ownership to the
        // input instead of leaving neither the input nor the footer focused.
        cx.update(|_window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.knowledge_page(cx).update(cx, |ai, cx| {
                    assert!(ai.replace_settings_input(
                        SettingsInput::KnowledgeDocumentTitle,
                        Some(0..6),
                        "",
                        cx,
                    ));
                });
            });
        });
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_document_dialog_open()
            );
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                Some(SettingsInput::KnowledgeDocumentTitle),
                "an empty title must keep keyboard ownership in the input"
            );
            assert_eq!(workspace.standard_confirm_focus_owner(), None);
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert!(
                !workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_document_dialog_open()
            );
            assert!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input()
                    .is_none()
            );
            assert!(workspace.selected_ime_range.is_none());
            assert!(workspace.ime_marked_text.is_none());
            assert!(workspace.standard_confirm_focus().is_none());
        });

        // If the title input is somehow focused while the dialog is closed, Escape
        // must still reach the shared cleanup instead of leaving focus stuck.
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.knowledge_page(cx).update(cx, |ai, cx| {
                    assert!(ai.focus_settings_input(SettingsInput::KnowledgeDocumentTitle, cx));
                    assert!(!ai.knowledge_document_dialog_open());
                });
            });
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input(),
                None,
                "Escape must release the focused dialog input"
            );
            assert!(workspace.selected_ime_range.is_none());
            assert!(workspace.ime_marked_text.is_none());
        });
    }
}

fn terminal_tab_capture_blocked_by_workspace_ui(
    active_ime_target: bool,
    quick_commands_focused: bool,
) -> bool {
    // Text inputs, command palettes, and quick commands own Tab semantics while
    // they are active. The terminal fallback only handles the platform
    // focus-traversal path that would otherwise swallow a real terminal Tab.
    active_ime_target || quick_commands_focused
}

impl WorkspaceApp {
    pub(in crate::workspace) fn begin_ai_clear_all_confirm_exit(
        &mut self,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.begin_ai_chat_confirm_exit(confirmed, cx)
    }

    pub(in crate::workspace) fn begin_ai_delete_message_confirm_exit(
        &mut self,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.begin_ai_chat_confirm_exit(confirmed, cx)
    }

    fn begin_ai_chat_confirm_exit(&mut self, confirmed: bool, cx: &mut Context<Self>) -> bool {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        let (started, effect) = self.ai.state.update(cx, |ai, cx| {
            ai.begin_chat_confirm_exit(confirmed, delay, cx)
        });
        if let Some(effect) = effect {
            match effect {
                ai_state::AiChatConfirmEffect::ClearAll => self.clear_ai_conversations(cx),
                ai_state::AiChatConfirmEffect::DeleteMessage { message_id } => {
                    self.delete_ai_message(&message_id, cx);
                }
            }
        }
        started
    }

    pub(in crate::workspace) fn begin_node_disconnect_confirm_exit(
        &mut self,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> (bool, Option<WorkspaceOverlayConfirmEffect>) {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        self.overlay.update(cx, |overlay, cx| {
            overlay.begin_confirm_exit(confirmed, delay, cx)
        })
    }

    pub(in crate::workspace) fn begin_tab_close_confirm_exit(
        &mut self,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> (bool, Option<TabCloseConfirm>) {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        self.tab_host.update(cx, |tab_host, cx| {
            tab_host.begin_close_confirm_exit(confirmed, delay, cx)
        })
    }

    pub(in crate::workspace) fn begin_keybinding_reset_all_confirm_exit(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        self.settings_workspace.update(cx, |settings, cx| {
            settings.begin_keybinding_reset_confirm_exit(delay, cx)
        })
    }
    pub(super) fn search_visible(&self, cx: &App) -> bool {
        self.active_pane_id(cx)
            .and_then(|id| self.search.panes.get(&id))
            .is_some_and(|search| search.visible)
    }

    pub(super) fn focused_search_pane(&self, cx: &App) -> Option<PaneId> {
        let pane_id = self.search.focused?;
        if !self
            .search
            .panes
            .get(&pane_id)
            .is_some_and(|search| search.visible)
        {
            return None;
        }
        let host = self.tab_host.read(cx);
        let tab = host
            .tabs()
            .iter()
            .find(|tab| tab.active_pane_id == Some(pane_id))?;
        if self.active_tab_id(cx) != Some(tab.id) && !host.is_outside_main_window(tab.id) {
            return None;
        }
        let owner = host.detached_window_handle(tab.id).or_else(|| {
            self.window_registry
                .handle_for_role(window_registry::WindowRole::Main)
        });
        // A remembered search focus in another native window cannot claim this window's keys.
        if cx
            .active_window()
            .is_some_and(|active| owner.is_none_or(|owner| owner.window_id() != active.window_id()))
        {
            return None;
        }
        Some(pane_id)
    }

    fn focus_search_pane(&mut self, pane_id: PaneId, cx: &mut Context<Self>) {
        let tab_id = self
            .tabs(cx)
            .iter()
            .find(|tab| {
                tab.root_pane
                    .as_ref()
                    .is_some_and(|root| root.contains_pane(pane_id))
            })
            .map(|tab| tab.id);
        let Some(tab_id) = tab_id else {
            return;
        };
        self.blur_text_inputs(cx);
        self.tab_host
            .update(cx, |host, _| host.set_active_pane(Some(tab_id), pane_id));
        if !self.tab_host.read(cx).is_outside_main_window(tab_id) {
            self.set_main_window_active_tab(Some(tab_id), cx);
        }
        self.search.focused = Some(pane_id);
    }

    pub(super) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        self.open_search_for_pane(pane_id, window, cx);
    }

    pub(super) fn open_search_for_pane(
        &mut self,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.blur_terminal_quick_commands_input(cx);
        self.focus_search_pane(pane_id, cx);
        self.search.open(pane_id);
        self.ensure_search_editor(pane_id, cx);
        self.focus_search_editor(pane_id, window, cx);
        if let Some(editor) = self
            .search
            .panes
            .get(&pane_id)
            .and_then(|search| search.editor.clone())
        {
            editor.update(cx, |editor, cx| editor.select_all(cx));
        }
        self.update_search_query_for_pane(pane_id, false, cx);
        cx.notify();
    }

    fn ensure_search_editor(&mut self, pane_id: PaneId, cx: &mut Context<Self>) {
        let Some(search) = self.search.panes.get(&pane_id) else {
            return;
        };
        if search.editor.is_some() {
            return;
        }
        let text = search.query.clone();
        let tokens = self.tokens;
        let placeholder = self.i18n.t("search.placeholder");
        let labels = self.search_editor_context_labels();
        let editor = TextEditorView::new_search_input(&text, &tokens, placeholder, labels, cx);
        let version = editor.read(cx).buffer().version();
        let subscription = cx.observe(&editor, move |this, editor, cx| {
            let version = editor.read(cx).buffer().version();
            let Some(search) = this.search.panes.get_mut(&pane_id) else {
                return;
            };
            if search.editor_version == version {
                return;
            }
            search.editor_version = version;
            let text = editor.read(cx).buffer().text();
            if search.query == text {
                return;
            }
            search.query = text;
            this.update_search_query_for_pane(pane_id, true, cx);
        });
        if let Some(search) = self.search.panes.get_mut(&pane_id) {
            search.editor = Some(editor);
            search.editor_version = version;
            search._editor_subscription = Some(subscription);
        }
    }

    fn search_editor_context_labels(&self) -> EditorContextMenuLabels {
        EditorContextMenuLabels {
            copy: self.i18n.t("menu.copy"),
            cut: self.i18n.t("fileManager.cut"),
            paste: self.i18n.t("menu.paste"),
            select_all: self.i18n.t("fileManager.selectAll"),
        }
    }

    fn focus_search_editor(
        &mut self,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search_pane(pane_id, cx);
        if let Some(editor) = self
            .search
            .panes
            .get(&pane_id)
            .and_then(|search| search.editor.as_ref())
        {
            window.focus(&editor.read(cx).focus_handle(cx), cx);
        }
    }

    pub(super) fn search_editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.search.panes.values().any(|search| {
            search.visible
                && search
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window))
        })
    }

    pub(super) fn handle_search_editor_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((pane_id, editor)) = self.search.panes.iter().find_map(|(pane_id, search)| {
            search
                .visible
                .then_some(search.editor.as_ref())
                .flatten()
                .filter(|editor| editor.read(cx).focus_handle(cx).is_focused(window))
                .map(|editor| (*pane_id, editor.clone()))
        }) else {
            return false;
        };
        if editor.update(cx, |editor, cx| {
            editor.marked_text_range(window, cx).is_some()
        }) {
            return false;
        }
        if crate::keybindings::keystroke_matches_action(
            &event.keystroke,
            "terminal.search",
            &self.settings_store.settings().keybindings.overrides,
        ) {
            editor.update(cx, |editor, cx| editor.select_all(cx));
            return true;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.search_next_for_pane(pane_id, !event.keystroke.modifiers.shift, cx),
            "escape" | "tab" => {
                if event.keystroke.key == "escape" {
                    self.hide_search(pane_id, cx);
                } else {
                    self.search.blur();
                }
                if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
                    pane.update(cx, |pane, cx| pane.focus(window, cx));
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn sync_search_editor_appearance(&self, cx: &mut Context<Self>) {
        let tokens = self.tokens;
        for search in self.search.panes.values() {
            if let Some(editor) = &search.editor {
                editor.update(cx, |editor, cx| {
                    editor.apply_runtime_settings(
                        &tokens,
                        tokens.metrics.font_family.to_string(),
                        tokens.metrics.ui_text_sm,
                        1.5,
                        false,
                        false,
                        cx,
                    );
                    editor.set_placeholder(Some(self.i18n.t("search.placeholder")), cx);
                    editor.set_context_menu_labels(self.search_editor_context_labels());
                });
            }
        }
    }

    pub(super) fn hide_search(&mut self, pane_id: PaneId, cx: &mut Context<Self>) {
        let was_visible = self
            .search
            .panes
            .get(&pane_id)
            .is_some_and(|search| search.visible);
        if self.search.close(pane_id) {
            self.ime_marked_text = None;
            self.clear_ime_selection();
        }
        if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
            pane.update(cx, |pane, cx| pane.set_search_query(None, None, cx));
        }
        if was_visible
            && self.tokens.motion.enabled
            && let Some(generation) = self.search.begin_exit(pane_id)
        {
            let timer =
                cx.background_executor()
                    .timer(oxideterm_gpui_ui::motion::exit_settle_duration(
                        &self.tokens,
                        oxideterm_gpui_ui::motion::MotionDuration::Micro,
                    ));
            cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = weak.update(cx, |this, cx| {
                    if this.search.finish_exit(pane_id, generation) {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane_id(cx) {
            self.hide_search(id, cx);
        }
        self.focus_active_pane(window, cx);
    }

    pub(super) fn update_search_query_for_pane(
        &mut self,
        pane_id: PaneId,
        reset_match: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = self.search.panes.get_mut(&pane_id) else {
            return;
        };
        if !search.visible {
            return;
        }
        let query = (!search.query.is_empty()).then(|| search.query.clone());
        if reset_match {
            search.active_match = query.as_ref().map(|_| 0);
        }
        if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
            let status = pane.read(cx).search_status();
            let status = if !reset_match && status.query == query {
                status
            } else {
                pane.update(cx, |pane, cx| {
                    pane.set_search_query_with_options(
                        query,
                        search.options,
                        search.active_match,
                        cx,
                    )
                })
            };
            search.sync_from_terminal(status);
        }
        cx.notify();
    }

    pub(super) fn search_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.active_pane_id(cx) {
            self.search_next_for_pane(id, forward, cx);
        }
    }

    pub(super) fn search_next_for_pane(
        &mut self,
        pane_id: PaneId,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
            let status = pane.update(cx, |pane, cx| pane.select_next_search_result(forward, cx));
            if let Some(search) = self.search.panes.get_mut(&pane_id) {
                search.sync_from_terminal(status);
            }
            cx.notify();
        }
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        if self.copy_remote_desktop(cx) {
            return;
        }
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.copy_to_clipboard(cx));
        }
    }

    pub(super) fn paste(&mut self, cx: &mut Context<Self>) {
        if self.paste_remote_desktop(cx) {
            return;
        }
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.paste_from_clipboard(cx));
        }
    }

    pub(super) fn clear_active_terminal_screen(&mut self, cx: &mut Context<Self>) -> bool {
        let terminal_active = self.active_tab(cx).is_some_and(|tab| {
            matches!(
                tab.kind,
                TabKind::LocalTerminal
                    | TabKind::SshTerminal
                    | TabKind::MoshTerminal
                    | TabKind::EtTerminal
                    | TabKind::Workspace
            )
        });
        if !terminal_active {
            return false;
        }
        let Some(pane) = self.active_pane(cx) else {
            return false;
        };
        // Clear host-owned emulator state without writing control bytes into PTYs or serial
        // links.
        pane.update(cx, |pane, cx| pane.clear_buffer(cx));
        true
    }

    pub(super) fn cut(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pane) = self.active_pane(cx) else {
            return false;
        };
        pane.update(cx, |pane, cx| pane.cut_to_clipboard(cx))
    }

    pub(super) fn toggle_privacy_mode(&mut self, cx: &mut Context<Self>) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        self.privacy_mode = !self.privacy_mode;
        oxideterm_gpui_ui::set_privacy_mode(self.privacy_mode);
        self.connections
            .session_manager
            .update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(super) fn toggle_zen_mode(&mut self, cx: &mut Context<Self>) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        let settings = self.settings_store.settings_mut();
        let entering = !settings.sidebar_ui.zen_mode;
        settings.sidebar_ui.zen_mode = entering;
        // The exit affordance belongs to zen mode only; both directions reset it
        // so a pending hover hide can never resurrect it after leaving.
        self.zen_exit.reset();
        let right_available =
            self.rails.context_panel == ContextSidebarPanel::HostTools || settings.ai.enabled;
        self.rails
            .set_zen_mode(entering, right_available, &self.tokens);
        if entering {
            self.clear_ai_sidebar_keyboard_focus(cx);
            const ZEN_HINT_TTL: Duration = Duration::from_millis(2500);
            let label = tabs::effective_shortcut_label(
                "app.zenMode",
                &self.settings_store.settings().keybindings.overrides,
            )
            .map_or_else(
                || self.i18n.t("zen_mode.hint_unbound"),
                |shortcut| {
                    self.i18n
                        .t("zen_mode.hint")
                        .replace("{{shortcut}}", &shortcut)
                },
            );
            self.apply_workspace_overlay_intent(
                WorkspaceOverlayIntent::ShowZenHint {
                    ttl: ZEN_HINT_TTL,
                    label,
                },
                cx,
            );
        } else {
            self.apply_workspace_overlay_intent(WorkspaceOverlayIntent::ClearZenHint, cx);
        }
        cx.notify();
    }

    /// Reveals the zen-mode exit affordance from the top hover strip.
    fn show_zen_exit_affordance(&mut self, cx: &mut Context<Self>) {
        let zen_mode = self.settings_store.settings().sidebar_ui.zen_mode;
        if self.zen_exit.reveal(zen_mode) {
            // The entry toast and this affordance say the same thing; once the
            // user finds the pointer path, the transient toast has done its job.
            self.apply_workspace_overlay_intent(WorkspaceOverlayIntent::ClearZenHint, cx);
            cx.notify();
        }
    }

    /// Hides the affordance after the pointer leaves it, unless the pointer
    /// returns first (the generation bump in `show_zen_exit_affordance` cancels it).
    fn schedule_zen_exit_hide(&mut self, cx: &mut Context<Self>) {
        let Some(generation) = self.zen_exit.schedule_hide() else {
            return;
        };
        let timer = cx.background_executor().timer(zen_exit::HIDE_DELAY);
        cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                if this.zen_exit.apply_hide(generation) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Tracks the pill's own hover state so a hide scheduled by the hot strip
    /// cannot fire while the pointer sits on the pill.
    pub(in crate::workspace) fn set_zen_exit_pill_hovered(
        &mut self,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.zen_exit.set_pill_hovered(hovered) {
            return;
        }
        self.apply_zen_exit_hover_change(hovered, cx);
    }

    /// Tracks the reveal strip symmetrically with the pill so a stray pill leave
    /// cannot retire the affordance while the pointer still owns the strip.
    pub(in crate::workspace) fn set_zen_exit_hot_zone_hovered(
        &mut self,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.zen_exit.set_hot_zone_hovered(hovered) {
            return;
        }
        self.apply_zen_exit_hover_change(hovered, cx);
    }

    /// Shared enter/leave policy for both hover regions: revealing clears the
    /// entry toast, leaving schedules the delayed retire.
    fn apply_zen_exit_hover_change(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.show_zen_exit_affordance(cx);
        } else {
            self.schedule_zen_exit_hide(cx);
        }
    }

    pub(super) fn adjust_terminal_font_size(&mut self, delta: i64, cx: &mut Context<Self>) {
        let current = self.settings_store.settings().terminal.font_size;
        let Some(next) = adjusted_terminal_font_size(current, delta) else {
            return;
        };
        self.edit_settings(|settings| settings.terminal.font_size = next, cx);
        self.show_terminal_font_size_hud(next, cx);
    }

    pub(super) fn reset_terminal_font_size(&mut self, cx: &mut Context<Self>) {
        self.edit_settings(
            |settings| settings.terminal.font_size = TERMINAL_FONT_SIZE_DEFAULT,
            cx,
        );
        self.show_terminal_font_size_hud(TERMINAL_FONT_SIZE_DEFAULT, cx);
    }

    fn show_terminal_font_size_hud(&mut self, font_size: i64, cx: &mut Context<Self>) {
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::ShowTerminalFontSizeHud {
                font_size,
                ttl: TERMINAL_FONT_SIZE_HUD_DURATION,
            },
            cx,
        );
    }

    pub(super) fn dispatch_registered_keybinding(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((definition, combo)) = crate::keybindings::matched_action_for_keystroke(
            &event.keystroke,
            &self.settings_store.settings().keybindings.overrides,
        ) else {
            return false;
        };

        let terminal_active = self.keyboard_content_tab(cx).is_some_and(|tab| {
            matches!(
                tab.kind,
                TabKind::LocalTerminal
                    | TabKind::SshTerminal
                    | TabKind::MoshTerminal
                    | TabKind::EtTerminal
                    | TabKind::Workspace
            )
        });
        if matches!(
            definition.scope,
            crate::keybindings::ActionScope::Terminal | crate::keybindings::ActionScope::Split
        ) && !terminal_active
        {
            return false;
        }

        let terminal_panel_open = self.focused_search_pane(cx).is_some()
            || self.ai.state.read(cx).terminal_inline_panel().open
            || self.context_sidebar_visible();
        if !crate::keybindings::action_allowed_by_terminal_behavior(
            definition,
            &combo,
            terminal_active,
            terminal_panel_open,
        ) {
            return false;
        }

        self.dispatch_keybinding_action(&definition.id, window, cx)
    }

    pub(super) fn registered_keybinding_matches(&self, event: &KeyDownEvent) -> bool {
        // Tauri's capture dispatcher checks built-in actions before plugin
        // keybindings. Even when terminal gating lets the key pass through, the
        // plugin layer must not steal a built-in combo.
        crate::keybindings::matched_action_for_keystroke(
            &event.keystroke,
            &self.settings_store.settings().keybindings.overrides,
        )
        .is_some()
    }

    pub(super) fn dispatch_keybinding_action(
        &mut self,
        action_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action_id {
            "app.newTerminal" => self.tab_shortcut(
                oxideterm_gpui_shell::shortcuts::TabShortcut::New,
                window,
                cx,
            ),
            "app.shellLauncher" => self.open_local_shell_launcher(cx),
            "app.closeTab" => self.request_close_active_tab(window, cx),
            "app.closeOtherTabs" => self.request_close_other_tabs_or_active_pane(window, cx),
            "app.newConnection" => self.open_new_connection_form(window, cx),
            "app.settings" => self.open_settings(window, cx),
            "app.toggleSidebar" => self.toggle_sidebar(cx),
            "app.commandPalette" => self.open_command_palette(window, cx),
            "app.zenMode" => self.toggle_zen_mode(cx),
            "app.privacyMode" => self.toggle_privacy_mode(cx),
            "app.nextTab" => self.next_tab(true, window, cx),
            "app.prevTab" => self.next_tab(false, window, cx),
            "app.navBack" => self.navigate_tab_history(false, window, cx),
            "app.navForward" => self.navigate_tab_history(true, window, cx),
            "app.goToTab1" => self.go_to_tab(0, window, cx),
            "app.goToTab2" => self.go_to_tab(1, window, cx),
            "app.goToTab3" => self.go_to_tab(2, window, cx),
            "app.goToTab4" => self.go_to_tab(3, window, cx),
            "app.goToTab5" => self.go_to_tab(4, window, cx),
            "app.goToTab6" => self.go_to_tab(5, window, cx),
            "app.goToTab7" => self.go_to_tab(6, window, cx),
            "app.goToTab8" => self.go_to_tab(7, window, cx),
            "app.goToTab9" => self.go_to_tab(8, window, cx),
            "app.fontIncrease" => self.adjust_terminal_font_size(1, cx),
            "app.fontDecrease" => self.adjust_terminal_font_size(-1, cx),
            "app.fontReset" => self.reset_terminal_font_size(cx),
            "app.showShortcuts" => self.open_shortcuts_modal(cx),
            "terminal.search" => self.open_search(window, cx),
            "terminal.copy" => self.copy(cx),
            "terminal.cut" => {
                let _ = self.cut(cx);
            }
            "terminal.paste" => self.paste(cx),
            "terminal.clearScreen" => {
                self.clear_active_terminal_screen(cx);
            }
            "terminal.aiPanel" => {
                self.toggle_terminal_ai_inline_panel(window, cx);
            }
            "terminal.recording" => self.toggle_active_terminal_recording(cx),
            "terminal.toggleFreeTypeMode" => self.toggle_free_type_mode(cx),
            "terminal.duplicate" => self.duplicate_active_terminal(window, cx),
            "terminal.closePanel" => self.close_terminal_panel(window, cx),
            "split.horizontal" => self.split_active_pane(SplitDirection::Horizontal, window, cx),
            "split.vertical" => self.split_active_pane(SplitDirection::Vertical, window, cx),
            "split.closePane" => self.close_active_pane(window, cx),
            "split.navLeft" => self.focus_adjacent_pane(false, window, cx),
            "split.navRight" => self.focus_adjacent_pane(true, window, cx),
            "palette.eventLog" => {
                // Tauri switches the Activity panel to the event log before
                // opening it, so the palette shortcut must not land on
                // Notifications when the previous activity view was different.
                self.notification_center.active_view = WorkspaceActivityView::EventLog;
                self.open_notification_center_tab(window, cx);
            }
            "palette.aiSidebar" => {
                let _ = self.toggle_ai_sidebar(cx);
            }
            "palette.broadcast" => self.toggle_terminal_broadcast(cx),
            _ => return false,
        }
        true
    }

    pub(super) fn toggle_free_type_mode(&mut self, cx: &mut Context<Self>) {
        let enabled = !self.settings_store.settings().terminal.free_type_mode;
        // Route through the shared settings path so every open terminal receives
        // the new preference without changing terminal or SSH session ownership.
        self.edit_settings(|settings| settings.terminal.free_type_mode = enabled, cx);
        self.push_command_palette_toast(
            self.i18n.t("settings_view.terminal.free_type_mode"),
            Some(self.i18n.t(if enabled {
                "common.enabled"
            } else {
                "common.disabled"
            })),
            TerminalNoticeVariant::Default,
            cx,
        );
    }

    fn close_terminal_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_terminal_command_overlays(cx) {
            return;
        }
        if self.search_visible(cx) {
            self.close_search(window, cx);
            return;
        }
        if self.ai.state.read(cx).terminal_inline_panel().open {
            self.close_terminal_ai_inline_panel(window, cx);
            return;
        }
        if self.context_sidebar_visible() {
            self.collapse_context_sidebar(cx);
            self.focus_active_pane(window, cx);
        }
    }

    pub(in crate::workspace) fn close_terminal_command_overlays(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dismiss_terminal_recording_menu() {
            cx.notify();
            return true;
        }
        if self.dismiss_terminal_highlight_popover() {
            cx.notify();
            return true;
        }
        if self.dismiss_terminal_broadcast_menu(cx) {
            cx.notify();
            return true;
        }

        if self.close_terminal_cwd_picker(cx) {
            cx.notify();
            return true;
        }

        if self.close_terminal_git_branch_picker(cx) {
            cx.notify();
            return true;
        }

        if self.close_terminal_project_panel(cx) {
            cx.notify();
            return true;
        }

        if self
            .terminal_command_sender
            .update(cx, |sender, _cx| sender.dismiss_compact_suggestions())
        {
            cx.notify();
            return true;
        }

        false
    }

    pub(super) fn handle_terminal_command_overlay_escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key.as_str() != "escape" || event.keystroke.modifiers.platform {
            return false;
        }

        if self.close_terminal_command_overlays(cx) {
            return true;
        }
        // A dock must not consume Escape from a focused shell or terminal application.
        if self.focus_handle.is_focused(window) && self.terminal.read(cx).quick_commands.is_open() {
            self.close_terminal_quick_commands_panel(cx);
            self.focus_active_pane(window, cx);
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn toggle_terminal_broadcast(&mut self, cx: &mut Context<Self>) {
        let active = self.active_pane_id(cx);
        let member = active.and_then(|pane| self.terminal.read(cx).sync_groups().member(pane));
        self.terminal.update(cx, |terminal, _| {
            if let Some(member) = member {
                if member.isolated {
                    if let Some(pane) = active {
                        terminal.sync_groups_mut().toggle_isolated(pane);
                    }
                } else {
                    terminal.sync_groups_mut().toggle_enabled(member.group);
                }
            } else {
                terminal.set_broadcast_menu_open(true);
            }
        });
        cx.notify();
    }

    pub(in crate::workspace) fn toggle_terminal_sync_isolation(
        &mut self,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) {
        self.terminal.update(cx, |terminal, _| {
            terminal.sync_groups_mut().toggle_isolated(pane)
        });
        cx.notify();
    }

    pub(in crate::workspace) fn terminal_sync_group_name(
        &self,
        group: Option<uuid::Uuid>,
    ) -> String {
        group
            .and_then(|id| {
                self.terminal_broadcast_groups()
                    .iter()
                    .find(|group| group.id == id)
            })
            .map(|group| group.name.clone())
            .unwrap_or_else(|| self.i18n.t("terminal.broadcast.temporary_group"))
    }

    pub(in crate::workspace) fn dismiss_terminal_broadcast_menu(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        // Broadcast target selection is rendered as a Radix-style context menu.
        // Keep Esc, outside click, command overlay close, and toolbar toggles
        // on the same owner path instead of mutating the open flag ad hoc.
        self.terminal
            .update(cx, |terminal, _cx| terminal.dismiss_broadcast_menu())
    }

    pub(in crate::workspace) fn toggle_terminal_broadcast_menu(&mut self, cx: &mut Context<Self>) {
        // Opening the broadcast target menu replaces sibling terminal command
        // popovers, matching browser overlay ownership where only one floating
        // command surface receives pointer/wheel events at a time.
        let should_open = !self.terminal.read(cx).broadcast_menu_open();
        self.dismiss_terminal_broadcast_menu(cx);
        if should_open {
            self.blur_terminal_quick_commands_input(cx);
            self.dismiss_terminal_recording_menu();
            self.dismiss_terminal_highlight_popover();
            self.close_terminal_cwd_picker(cx);
            self.close_terminal_git_branch_picker(cx);
            self.close_terminal_project_panel(cx);
            self.terminal.update(cx, |terminal, _cx| {
                terminal.set_broadcast_menu_open(true);
            });
        }
    }

    pub(super) fn handle_workspace_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_window_modal_owner(cx).is_some() || self.audit.read(cx).owns_keyboard(window)
        {
            return;
        }
        if self.session_sort_menu_open {
            if event.keystroke.key == "escape" {
                self.session_sort_menu_open = false;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if self.handle_context_tools_menu_key(&event.keystroke.key, window, cx) {
            cx.stop_propagation();
            return;
        }

        if self.search_editor_focused(window, cx)
            || self.terminal_command_sender_editor_focused(window, cx)
            || self.quick_command_text_editor_focused(window, cx)
            || self.batch_add_text_editor_focused(window, cx)
        {
            // Child editor handlers own the bubble path while focused.
            return;
        }
        if active_ime_should_defer_input_key(
            self.active_ime_target(cx).is_some(),
            self.ime_marked_text.is_some(),
            &event.keystroke,
        ) {
            // The capture handler deliberately lets platform text input own text
            // and IME composition keys; the bubble fallback must follow the same
            // rule so inputs do not append or activate once per key path.
            return;
        }

        if self.handle_knowledge_input_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }

        if self.active_ime_target(cx) == Some(ime::WorkspaceImeTarget::ActiveSessionSearch) {
            if event.keystroke.key == "escape" {
                self.session_search_query.clear();
                self.session_search_open = false;
                self.begin_disclosure_motion("session-search".into(), false, cx);
                self.clear_ime_selection();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }

        if self.connection_form_state(cx).form.is_some() {
            let _ = self.handle_new_connection_key(event, window, cx);
            return;
        }

        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;

        if self.terminal.read(cx).command_panel_input_focused
            && self.terminal.read(cx).broadcast_group_editor().is_some()
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
        {
            match key {
                "escape" => {
                    self.terminal.update(cx, |terminal, _cx| {
                        terminal.cancel_broadcast_group_edit();
                    });
                    self.clear_ime_selection();
                    cx.notify();
                    return;
                }
                "enter" => {
                    self.commit_terminal_broadcast_group_edit(cx);
                    return;
                }
                _ => {}
            }
        }

        if self.handle_native_plugin_confirm_key(event, cx) {
            return;
        }

        if self.handle_ai_settings_confirm_key(event, cx) {
            return;
        }

        if self.handle_ai_sidebar_confirm_key(event, cx) {
            return;
        }

        if self.handle_settings_confirm_key(event, cx) {
            return;
        }

        if self.handle_ai_mcp_add_dialog_key(event, cx) {
            return;
        }

        if self.handle_oxide_dialog_footer_key(event, cx) {
            return;
        }

        if self.handle_cloud_sync_confirm_key(event, cx) {
            return;
        }

        if self.handle_cloud_sync_select_key(event, cx) {
            return;
        }

        let selector_visible = self.context_sidebar_visible()
            && self.rails.context_panel == ContextSidebarPanel::HostTools;
        if self.handle_host_tools_key(
            HostToolsKeyRoute::Sidebar { selector_visible },
            event,
            window,
            cx,
        ) {
            return;
        }
        if self.active_surface == ActiveSurface::Settings && self.open_settings_select.is_some() {
            if self
                .open_settings_select
                .and_then(SettingsSelect::theme_target)
                .is_some()
                && self.handle_appearance_theme_select_key(event, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if key == "escape" && !modifiers.platform {
                self.close_settings_select();
                cx.notify();
            }
            return;
        }

        if self.focused_settings_input.is_some()
            || self
                .settings_workspace
                .read(cx)
                .settings_entity_focused_input()
                .is_some()
            || self
                .knowledge_page(cx)
                .read(cx)
                .focused_settings_input()
                .is_some()
        {
            let _ = self.handle_settings_input_key(event, cx);
            return;
        }

        let quick_commands_focused = {
            let quick_commands = &self.terminal.read(cx).quick_commands;
            quick_commands.is_open() && quick_commands.focused_input().is_some()
        };
        if quick_commands_focused {
            self.handle_quick_commands_key(event, window, cx);
            return;
        }

        if self.handle_terminal_cwd_picker_key(event, window, cx) {
            return;
        }

        if self.handle_terminal_git_branch_picker_key(event, cx) {
            return;
        }

        if self.handle_terminal_project_panel_key(event, cx) {
            return;
        }

        if self.handle_terminal_command_overlay_escape(event, window, cx) {
            return;
        }

        if self.handle_ai_inline_panel_key(event, window, cx) {
            return;
        }

        if self.ai_sidebar_visible()
            && (self.ai.state.read(cx).chat_ui().input_focused
                || self.ai.state.read(cx).model_selector_search_focused())
        {
            let _ = self.handle_ai_sidebar_key(event, cx);
            return;
        }

        if self.terminal.read(cx).cast_search_focused() {
            self.handle_terminal_cast_search_key(event, cx);
            return;
        }

        if self.active_session_manager_input(cx).is_some() {
            let _ = self.handle_session_manager_key(event, cx);
            return;
        }

        if self.sftp_view().read(cx).focused_input().is_some()
            || (self.sftp_focused_surface == sftp::SftpSurfaceId::Sidebar
                && self.focus_handle.is_focused(window)
                && !self.rails.left.collapsed()
                && self.sidebar_hosts_embedded_sftp()
                && self.embedded_sftp_target(cx).is_some())
            || self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Sftp)
        {
            let _ = self.handle_sftp_key(event, window, cx);
            return;
        }

        if self
            .active_content_tab(cx)
            .is_some_and(|tab| tab.kind == TabKind::Graphics)
            && self.graphics.read(cx).focused_input().is_some()
        {
            let _ = self.handle_graphics_key(event, cx);
            return;
        }

        let close_panel_shortcut = crate::keybindings::keystroke_matches_action(
            &event.keystroke,
            "terminal.closePanel",
            &self.settings_store.settings().keybindings.overrides,
        );

        if close_panel_shortcut && self.focused_search_pane(cx).is_some() {
            self.close_search(window, cx);
            return;
        }

        if close_panel_shortcut && self.context_sidebar_visible() {
            self.collapse_context_sidebar(cx);
            self.focus_active_pane(window, cx);
            return;
        }

        if self.active_surface == ActiveSurface::Settings && key == "escape" && !modifiers.platform
        {
            self.close_settings(window, cx);
            return;
        }

        if self.focused_search_pane(cx).is_some() && !modifiers.platform {
            match key {
                "escape" => self.close_search(window, cx),
                "enter" => self.search_next(!modifiers.shift, cx),
                "backspace" => {
                    self.handle_active_text_input_delete_selection(&event.keystroke, cx);
                }
                _ => {}
            }
            return;
        }

        if self
            .active_content_tab(cx)
            .is_some_and(|tab| tab.kind == TabKind::SessionManager)
        {
            if (modifiers.platform || modifiers.control) && !modifiers.alt && key == "a" {
                self.connections
                    .session_manager
                    .update(cx, |manager, cx| manager.select_all_sessions(cx));
                return;
            }
            if !modifiers.platform
                && !modifiers.control
                && !modifiers.alt
                && matches!(key, "delete" | "backspace")
                && !self
                    .connections
                    .session_manager
                    .read(cx)
                    .selected_items
                    .is_empty()
            {
                self.connections
                    .session_manager
                    .update(cx, |manager, cx| manager.request_selected_delete(cx));
                return;
            }
            if !modifiers.platform
                && !modifiers.control
                && !modifiers.alt
                && key == "escape"
                && self
                    .connections
                    .session_manager
                    .update(cx, |manager, cx| manager.exit_multi_select_mode(cx))
            {
                return;
            }
        }

        if self.forward_unhandled_key_to_active_terminal(event, window, cx) {
            return;
        }
    }

    pub(super) fn forward_terminal_tab_from_capture(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !terminal_tab_capture_keystroke(&event.keystroke) {
            return false;
        }

        if terminal_tab_capture_blocked_by_workspace_ui(
            self.active_ime_target(cx).is_some(),
            self.terminal
                .read(cx)
                .quick_commands
                .focused_input()
                .is_some(),
        ) {
            return false;
        }

        self.forward_unhandled_key_to_active_terminal(event, window, cx)
    }

    fn forward_unhandled_key_to_active_terminal(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // An inline IDE keeps the terminal tab identity while owning its content.
        // Unhandled text must reach the IDE input handler, never the hidden PTY.
        if self.active_ide_surface(cx).is_some() {
            return false;
        }

        let terminal_active = self.active_tab(cx).is_some_and(|tab| {
            matches!(
                tab.kind,
                TabKind::LocalTerminal
                    | TabKind::SshTerminal
                    | TabKind::MoshTerminal
                    | TabKind::EtTerminal
                    | TabKind::Workspace
            )
        });
        if !terminal_active {
            return false;
        }

        let Some(pane) = self.active_pane(cx) else {
            return false;
        };
        let handled = pane.update(cx, |pane, cx| pane.handle_unfocused_key(event, cx));
        if handled {
            // The pane encoder wrote a terminal control sequence. Stop here so
            // GPUI focus traversal or default widget handling cannot also run.
            window.prevent_default();
            cx.stop_propagation();
        }
        handled
    }

    pub(super) fn standard_confirm_focus(&self) -> Option<ConfirmDialogAction> {
        self.standard_confirm_focused_action
    }

    pub(super) fn standard_confirm_focus_owner(&self) -> Option<ConfirmDialogAction> {
        self.standard_confirm_focused_action
    }

    pub(super) fn reset_standard_confirm_focus(&mut self) {
        // Tauri useConfirm does not paint a default footer button highlight.
        // Keyboard activation still falls back to Cancel inside
        // handle_standard_confirm_key; visible focus appears only after an
        // explicit Tab/arrow navigation writes an action owner.
        self.standard_confirm_focused_action = None;
    }

    pub(super) fn set_standard_confirm_focus(&mut self, action: ConfirmDialogAction) {
        self.standard_confirm_focused_action = Some(action);
    }

    pub(super) fn clear_standard_confirm_focus(&mut self) {
        self.standard_confirm_focused_action = None;
    }

    pub(super) fn handle_standard_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> Option<ConfirmKeyboardAction> {
        if event.keystroke.modifiers.platform || event.keystroke.modifiers.control {
            return None;
        }

        match browser_behavior::modal_footer_key_action(
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.shift,
            &CONFIRM_DIALOG_FOOTER_ACTIONS,
            self.standard_confirm_focused_action,
            ConfirmDialogAction::Cancel,
        ) {
            Some(browser_behavior::ModalFooterKeyAction::Cancel) => {
                self.clear_standard_confirm_focus();
                Some(ConfirmKeyboardAction::Cancel)
            }
            Some(browser_behavior::ModalFooterKeyAction::Focus(action)) => {
                self.standard_confirm_focused_action = Some(action);
                cx.notify();
                Some(ConfirmKeyboardAction::Handled)
            }
            Some(browser_behavior::ModalFooterKeyAction::Activate(action)) => {
                self.clear_standard_confirm_focus();
                Some(match action {
                    ConfirmDialogAction::Cancel => ConfirmKeyboardAction::Cancel,
                    ConfirmDialogAction::Confirm => ConfirmKeyboardAction::Confirm,
                })
            }
            None => None,
        }
    }

    pub(super) fn handle_settings_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .settings_workspace
            .read(cx)
            .ssh_config_import_dialog_open()
        {
            if event.keystroke.key.as_str() == "escape" {
                self.close_settings_ssh_config_import_dialog(cx);
            }
            // The import dialog owns keyboard input while it is mounted.
            true
        } else if self.handle_keybinding_reset_confirm_key(event, cx) {
            true
        } else if self.handle_knowledge_delete_confirm_key(event, cx) {
            true
        } else if self.handle_knowledge_document_dialog_key(event, cx) {
            true
        } else if self.handle_knowledge_collection_dialog_key(event, cx) {
            true
        } else {
            self.handle_settings_data_directory_confirm_key(event, cx)
        }
    }

    pub(super) fn handle_keybinding_reset_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .settings_workspace
            .read(cx)
            .keybinding_reset_confirm_snapshot()
            .is_some_and(|snapshot| snapshot.phase == oxideterm_gpui_ui::motion::ExitPhase::Visible)
        {
            return false;
        }
        let key_action = self.settings_workspace.update(cx, |settings, cx| {
            settings.handle_keybinding_reset_confirm_key(
                event.keystroke.key.as_str(),
                event.keystroke.modifiers.shift,
                event.keystroke.modifiers.platform || event.keystroke.modifiers.control,
                cx,
            )
        });
        match key_action {
            Some(settings::KeybindingResetConfirmKeyAction::Cancel) => {
                self.begin_keybinding_reset_all_confirm_exit(cx);
                cx.notify();
                true
            }
            Some(settings::KeybindingResetConfirmKeyAction::Confirm) => {
                if self.begin_keybinding_reset_all_confirm_exit(cx) {
                    self.reset_all_keybindings(cx);
                }
                true
            }
            Some(settings::KeybindingResetConfirmKeyAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_settings_data_directory_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .settings_workspace
            .read(cx)
            .data_directory_confirm_is_visible()
        {
            return false;
        }
        match self.handle_standard_confirm_key(event, cx) {
            Some(ConfirmKeyboardAction::Cancel) => {
                self.cancel_settings_data_directory_confirm(cx);
                true
            }
            Some(ConfirmKeyboardAction::Confirm) => {
                self.confirm_settings_data_directory(cx);
                true
            }
            Some(ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_knowledge_collection_dialog_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_create_dialog_open()
        {
            return false;
        }
        let Some(action) = self.knowledge_dialog_input_key_action(
            event,
            SettingsInput::KnowledgeCollectionName,
            cx,
        ) else {
            return false;
        };
        match action {
            browser_behavior::ModalFooterInputKeyAction::Cancel => {
                self.dismiss_knowledge_collection_dialog(cx);
                true
            }
            browser_behavior::ModalFooterInputKeyAction::FocusInput => {
                self.knowledge_page(cx).update(cx, |entity, cx| {
                    entity.focus_settings_input(SettingsInput::KnowledgeCollectionName, cx);
                });
                self.clear_standard_confirm_focus();
                self.show_active_input_caret(cx);
                cx.notify();
                true
            }
            browser_behavior::ModalFooterInputKeyAction::FocusFooter(action) => {
                self.clear_knowledge_dialog_input_state(cx);
                self.set_standard_confirm_focus(action);
                cx.notify();
                true
            }
            browser_behavior::ModalFooterInputKeyAction::Activate(action) => {
                self.clear_standard_confirm_focus();
                if action == ConfirmDialogAction::Cancel {
                    self.dismiss_knowledge_collection_dialog(cx);
                    return true;
                }
                if self
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_new_collection_name()
                    .trim()
                    .is_empty()
                {
                    // The primary action is disabled for an empty value; return
                    // keyboard ownership to the input instead of leaving neither
                    // the input nor the footer focused.
                    self.knowledge_page(cx).update(cx, |entity, cx| {
                        entity.focus_settings_input(SettingsInput::KnowledgeCollectionName, cx);
                    });
                    self.reset_standard_confirm_focus();
                    self.show_active_input_caret(cx);
                    cx.notify();
                } else {
                    self.knowledge_create_collection(cx);
                    self.dismiss_knowledge_collection_dialog(cx);
                }
                true
            }
        }
    }

    pub(super) fn handle_knowledge_document_dialog_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_document_dialog_open()
        {
            return false;
        }
        let Some(action) = self.knowledge_dialog_input_key_action(
            event,
            SettingsInput::KnowledgeDocumentTitle,
            cx,
        ) else {
            return false;
        };
        match action {
            browser_behavior::ModalFooterInputKeyAction::Cancel => {
                self.dismiss_knowledge_document_dialog(cx);
                true
            }
            browser_behavior::ModalFooterInputKeyAction::FocusInput => {
                self.knowledge_page(cx).update(cx, |entity, cx| {
                    entity.focus_settings_input(SettingsInput::KnowledgeDocumentTitle, cx);
                });
                self.clear_standard_confirm_focus();
                self.show_active_input_caret(cx);
                cx.notify();
                true
            }
            browser_behavior::ModalFooterInputKeyAction::FocusFooter(action) => {
                self.clear_knowledge_dialog_input_state(cx);
                self.set_standard_confirm_focus(action);
                cx.notify();
                true
            }
            browser_behavior::ModalFooterInputKeyAction::Activate(action) => {
                self.clear_standard_confirm_focus();
                if action == ConfirmDialogAction::Cancel {
                    self.dismiss_knowledge_document_dialog(cx);
                    return true;
                }
                if self
                    .knowledge_page(cx)
                    .read(cx)
                    .knowledge_new_document_title()
                    .trim()
                    .is_empty()
                {
                    // The primary action is disabled for an empty value; return
                    // keyboard ownership to the input instead of leaving neither
                    // the input nor the footer focused.
                    self.knowledge_page(cx).update(cx, |entity, cx| {
                        entity.focus_settings_input(SettingsInput::KnowledgeDocumentTitle, cx);
                    });
                    self.reset_standard_confirm_focus();
                    self.show_active_input_caret(cx);
                    cx.notify();
                } else {
                    if self.knowledge_create_blank_document(cx) {
                        self.dismiss_knowledge_document_dialog(cx);
                    }
                }
                true
            }
        }
    }

    fn knowledge_dialog_input_key_action(
        &self,
        event: &KeyDownEvent,
        input: SettingsInput,
        cx: &App,
    ) -> Option<browser_behavior::ModalFooterInputKeyAction<ConfirmDialogAction>> {
        if event.keystroke.modifiers.platform || event.keystroke.modifiers.control {
            return None;
        }
        let input_focused =
            self.knowledge_page(cx).read(cx).focused_settings_input() == Some(input);
        browser_behavior::modal_footer_input_key_action(
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.shift,
            &CONFIRM_DIALOG_FOOTER_ACTIONS,
            true,
            input_focused,
            self.standard_confirm_focus_owner(),
            ConfirmDialogAction::Cancel,
            Some(ConfirmDialogAction::Confirm),
        )
    }

    pub(in crate::workspace) fn clear_knowledge_dialog_input_state(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.knowledge_page(cx).update(cx, |entity, cx| {
            entity.blur_settings_input(cx);
        });
        self.ime_marked_text = None;
        self.clear_ime_selection();
        self.clear_standard_confirm_focus();
        self.show_active_input_caret(cx);
        cx.notify();
    }

    /// Closes the dialog from a keyboard action without the overlay exit delay:
    /// the dialog disappears on the same frame the key is handled.
    fn dismiss_knowledge_collection_dialog(&mut self, cx: &mut Context<Self>) {
        self.clear_knowledge_dialog_input_state(cx);
        self.knowledge_page(cx).update(cx, |entity, cx| {
            entity.close_knowledge_create_dialog(Duration::ZERO, cx);
        });
    }

    fn dismiss_knowledge_document_dialog(&mut self, cx: &mut Context<Self>) {
        self.clear_knowledge_dialog_input_state(cx);
        self.knowledge_page(cx).update(cx, |entity, cx| {
            entity.close_knowledge_document_dialog(Duration::ZERO, cx);
        });
    }

    pub(super) fn handle_knowledge_delete_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_delete_confirm()
            .is_none()
        {
            return false;
        }
        match self.handle_standard_confirm_key(event, cx) {
            Some(ConfirmKeyboardAction::Cancel) => {
                self.knowledge_page(cx).update(cx, |entity, cx| {
                    entity.clear_knowledge_delete_confirm();
                    cx.notify();
                });
                true
            }
            Some(ConfirmKeyboardAction::Confirm) => {
                self.knowledge_confirm_delete(cx);
                true
            }
            Some(ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_settings_reset_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let key_action = self.overlay.update(cx, |overlay, cx| {
            overlay.handle_confirm_key(
                event.keystroke.key.as_str(),
                event.keystroke.modifiers.shift,
                event.keystroke.modifiers.platform || event.keystroke.modifiers.control,
                cx,
            )
        });
        match key_action {
            Some(WorkspaceOverlayConfirmKeyAction::Cancel) => {
                self.begin_settings_reset_confirm_exit(false, cx);
                true
            }
            Some(WorkspaceOverlayConfirmKeyAction::Confirm) => {
                self.begin_settings_reset_confirm_exit(true, cx);
                true
            }
            Some(WorkspaceOverlayConfirmKeyAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_tab_close_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(snapshot) = self.tab_host.read(cx).close_confirm_snapshot() else {
            return false;
        };
        if snapshot.phase == oxideterm_gpui_ui::motion::ExitPhase::Exiting {
            return true;
        }
        let key_action = self.tab_host.update(cx, |tab_host, cx| {
            tab_host.handle_close_confirm_key(
                event.keystroke.key.as_str(),
                event.keystroke.modifiers.shift,
                event.keystroke.modifiers.platform || event.keystroke.modifiers.control,
                cx,
            )
        });
        match key_action {
            Some(TabCloseConfirmKeyAction::Cancel) => {
                self.cancel_tab_close_confirm(cx);
                true
            }
            Some(TabCloseConfirmKeyAction::Confirm) => {
                self.confirm_tab_close_confirm(window, cx);
                true
            }
            Some(TabCloseConfirmKeyAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_node_disconnect_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(snapshot) = self.overlay.read(cx).confirm_snapshot() else {
            return false;
        };
        if !matches!(
            snapshot.kind,
            WorkspaceOverlayConfirmKind::NodeDisconnect { .. }
        ) {
            return false;
        }
        if snapshot.phase == oxideterm_gpui_ui::motion::ExitPhase::Exiting {
            return true;
        }
        let key_action = self.overlay.update(cx, |overlay, cx| {
            overlay.handle_confirm_key(
                event.keystroke.key.as_str(),
                event.keystroke.modifiers.shift,
                event.keystroke.modifiers.platform || event.keystroke.modifiers.control,
                cx,
            )
        });
        match key_action {
            Some(WorkspaceOverlayConfirmKeyAction::Cancel) => {
                self.cancel_node_disconnect_confirm(cx);
                true
            }
            Some(WorkspaceOverlayConfirmKeyAction::Confirm) => {
                self.confirm_node_disconnect_confirm(window, cx);
                true
            }
            Some(WorkspaceOverlayConfirmKeyAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_ai_sidebar_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        // Summarize is rendered after Safety and therefore owns keys if a
        // stale lower confirmation is still mounted during the same frame.
        self.handle_ai_summarize_confirm_key(event, cx)
            || self.handle_ai_safety_confirm_key(event, cx)
    }

    pub(super) fn handle_ai_safety_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ai.state.read(cx).chat_ui().safety_confirm_open {
            return false;
        }
        if self
            .ai
            .state
            .read(cx)
            .chat_ui()
            .safety_confirm_presence
            .phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Exiting
        {
            return true;
        }
        match self.handle_standard_confirm_key(event, cx) {
            Some(ConfirmKeyboardAction::Cancel) => {
                self.begin_ai_safety_confirm_exit(cx);
                cx.notify();
                true
            }
            Some(ConfirmKeyboardAction::Confirm) => {
                if self.begin_ai_safety_confirm_exit(cx) {
                    self.confirm_ai_safety_bypass(cx);
                }
                true
            }
            Some(ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_ai_summarize_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ai.state.read(cx).chat_ui().summarize_confirm_open {
            return false;
        }
        if self
            .ai
            .state
            .read(cx)
            .chat_ui()
            .summarize_confirm_presence
            .phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Exiting
        {
            return true;
        }
        match self.handle_standard_confirm_key(event, cx) {
            Some(ConfirmKeyboardAction::Cancel) => {
                self.begin_ai_summarize_confirm_exit(cx);
                cx.notify();
                true
            }
            Some(ConfirmKeyboardAction::Confirm) => {
                if self.begin_ai_summarize_confirm_exit(cx) {
                    self.start_ai_summarize_conversation(cx);
                }
                true
            }
            Some(ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_ai_chat_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let key_action = self.ai.state.update(cx, |ai, cx| {
            ai.handle_chat_confirm_key(
                event.keystroke.key.as_str(),
                event.keystroke.modifiers.shift,
                event.keystroke.modifiers.platform || event.keystroke.modifiers.control,
                cx,
            )
        });
        match key_action {
            Some(ai_state::AiChatConfirmKeyAction::Cancel) => {
                self.begin_ai_chat_confirm_exit(false, cx);
                true
            }
            Some(ai_state::AiChatConfirmKeyAction::Confirm) => {
                self.begin_ai_chat_confirm_exit(true, cx);
                true
            }
            Some(ai_state::AiChatConfirmKeyAction::Handled) => true,
            None => false,
        }
    }

    pub(super) fn handle_keybinding_recording_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let definitions = self.keybinding_definitions(cx);
        let overrides = &self.settings_store.settings().keybindings.overrides;
        let action = self.settings_workspace.update(cx, |settings, cx| {
            settings.handle_keybinding_recording_key(event, overrides, &definitions, cx)
        });
        if action == Some(settings::KeybindingRecordingKeyAction::Confirm) {
            self.confirm_keybinding_recording(cx);
        }
    }

    pub(super) fn confirm_keybinding_recording(&mut self, cx: &mut Context<Self>) {
        let Some(commit) = self.settings_workspace.update(cx, |settings, cx| {
            settings.take_keybinding_recording_commit(cx)
        }) else {
            return;
        };
        let Some(definition) = self.keybinding_definition(&commit.action_id, cx) else {
            return;
        };

        let side = crate::keybindings::KeybindingSide::current();
        let previous = crate::keybindings::effective_combo(
            &definition,
            &self.settings_store.settings().keybindings.overrides,
            side,
        );
        let runtime_bindings = crate::keybindings::runtime_rebind_key_bindings(
            &commit.action_id,
            previous.as_ref(),
            Some(&commit.combo),
        );

        self.edit_settings(
            move |settings| {
                crate::keybindings::set_definition_override(
                    &mut settings.keybindings.overrides,
                    &definition,
                    side,
                    commit.combo,
                );
            },
            cx,
        );
        Self::apply_runtime_key_bindings(runtime_bindings, cx);
    }

    pub(super) fn cancel_keybinding_recording(&mut self, cx: &mut Context<Self>) {
        self.settings_workspace.update(cx, |settings, cx| {
            settings.stop_keybinding_recording(cx);
        });
    }

    pub(super) fn reset_keybinding(&mut self, action_id: &str, cx: &mut Context<Self>) {
        let Some(definition) = self.keybinding_definition(action_id, cx) else {
            return;
        };
        let side = crate::keybindings::KeybindingSide::current();
        let previous = crate::keybindings::effective_combo(
            &definition,
            &self.settings_store.settings().keybindings.overrides,
            side,
        );
        let next = definition.default_combo(side);
        let runtime_bindings = crate::keybindings::runtime_rebind_key_bindings(
            action_id,
            previous.as_ref(),
            Some(next),
        );
        self.edit_settings(
            |settings| {
                crate::keybindings::reset_override(
                    &mut settings.keybindings.overrides,
                    action_id,
                    side,
                );
            },
            cx,
        );
        self.cancel_keybinding_recording(cx);
        Self::apply_runtime_key_bindings(runtime_bindings, cx);
    }

    pub(super) fn unbind_keybinding(&mut self, action_id: &str, cx: &mut Context<Self>) {
        let Some(definition) = self.keybinding_definition(action_id, cx) else {
            return;
        };
        let side = crate::keybindings::KeybindingSide::current();
        let previous = crate::keybindings::effective_combo(
            &definition,
            &self.settings_store.settings().keybindings.overrides,
            side,
        );
        let runtime_bindings =
            crate::keybindings::runtime_rebind_key_bindings(action_id, previous.as_ref(), None);
        self.edit_settings(
            |settings| {
                crate::keybindings::set_unbound_override(
                    &mut settings.keybindings.overrides,
                    action_id,
                    side,
                );
            },
            cx,
        );
        self.cancel_keybinding_recording(cx);
        Self::apply_runtime_key_bindings(runtime_bindings, cx);
    }

    pub(super) fn reset_all_keybindings(&mut self, cx: &mut Context<Self>) {
        let side = crate::keybindings::KeybindingSide::current();
        let runtime_bindings = {
            let overrides = &self.settings_store.settings().keybindings.overrides;
            crate::keybindings::ACTION_DEFINITIONS
                .iter()
                .flat_map(|definition| {
                    let previous = crate::keybindings::effective_combo(definition, overrides, side);
                    crate::keybindings::runtime_rebind_key_bindings(
                        &definition.id,
                        previous.as_ref(),
                        Some(definition.default_combo(side)),
                    )
                })
                .collect::<Vec<_>>()
        };
        self.edit_settings(|settings| settings.keybindings.overrides.clear(), cx);
        self.cancel_keybinding_recording(cx);
        Self::apply_runtime_key_bindings(runtime_bindings, cx);
    }

    pub(super) fn export_keybindings(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                self.i18n.t("settings_view.keybindings.export"),
            )),
        });
        let selection = async move {
            match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            }
        };
        let overrides = self.settings_store.settings().keybindings.overrides.clone();
        let runtime = self.forwarding_runtime.handle().clone();
        self.settings_workspace.update(cx, |settings, cx| {
            settings.start_keybinding_export(selection, overrides, runtime, cx);
        });
    }

    pub(super) fn import_keybindings(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from(
                self.i18n.t("settings_view.keybindings.import"),
            )),
        });
        let selection = async move {
            match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            }
        };
        let runtime = self.forwarding_runtime.handle().clone();
        self.settings_workspace.update(cx, |settings, cx| {
            settings.start_keybinding_import(
                selection,
                runtime,
                crate::keybindings::sanitize_imported_overrides,
                cx,
            );
        });
    }

    pub(in crate::workspace) fn apply_runtime_key_bindings(
        bindings: Vec<gpui::KeyBinding>,
        cx: &mut App,
    ) {
        if !bindings.is_empty() {
            // The keymap belongs to the app; the calling window may already be updating.
            cx.bind_keys(bindings);
        }
    }

    pub(super) fn handle_terminal_cast_search_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if event.keystroke.modifiers.platform {
            return;
        }
        match key {
            "escape" => {
                self.terminal
                    .update(cx, |terminal, _cx| terminal.blur_cast_search());
                self.ime_marked_text = None;
                cx.notify();
            }
            "backspace" => {
                if self
                    .terminal
                    .update(cx, |terminal, cx| terminal.pop_cast_search(cx))
                {
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    pub(super) fn run_quick_command_model(
        &mut self,
        command: &QuickCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.retain_live_terminal_broadcast_targets(cx);
        let parameter_values = command
            .parameters
            .iter()
            .filter_map(|parameter| {
                parameter
                    .default_value
                    .clone()
                    .map(|value| (parameter.name.clone(), Zeroizing::new(value)))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let target_contexts = self.quick_command_target_contexts(cx);
        let contexts = target_contexts
            .iter()
            .map(|(_, context)| context.clone())
            .collect::<Vec<_>>();
        let prepared = prepare_quick_command(command, &contexts, &parameter_values);
        let global_confirmation = self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .quick_commands_confirm_before_run;
        let needs_dialog = !command.parameters.is_empty()
            || command.command.contains("{{")
            || target_contexts.len() > 1
            || (global_confirmation && command.send_enter)
            || prepared.as_ref().is_ok_and(|prepared| {
                prepared.confirmation_required
                    || prepared.targets.is_empty()
                    || !prepared.unavailable_targets.is_empty()
            });
        if needs_dialog || prepared.is_err() {
            self.prepare_terminal_quick_commands_panel(window, cx);
            self.terminal.update(cx, |terminal, _cx| {
                terminal.quick_commands.request_execution(command.clone())
            });
            cx.notify();
            return;
        }
        if let Ok(prepared) = prepared {
            self.execute_prepared_quick_command(prepared, &target_contexts, window, cx);
        }
    }

    pub(super) fn quick_command_target_contexts(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<(PaneId, QuickCommandTargetContext)> {
        let Some(active_pane_id) = self.active_pane_id(cx) else {
            return Vec::new();
        };
        let mut pane_ids = vec![active_pane_id];
        pane_ids.extend(self.terminal_broadcast_target_panes(active_pane_id, cx));
        pane_ids
            .into_iter()
            .filter_map(|pane_id| {
                self.quick_command_context_for_pane(pane_id, cx)
                    .map(|context| (pane_id, context))
            })
            .collect()
    }

    pub(super) fn quick_command_context_for_pane(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> Option<QuickCommandTargetContext> {
        // Context uses user-visible metadata and the explicit terminal selection;
        // protected connection credentials are never read into this path.
        let pane_entity = self.tab_host.read(cx).panes().get(&pane_id).cloned()?;
        let pane = pane_entity.read(cx);
        let selected_group_name = self
            .terminal
            .read(cx)
            .sync_groups()
            .member(pane_id)
            .and_then(|member| member.group)
            .and_then(|group_id| {
                self.settings_store
                    .settings()
                    .terminal
                    .broadcast_groups
                    .iter()
                    .find(|group| group.id == group_id)
                    .map(|group| group.name.clone())
            });
        if let Some(instance) = self
            .session_id_for_pane(pane_id, cx)
            .and_then(|id| self.tab_host.read(cx).local_sessions.get(&id))
            .filter(|instance| instance.discovery.is_some())
        {
            // A provider PTY identifies the target, but its local helper cannot supply remote host or cwd.
            return self
                .plugin_entity
                .read(cx)
                .discovery_terminal_is_live(&pane.shared_session())
                .then(|| QuickCommandTargetContext {
                    target_id: pane_id.to_string(),
                    label: instance.title.clone(),
                    protocol: None,
                    values: QuickCommandContextValues {
                        connection: Some(Zeroizing::new(instance.title.clone())),
                        group: selected_group_name.map(Zeroizing::new),
                        selection: pane.selected_text_snapshot().map(Zeroizing::new),
                        ..Default::default()
                    },
                });
        }
        if !self.discovery_pane_allows_target(pane_id, cx) {
            return None;
        }
        let entry = self
            .terminal_broadcast_entries(cx)
            .into_iter()
            .find(|entry| entry.pane_id == pane_id);
        let mut values = QuickCommandContextValues {
            cwd: pane.current_working_directory().map(Zeroizing::new),
            host: pane.current_working_directory_host().map(Zeroizing::new),
            connection: Some(Zeroizing::new(pane.title().to_string())),
            group: selected_group_name.map(Zeroizing::new),
            selection: pane.selected_text_snapshot().map(Zeroizing::new),
            ..QuickCommandContextValues::default()
        };
        let mut protocol = match pane.session_kind() {
            TerminalSessionKind::LocalPty => QuickCommandTargetProtocol::Local,
            TerminalSessionKind::SshPty => QuickCommandTargetProtocol::Ssh,
            TerminalSessionKind::Telnet => QuickCommandTargetProtocol::Telnet,
            TerminalSessionKind::Mosh => QuickCommandTargetProtocol::Mosh,
            TerminalSessionKind::Et => QuickCommandTargetProtocol::Et,
            TerminalSessionKind::Serial => QuickCommandTargetProtocol::Serial,
            TerminalSessionKind::Ble => QuickCommandTargetProtocol::Ble,
            TerminalSessionKind::ContainerExec => QuickCommandTargetProtocol::Container,
            TerminalSessionKind::SftpConsole => QuickCommandTargetProtocol::Ssh,
        };
        if pane.is_tmux_control_mode() {
            protocol = QuickCommandTargetProtocol::Tmux;
        }
        if let Some(node) = self
            .session_id_for_pane(pane_id, cx)
            .and_then(|session_id| {
                self.workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(session_id)
            })
            .and_then(|node_id| self.ssh_nodes.get(&node_id))
        {
            // Temporary SSH sessions have endpoint metadata even before the shell reports a cwd.
            values.host = Some(Zeroizing::new(node.endpoint.host.clone()));
            values.username = Some(Zeroizing::new(node.endpoint.username.clone()));
            values.port = Some(node.endpoint.port);
            values.connection = Some(Zeroizing::new(node.title.clone()));
        }
        if let Some(saved) = entry
            .as_ref()
            .and_then(|entry| entry.saved_connection.as_ref())
        {
            self.apply_saved_quick_command_context(saved, &mut values);
        }
        Some(QuickCommandTargetContext {
            target_id: pane_id.to_string(),
            label: entry
                .map(|entry| entry.label)
                .unwrap_or_else(|| pane.title().to_string()),
            protocol: Some(protocol),
            values,
        })
    }

    fn apply_saved_quick_command_context(
        &self,
        saved: &oxideterm_settings::TerminalBroadcastTargetRef,
        values: &mut QuickCommandContextValues,
    ) {
        use oxideterm_settings::TerminalBroadcastTargetKind;
        match saved.kind {
            TerminalBroadcastTargetKind::Ssh => {
                if let Some(connection) = self.connection_store.get(&saved.saved_connection_id) {
                    values.host = Some(Zeroizing::new(connection.host.clone()));
                    values.username = Some(Zeroizing::new(connection.username.clone()));
                    values.port = Some(connection.port);
                    values.connection = Some(Zeroizing::new(connection.name.clone()));
                    values.group = connection
                        .group
                        .clone()
                        .map(Zeroizing::new)
                        .or_else(|| values.group.clone());
                }
            }
            TerminalBroadcastTargetKind::Mosh => {
                if let Some(profile) = self
                    .connection_store
                    .get_mosh_profile(&saved.saved_connection_id)
                {
                    values.host = Some(Zeroizing::new(profile.host.clone()));
                    values.username = Some(Zeroizing::new(profile.username.clone()));
                    values.port = Some(profile.ssh_port);
                    values.connection = Some(Zeroizing::new(profile.name.clone()));
                    values.group = profile
                        .group
                        .clone()
                        .map(Zeroizing::new)
                        .or_else(|| values.group.clone());
                }
            }
            TerminalBroadcastTargetKind::Et => {
                if let Some(profile) = self
                    .connection_store
                    .get_et_profile(&saved.saved_connection_id)
                {
                    values.host = Some(Zeroizing::new(profile.host.clone()));
                    values.username = Some(Zeroizing::new(profile.username.clone()));
                    values.port = Some(profile.ssh_port);
                    values.connection = Some(Zeroizing::new(profile.name.clone()));
                    values.group = profile
                        .group
                        .clone()
                        .map(Zeroizing::new)
                        .or_else(|| values.group.clone());
                }
            }
            TerminalBroadcastTargetKind::Telnet => {
                if let Some(profile) = self
                    .connection_store
                    .telnet_profiles()
                    .iter()
                    .find(|profile| profile.id == saved.saved_connection_id)
                {
                    values.host = Some(Zeroizing::new(profile.host.clone()));
                    values.port = Some(profile.port);
                    values.connection = Some(Zeroizing::new(profile.name.clone()));
                    values.group = profile
                        .group
                        .clone()
                        .map(Zeroizing::new)
                        .or_else(|| values.group.clone());
                }
            }
            TerminalBroadcastTargetKind::Serial => {
                if let Some(profile) = self
                    .connection_store
                    .serial_profiles()
                    .iter()
                    .find(|profile| profile.id == saved.saved_connection_id)
                {
                    values.host = Some(Zeroizing::new(profile.port_path.clone()));
                    values.connection = Some(Zeroizing::new(profile.name.clone()));
                    values.group = profile
                        .group
                        .clone()
                        .map(Zeroizing::new)
                        .or_else(|| values.group.clone());
                }
            }
            TerminalBroadcastTargetKind::Ble => {
                if let Some(profile) = self
                    .connection_store
                    .ble_profiles()
                    .iter()
                    .find(|profile| profile.id == saved.saved_connection_id)
                {
                    values.connection = Some(Zeroizing::new(profile.name.clone()));
                    values.group = profile
                        .group
                        .clone()
                        .map(Zeroizing::new)
                        .or_else(|| values.group.clone());
                }
            }
        }
    }

    pub(super) fn confirm_quick_command_execution(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(execution) = self
            .terminal
            .read(cx)
            .quick_commands
            .pending_execution
            .clone()
        else {
            return;
        };
        let parameter_values = execution
            .command
            .parameters
            .iter()
            .zip(execution.parameter_values)
            .map(|(parameter, value)| (parameter.name.clone(), value))
            .collect::<std::collections::BTreeMap<_, _>>();
        let target_contexts = self.quick_command_target_contexts(cx);
        let contexts = target_contexts
            .iter()
            .map(|(_, context)| context.clone())
            .collect::<Vec<_>>();
        if let Ok(prepared) =
            prepare_quick_command(&execution.command, &contexts, &parameter_values)
        {
            self.execute_prepared_quick_command(prepared, &target_contexts, window, cx);
        }
    }

    fn execute_prepared_quick_command(
        &mut self,
        prepared: PreparedQuickCommand,
        target_contexts: &[(PaneId, QuickCommandTargetContext)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_count = prepared.targets.len();
        let send_enter = prepared.send_enter;
        // Expansion is target-specific, so broadcast delivery cannot reuse the
        // old single-string path without losing per-pane context semantics.
        let active_pane_id = self.active_pane_id(cx);
        let focus_command = prepared
            .targets
            .first()
            .map(|target| target.command.clone());
        let targets = prepared.targets.into_iter().filter_map(|target| {
            target_contexts
                .iter()
                .find(|(_, context)| context.target_id == target.target_id)
                .map(|(pane_id, _)| (*pane_id, target.command))
        });
        let sent_count = dispatch_quick_command_batch(
            &prepared.command_id,
            targets,
            target_count,
            active_pane_id,
            |pane_id, command, source, parent_id| {
                if send_enter {
                    self.send_terminal_command_to_pane(pane_id, command, source, parent_id, cx)
                } else {
                    self.send_terminal_text_to_pane(pane_id, command, cx)
                }
            },
        );
        if sent_count > 0 {
            if !send_enter
                || focus_command
                    .as_deref()
                    .is_some_and(|command| self.terminal_command_should_handoff_focus(command))
            {
                self.focus_active_pane(window, cx);
            }
            if self
                .settings_store
                .settings()
                .terminal
                .command_bar
                .quick_commands_show_toast
            {
                self.push_workspace_notice(
                    TerminalNotice {
                        title: self.i18n.t("terminal.quick_commands.toast_executed"),
                        // The preview is the only UI boundary allowed to display
                        // expanded commands; notifications retain no command text.
                        description: None,
                        status_text: None,
                        progress: None,
                        variant: TerminalNoticeVariant::Success,
                    },
                    cx,
                );
            }
        }
        self.finish_terminal_quick_command_execution(cx);
        self.ime_marked_text = None;
        cx.notify();
    }

    pub(super) fn active_terminal_recording_status(&self, cx: &App) -> TerminalRecordingStatus {
        self.active_pane(cx)
            .map(|pane| pane.read(cx).recording_status())
            .unwrap_or_default()
    }

    pub(super) fn active_terminal_session_log_status(&self, cx: &App) -> TerminalSessionLogStatus {
        self.active_pane(cx)
            .map(|pane| pane.read(cx).session_log_status())
            .unwrap_or_default()
    }

    pub(super) fn active_terminal_session_log_available(&self, cx: &App) -> bool {
        self.active_pane(cx)
            .is_some_and(|pane| pane.read(cx).session_log_available())
    }

    pub(super) fn start_active_terminal_session_log(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_terminal_recording_menu();
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            return;
        };
        if !self
            .settings_store
            .settings()
            .terminal
            .session_log
            .ask_directory
        {
            self.start_terminal_session_log_on_pane(&pane, None, cx);
            return;
        }
        if !pane.update(cx, |pane, _| pane.begin_session_log_selection()) {
            return;
        }
        let source_session = Arc::downgrade(&pane.read(cx).shared_session());
        let weak_pane = pane.downgrade();
        let window_handle = window.window_handle();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.i18n.t("terminal.session_log.select_directory").into()),
        });
        cx.spawn(async move |workspace, cx| {
            let outcome = async {
                let directory = match selection.await {
                    Ok(Ok(Some(paths))) => paths.into_iter().next()?,
                    Ok(Ok(None)) => return None,
                    Ok(Err(_)) | Err(_) => {
                        let _ = workspace.update(cx, |this, cx| {
                            this.notify_session_log_start(false, cx);
                        });
                        return None;
                    }
                };
                let prompt = window_handle
                    .update(cx, |_, window, cx| {
                        // Another prompt may have opened while the native picker was pending.
                        if window.has_pending_prompt() {
                            return None;
                        }
                        workspace
                            .update(cx, |this, cx| {
                                let pane = weak_pane.upgrade()?;
                                let current = this.tab_host.read(cx).panes().get(&pane_id)?.clone();
                                let source = source_session.upgrade()?;
                                if current != pane
                                    || !Arc::ptr_eq(&source, &pane.read(cx).shared_session())
                                    || !pane.read(cx).session_log_available()
                                    || pane.read(cx).session_log_status().state
                                        != TerminalSessionLogState::Idle
                                {
                                    return None;
                                }
                                Some(oxideterm_gpui_terminal::prompt_session_log_directory(
                                    this.tokens,
                                    oxideterm_gpui_terminal::SessionLogDirectoryPrompt {
                                        title: this
                                            .i18n
                                            .t("terminal.session_log.directory_prompt_title"),
                                        directory: directory.to_string_lossy().to_string(),
                                        remember: this
                                            .i18n
                                            .t("terminal.session_log.remember_directory"),
                                        cancel: this.i18n.t("common.actions.cancel"),
                                        confirm: this.i18n.t("common.actions.confirm"),
                                    },
                                    window,
                                    cx,
                                ))
                            })
                            .ok()
                            .flatten()
                    })
                    .ok()
                    .flatten()?;
                let remember = prompt.await?;
                Some((directory, remember))
            }
            .await;
            let _ = workspace.update(cx, |this, cx| {
                let Some(pane) = weak_pane.upgrade() else {
                    return;
                };
                pane.update(cx, |pane, _| pane.end_session_log_selection());
                let Some((directory, remember)) = outcome else {
                    return;
                };
                let Some(current) = this.tab_host.read(cx).panes().get(&pane_id).cloned() else {
                    return;
                };
                let Some(source) = source_session.upgrade() else {
                    return;
                };
                if current != pane
                    || !Arc::ptr_eq(&source, &pane.read(cx).shared_session())
                    || !pane.read(cx).session_log_available()
                    || pane.read(cx).session_log_status().state != TerminalSessionLogState::Idle
                {
                    return;
                }
                if !this.start_terminal_session_log_on_pane(&pane, Some(directory.clone()), cx) {
                    return;
                }
                if remember {
                    let previous = this.settings_store.settings().clone();
                    let saved = directory.to_str().is_some_and(|path| {
                        let settings = &mut this.settings_store.settings_mut().terminal.session_log;
                        settings.directory = Some(path.to_owned());
                        settings.ask_directory = false;
                        settings.directory_cleanup_safe = false;
                        this.settings_store.save().is_ok()
                    });
                    if saved {
                        let settings = this.settings_store.settings().clone();
                        this.apply_loaded_settings_to_runtime(&previous, &settings, cx);
                        this.settings_workspace
                            .update(cx, |state, _| state.acknowledge_external_store_state());
                    } else {
                        *this.settings_store.settings_mut() = previous;
                        this.push_workspace_notice(
                            TerminalNotice {
                                title: this.i18n.t("terminal.session_log.remember_failed"),
                                description: None,
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Error,
                            },
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    fn start_terminal_session_log_on_pane(
        &mut self,
        pane: &gpui::Entity<TerminalPane>,
        directory: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = pane.update(cx, |pane, cx| {
            pane.start_session_log_in_directory(directory, cx)
        });
        let started = result.is_ok();
        self.notify_session_log_start(started, cx);
        started
    }

    fn notify_session_log_start(&self, started: bool, cx: &mut Context<Self>) {
        let (title_key, variant) = if started {
            (
                "terminal.session_log.started",
                TerminalNoticeVariant::Success,
            )
        } else {
            (
                "terminal.session_log.start_failed",
                TerminalNoticeVariant::Error,
            )
        };
        self.push_workspace_notice(
            TerminalNotice {
                title: self.i18n.t(title_key),
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn pause_active_terminal_session_log(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_recording_menu();
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.pause_session_log(cx));
        }
        cx.notify();
    }

    pub(super) fn resume_active_terminal_session_log(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_recording_menu();
        if let Some(pane) = self.active_pane(cx) {
            pane.update(cx, |pane, cx| pane.resume_session_log(cx));
        }
        cx.notify();
    }

    pub(super) fn stop_active_terminal_session_log(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_recording_menu();
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let result = pane.update(cx, |pane, cx| pane.stop_session_log(cx));
        let (title_key, description, variant) = match result {
            Ok(Some(path)) => (
                "terminal.session_log.stopped",
                Some(path.to_string_lossy().to_string()),
                TerminalNoticeVariant::Success,
            ),
            Ok(None) => return,
            Err(_) => (
                "terminal.session_log.stop_failed",
                None,
                TerminalNoticeVariant::Error,
            ),
        };
        self.push_workspace_notice(
            TerminalNotice {
                title: self.i18n.t(title_key),
                description,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn open_active_terminal_session_log(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_recording_menu();
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let status = pane.read(cx).session_log_status();
        let writer_failed = status.failed;
        let Some(path) = status.path else {
            return;
        };
        let flush_result = if writer_failed {
            Ok(())
        } else {
            pane.update(cx, |pane, _cx| pane.flush_session_log())
        };
        let result = flush_result
            .and_then(|()| settings::open_path_external(&path).map_err(|error| error.to_string()));
        if result.is_err() {
            self.push_workspace_notice(
                TerminalNotice {
                    title: self.i18n.t("terminal.session_log.open_failed"),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Error,
                },
                cx,
            );
        }
    }

    pub(super) fn open_terminal_session_log_directory(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_recording_menu();
        let directory = self
            .active_terminal_session_log_status(cx)
            .path
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| {
                settings::terminal_session_log_root_directory(
                    self.settings_store.path(),
                    self.settings_store
                        .settings()
                        .terminal
                        .session_log
                        .directory
                        .as_deref(),
                )
            });
        let result =
            fs::create_dir_all(&directory).and_then(|()| settings::open_path_external(&directory));
        if result.is_err() {
            self.push_workspace_notice(
                TerminalNotice {
                    title: self.i18n.t("terminal.session_log.open_failed"),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Error,
                },
                cx,
            );
        }
    }

    pub(in crate::workspace) fn sync_active_terminal_recording_elapsed_tick(
        &mut self,
        cx: &mut App,
    ) {
        let pane_id = self.active_pane_id(cx);
        let recording =
            self.active_terminal_recording_status(cx).state == TerminalRecordingState::Recording;
        self.tab_host.update(cx, |tab_host, cx| {
            tab_host.sync_recording_elapsed_tick(pane_id, recording, cx)
        });
    }

    pub(super) fn active_terminal_timestamps_enabled(&self, cx: &mut Context<Self>) -> bool {
        self.active_pane(cx)
            .is_some_and(|pane| pane.read(cx).terminal_timestamps_enabled())
    }

    pub(super) fn toggle_active_terminal_timestamps(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.toggle_terminal_timestamps(cx));
        }
        cx.notify();
    }

    pub(super) fn active_terminal_long_line_view_enabled(&self, cx: &mut Context<Self>) -> bool {
        self.active_pane(cx)
            .is_some_and(|pane| pane.read(cx).long_line_view_enabled())
    }

    pub(super) fn toggle_active_terminal_long_line_view(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.toggle_long_line_view(cx));
        }
        cx.notify();
    }

    pub(super) fn start_active_terminal_kermit_upload(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.start_manual_kermit_upload(cx));
        }
        cx.notify();
    }

    pub(super) fn start_active_terminal_kermit_receive(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.start_manual_kermit_receive(cx));
        }
        cx.notify();
    }

    pub(super) fn start_active_terminal_recording(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_recording_menu();
        let title = self.active_tab(cx).map(|tab| tab.title.clone());
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.start_recording(title, cx));
            self.push_workspace_notice(
                TerminalNotice {
                    title: self.i18n.t("terminal.recording.started"),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Success,
                },
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn toggle_active_terminal_recording(&mut self, cx: &mut Context<Self>) {
        match self.active_terminal_recording_status(cx).state {
            TerminalRecordingState::Idle => self.start_active_terminal_recording(cx),
            TerminalRecordingState::Recording | TerminalRecordingState::Paused => {
                self.stop_active_terminal_recording(cx)
            }
        }
    }

    pub(super) fn pause_active_terminal_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.pause_recording(cx));
        }
        cx.notify();
    }

    pub(super) fn resume_active_terminal_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.resume_recording(cx));
        }
        cx.notify();
    }

    pub(super) fn discard_active_terminal_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane(cx) {
            let _ = pane.update(cx, |pane, cx| pane.discard_recording(cx));
        }
        cx.notify();
    }

    pub(super) fn stop_active_terminal_recording(&mut self, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            return;
        };
        let session_label = self
            .active_terminal_session_id(cx)
            .map(|id| id.0.to_string())
            .unwrap_or_else(|| pane_id.0.to_string());
        let content = pane.update(cx, |pane, cx| pane.stop_recording(cx));
        let Some(content) = content else {
            return;
        };
        let audit_context = pane.read(cx).audit_context();
        self.prompt_save_terminal_recording(
            terminal_recording_default_name_label(&session_label),
            content,
            audit_context,
            cx,
        );
        cx.notify();
    }

    fn prompt_save_terminal_recording(
        &mut self,
        session_label: String,
        content: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        cx: &mut Context<Self>,
    ) {
        let directory = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("."));
        let timestamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default();
        let suggested = format!("oxideterm-{session_label}-{timestamp}.cast");
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        let mut audit = oxideterm_audit::AuditOperation::in_request(
            audit_context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_recording_export",
            Some(&format!("bytes={}", content.len())),
        );
        cx.spawn(async move |weak, cx| {
            let content = Zeroizing::new(content);
            let result = match receiver.await {
                Ok(Ok(Some(path))) => fs::write(&path, content.as_bytes())
                    .map(|_| Some(path))
                    .map_err(|error| error.to_string()),
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            if let Ok(Some(path)) = &result {
                audit.summary(&format!("bytes={}; path={}", content.len(), path.display()));
            }
            audit.finish(
                match &result {
                    Ok(Some(_)) => oxideterm_audit::AuditOutcome::Succeeded,
                    Ok(None) => oxideterm_audit::AuditOutcome::Cancelled,
                    Err(_) => oxideterm_audit::AuditOutcome::Failed,
                },
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                result
                    .as_ref()
                    .ok()
                    .and_then(|path| path.as_ref())
                    .map(|_| content.len() as u64),
            );
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(Some(path)) => {
                        this.push_workspace_notice(
                            TerminalNotice {
                                title: this.i18n.t("terminal.recording.saved"),
                                description: Some(path.to_string_lossy().to_string()),
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Success,
                            },
                            cx,
                        );
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.push_workspace_notice(
                            TerminalNotice {
                                title: this.i18n.t("terminal.recording.save_failed"),
                                description: Some(error),
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Error,
                            },
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn send_terminal_command_to_pane(
        &self,
        pane_id: PaneId,
        command: &str,
        mark_source: TerminalCommandMarkDetectionSource,
        parent_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
            return pane.update(cx, |pane, cx| {
                pane.send_command_line_with_mark(command, mark_source, parent_id, cx)
            });
        }
        false
    }

    fn send_terminal_text_to_pane(
        &self,
        pane_id: PaneId,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
            return pane.update(cx, |pane, cx| pane.paste_text_to_self(text, cx));
        }
        false
    }

    pub(super) fn terminal_broadcast_target_panes(
        &self,
        source_pane_id: PaneId,
        cx: &App,
    ) -> Vec<PaneId> {
        let tab_host = self.tab_host.read(cx);
        let mut candidates = Vec::new();
        for tab in self.tabs(cx) {
            if let Some(root) = tab.root_pane.as_ref() {
                root.collect_pane_ids(&mut candidates);
            }
        }
        candidates.retain(|pane_id| {
            *pane_id != source_pane_id
                && tab_host.panes().get(pane_id).is_some_and(|pane| {
                    pane.read(cx).session_kind()
                        != oxideterm_terminal::TerminalSessionKind::SftpConsole
                })
        });

        self.terminal
            .read(cx)
            .filter_broadcast_targets(source_pane_id, candidates)
    }

    fn retain_live_terminal_broadcast_targets(&mut self, cx: &mut Context<Self>) {
        let tab_host = self.tab_host.read(cx);
        let live_panes = tab_host.panes().keys().copied().collect::<HashSet<_>>();
        self.terminal.update(cx, |terminal, _cx| {
            terminal.retain_live_broadcast_targets(&live_panes);
        });
    }

    pub(in crate::workspace) fn terminal_broadcast_entries(
        &self,
        cx: &App,
    ) -> Vec<TerminalBroadcastEntry> {
        let tab_host = self.tab_host.read(cx);
        let mut entries = Vec::new();
        for tab in self.tabs(cx) {
            let Some(root) = tab.root_pane.as_ref() else {
                continue;
            };
            let mut pane_ids = Vec::new();
            root.collect_pane_ids(&mut pane_ids);
            for pane_id in pane_ids {
                if !tab_host.panes().contains_key(&pane_id) {
                    continue;
                }
                let label = self.terminal_pane_label(pane_id, cx);
                let saved_connection = root
                    .session_id_for_pane(pane_id)
                    .and_then(|session_id| self.terminal_saved_connection_refs.get(&session_id))
                    .map(terminal_broadcast_target_ref);
                entries.push(TerminalBroadcastEntry {
                    pane_id,
                    label,
                    kind: tab.kind.clone(),
                    saved_connection,
                });
            }
        }
        entries
    }

    pub(in crate::workspace) fn terminal_broadcast_groups(
        &self,
    ) -> &[oxideterm_settings::TerminalBroadcastGroup] {
        &self.settings_store.settings().terminal.broadcast_groups
    }

    pub(in crate::workspace) fn select_terminal_broadcast_group(
        &mut self,
        group_id: uuid::Uuid,
        cx: &mut Context<Self>,
    ) {
        let targets = self.resolve_terminal_broadcast_group(group_id, cx);
        self.terminal.update(cx, |terminal, _cx| {
            terminal.select_broadcast_group(group_id, &targets);
        });
        cx.notify();
    }

    pub(in crate::workspace) fn resolve_terminal_broadcast_group(
        &self,
        group_id: uuid::Uuid,
        cx: &App,
    ) -> Vec<PaneId> {
        let Some(group) = self
            .terminal_broadcast_groups()
            .iter()
            .find(|group| group.id == group_id)
        else {
            return Vec::new();
        };
        resolve_terminal_broadcast_entries(&group.members, self.terminal_broadcast_entries(cx))
    }

    pub(in crate::workspace) fn begin_terminal_broadcast_group_create(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminal.update(cx, |terminal, _cx| {
            terminal.begin_broadcast_group_create();
        });
        self.ime_marked_text = None;
        self.clear_ime_selection();
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn begin_terminal_broadcast_group_rename(
        &mut self,
        group_id: uuid::Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .terminal_broadcast_groups()
            .iter()
            .find(|group| group.id == group_id)
            .map(|group| group.name.clone())
        else {
            return;
        };
        self.terminal.update(cx, |terminal, _cx| {
            terminal.begin_broadcast_group_rename(group_id, name);
        });
        self.ime_marked_text = None;
        self.selected_ime_target = Some(WorkspaceImeTarget::TerminalBroadcastGroupName);
        self.clear_ime_selection();
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn terminal_broadcast_group_name_valid(
        &self,
        edit_kind: terminal_entity::TerminalBroadcastGroupEditKind,
        name: &str,
    ) -> bool {
        let name = name.trim();
        !name.is_empty()
            && self.terminal_broadcast_groups().iter().all(|group| {
                matches!(
                    edit_kind,
                    terminal_entity::TerminalBroadcastGroupEditKind::Rename(group_id)
                        if group.id == group_id
                ) || !group.name.eq_ignore_ascii_case(name)
            })
    }

    pub(in crate::workspace) fn commit_terminal_broadcast_group_edit(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some((edit_kind, value)) = self
            .terminal
            .read(cx)
            .broadcast_group_editor()
            .map(|(kind, value)| (kind, value.trim().to_string()))
        else {
            return;
        };
        if !self.terminal_broadcast_group_name_valid(edit_kind, &value) {
            return;
        }

        let group_id = match edit_kind {
            terminal_entity::TerminalBroadcastGroupEditKind::Create => uuid::Uuid::new_v4(),
            terminal_entity::TerminalBroadcastGroupEditKind::Rename(group_id) => group_id,
        };
        self.edit_settings(
            |settings| match edit_kind {
                terminal_entity::TerminalBroadcastGroupEditKind::Create => {
                    settings.terminal.broadcast_groups.push(
                        oxideterm_settings::TerminalBroadcastGroup {
                            id: group_id,
                            name: value,
                            members: Vec::new(),
                        },
                    );
                }
                terminal_entity::TerminalBroadcastGroupEditKind::Rename(_) => {
                    if let Some(group) = settings
                        .terminal
                        .broadcast_groups
                        .iter_mut()
                        .find(|group| group.id == group_id)
                    {
                        group.name = value;
                    }
                }
            },
            cx,
        );
        self.terminal.update(cx, |terminal, _cx| {
            terminal.cancel_broadcast_group_edit();
        });
        self.clear_ime_selection();
        if matches!(
            edit_kind,
            terminal_entity::TerminalBroadcastGroupEditKind::Create
        ) {
            self.select_terminal_broadcast_group(group_id, cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn delete_terminal_broadcast_group(
        &mut self,
        group_id: uuid::Uuid,
        cx: &mut Context<Self>,
    ) {
        self.edit_settings(
            |settings| {
                settings
                    .terminal
                    .broadcast_groups
                    .retain(|group| group.id != group_id);
            },
            cx,
        );
        self.terminal.update(cx, |terminal, _cx| {
            if terminal.selected_broadcast_group_id() == Some(group_id) {
                terminal.clear_selected_broadcast_group();
            }
            terminal.cancel_broadcast_group_edit();
        });
        cx.notify();
    }

    pub(in crate::workspace) fn toggle_terminal_broadcast_group_member(
        &mut self,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        let group_id = self.terminal.read(cx).selected_broadcast_group_id();
        if self
            .terminal
            .read(cx)
            .sync_groups()
            .member(pane_id)
            .is_some_and(|member| member.group != group_id)
        {
            return;
        }
        let entry = self
            .terminal_broadcast_entries(cx)
            .into_iter()
            .find(|entry| entry.pane_id == pane_id);
        self.terminal
            .update(cx, |terminal, _| terminal.toggle_broadcast_target(pane_id));
        if let (Some(group_id), Some(target)) =
            (group_id, entry.and_then(|entry| entry.saved_connection))
        {
            let members = self.terminal.read(cx).sync_groups().panes(Some(group_id));
            let profile_still_used = self.terminal_broadcast_entries(cx).iter().any(|entry| {
                members.contains(&entry.pane_id) && entry.saved_connection.as_ref() == Some(&target)
            });
            self.edit_settings(
                |settings| {
                    if let Some(group) = settings
                        .terminal
                        .broadcast_groups
                        .iter_mut()
                        .find(|group| group.id == group_id)
                    {
                        if profile_still_used {
                            if !group.members.contains(&target) {
                                group.members.push(target);
                            }
                        } else {
                            group.members.retain(|member| member != &target);
                        }
                    }
                },
                cx,
            );
        }
        cx.notify();
    }

    fn terminal_command_should_handoff_focus(&self, command: &str) -> bool {
        let Some(command_name) = terminal_command_executable(command) else {
            return false;
        };
        self.settings_store
            .settings()
            .terminal
            .command_bar
            .focus_handoff_commands
            .iter()
            .any(|candidate| candidate == &command_name)
    }

    pub(super) fn switch_locale(&mut self, locale: Locale, cx: &mut Context<Self>) {
        // Route language changes through the same settings mutation path as the
        // settings UI so native plugin language/settings subscriptions observe
        // menu-triggered locale switches too.
        self.edit_settings(
            |settings| settings.general.language = settings_language_from_locale(locale),
            cx,
        );
    }

    pub(super) fn sync_tab_titles(&mut self, cx: &mut App) {
        // Localized tab titles are derived only when the locale changes. Keeping
        // this work out of render avoids allocating every translated title on
        // unrelated terminal repaint frames.
        let i18n = &self.i18n;
        self.tab_host.update(cx, |tab_host, _| {
            tab_host.sync_tab_titles(|key| i18n.t(key))
        });
    }

    pub(super) fn render_search_bar(&self, pane_id: PaneId, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let Some(search) = self.search.panes.get(&pane_id) else {
            return div().into_any_element();
        };
        let Some(editor) = search.editor.clone() else {
            return div().into_any_element();
        };
        let input_height = search_input_height(
            editor.read(cx).buffer().line_count(),
            editor.read(cx).line_height(),
        );
        let has_query = !search.query.is_empty();
        let match_count = search.match_count;
        let active_match = search.active_match.filter(|index| *index < match_count);
        let navigation_disabled = !has_query || match_count == 0;
        let invalid_pattern = search.invalid_regex;
        let result_label = if invalid_pattern {
            self.i18n.t("search.invalid_regex")
        } else if !has_query {
            String::new()
        } else if match_count == 0 {
            self.i18n.t("search.no_results")
        } else {
            format!("{}/{}", active_match.unwrap_or(0) + 1, match_count)
        };

        let visible = search.visible;
        let panel = search_panel(&self.tokens)
            .id(("terminal-search", pane_id.0))
            .relative()
            .top_0()
            .right_0()
            .when(visible, |panel| {
                panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(
                search_row()
                    .border_b_1()
                    .border_color(rgba((theme.border << 8) | 0x99))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Search,
                        15.0,
                        rgb(theme.text_muted),
                    ))
                    .child(
                        div()
                            .id(("terminal-search-input", pane_id.0))
                            .aria_label(self.i18n.t("search.placeholder"))
                            .flex_1()
                            .min_w(px(160.0))
                            .max_w_full()
                            .h(px(input_height))
                            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                                this.focus_search_pane(pane_id, cx);
                            }))
                            .child(editor),
                    )
                    .child({
                        let mut row = search_mode_group();
                        for (index, text, key, selected) in [
                            (
                                0usize,
                                "Aa",
                                "search.match_case",
                                search.options.case_sensitive,
                            ),
                            (1, ".*", "search.use_regex", search.options.regex),
                        ] {
                            let tokens = self.tokens;
                            let label = self.i18n.t(key);
                            row = row.child(
                                search_mode_button(&tokens, text, selected)
                                    .id(("terminal-search-mode", index))
                                    .aria_label(label.clone())
                                    .tooltip(move |_, cx| {
                                        oxideterm_gpui_ui::tooltip::tooltip_view(
                                            tokens,
                                            label.clone(),
                                            None,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            if let Some(search) =
                                                this.search.panes.get_mut(&pane_id)
                                            {
                                                match index {
                                                    0 => {
                                                        search.options.case_sensitive =
                                                            !search.options.case_sensitive
                                                    }
                                                    _ => {
                                                        search.options.regex = !search.options.regex
                                                    }
                                                }
                                            }
                                            this.focus_search_editor(pane_id, window, cx);
                                            this.update_search_query_for_pane(pane_id, true, cx);
                                            cx.stop_propagation();
                                        }),
                                    ),
                            );
                        }
                        row
                    })
                    .when(has_query, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .max_w_full()
                                .min_w(px(48.0))
                                .text_size(px(12.0))
                                .text_color(rgb(theme.text_muted))
                                .child(result_label),
                        )
                    })
                    .child(
                        search_action_button(
                            &self.tokens,
                            ("terminal-search-arrow-up", pane_id.0),
                            "lucide/arrow-up.svg",
                            self.i18n.t("ide.find_previous"),
                            navigation_disabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.search_next_for_pane(pane_id, false, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        search_action_button(
                            &self.tokens,
                            ("terminal-search-arrow-down", pane_id.0),
                            "lucide/arrow-down.svg",
                            self.i18n.t("ide.find_next"),
                            navigation_disabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.search_next_for_pane(pane_id, true, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        search_action_button(
                            &self.tokens,
                            ("terminal-search-x", pane_id.0),
                            "lucide/x.svg",
                            self.i18n.t("ide.close_search"),
                            false,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, window, cx| {
                                let restore_focus = this.search.focused == Some(pane_id)
                                    || this.active_pane_id(cx) == Some(pane_id);
                                this.hide_search(pane_id, cx);
                                if restore_focus
                                    && let Some(pane) =
                                        this.tab_host.read(cx).panes().get(&pane_id).cloned()
                                {
                                    pane.update(cx, |pane, cx| pane.focus(window, cx));
                                }
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );
        let panel = panel.child(
            div()
                .px(px(12.0))
                .py(px(7.0))
                .text_size(px(11.0))
                .text_color(rgb(theme.text_muted))
                .child(self.i18n.t("search.visible_terminal_hint")),
        );
        div()
            .absolute()
            .top(px(12.0))
            .right(px(12.0))
            .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                &self.tokens,
                ("terminal-search-bar", pane_id.0),
                div().child(panel),
                -8.0,
                0.96,
                gpui::point(1.0, 0.0),
                oxideterm_gpui_ui::motion::MotionDuration::Micro,
                visible,
            ))
            .into_any_element()
    }
}

fn terminal_command_executable(command: &str) -> Option<String> {
    let segment = command
        .trim()
        .split("&&")
        .flat_map(|part| part.split("||"))
        .flat_map(|part| part.split(';'))
        .find(|part| !part.trim().is_empty())?;
    let tokens = shell_words(segment);
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index].trim();
        if token.is_empty()
            || token.starts_with('-')
            || token
                .split_once('=')
                .is_some_and(|(name, _)| is_shell_assignment_name(name))
        {
            index += 1;
            continue;
        }
        if matches!(token, "sudo" | "command" | "exec" | "env") {
            index += 1;
            continue;
        }
        return token.rsplit('/').next().map(|name| name.to_lowercase());
    }
    None
}

fn shell_words(segment: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in segment.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn is_shell_assignment_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first == '_' || first.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

#[cfg(test)]
mod terminal_command_bar_behavior_tests {
    use super::*;

    fn tab_keystroke_with(modifiers: gpui::Modifiers) -> gpui::Keystroke {
        gpui::Keystroke {
            key: "tab".to_string(),
            modifiers,
            ..Default::default()
        }
    }

    #[test]
    fn terminal_tab_capture_matches_terminal_tab_chords_only() {
        assert!(terminal_tab_capture_keystroke(&tab_keystroke_with(
            gpui::Modifiers::default()
        )));
        assert!(terminal_tab_capture_keystroke(&tab_keystroke_with(
            gpui::Modifiers {
                shift: true,
                ..Default::default()
            }
        )));
        assert!(!terminal_tab_capture_keystroke(&tab_keystroke_with(
            gpui::Modifiers {
                control: true,
                ..Default::default()
            }
        )));
        assert!(!terminal_tab_capture_keystroke(&tab_keystroke_with(
            gpui::Modifiers {
                platform: true,
                ..Default::default()
            }
        )));
    }

    #[test]
    fn command_executable_supports_focus_handoff_detection() {
        assert_eq!(
            terminal_command_executable("vim src/main.rs").as_deref(),
            Some("vim")
        );
        assert_eq!(
            terminal_command_executable("FOO=1 sudo /usr/bin/nvim").as_deref(),
            Some("nvim")
        );
        assert_eq!(terminal_command_executable("A=1 B=2").as_deref(), None);
    }

    #[test]
    fn named_broadcast_resolution_isolated_and_skips_offline_members() {
        let ssh_one = oxideterm_settings::TerminalBroadcastTargetRef {
            kind: oxideterm_settings::TerminalBroadcastTargetKind::Ssh,
            saved_connection_id: "ssh-one".to_string(),
        };
        let ssh_two = oxideterm_settings::TerminalBroadcastTargetRef {
            kind: oxideterm_settings::TerminalBroadcastTargetKind::Ssh,
            saved_connection_id: "ssh-two".to_string(),
        };
        let offline = oxideterm_settings::TerminalBroadcastTargetRef {
            kind: oxideterm_settings::TerminalBroadcastTargetKind::Mosh,
            saved_connection_id: "offline".to_string(),
        };
        let entries = vec![
            TerminalBroadcastEntry {
                pane_id: PaneId(1),
                label: "one".to_string(),
                kind: TabKind::SshTerminal,
                saved_connection: Some(ssh_one.clone()),
            },
            TerminalBroadcastEntry {
                pane_id: PaneId(2),
                label: "two".to_string(),
                kind: TabKind::SshTerminal,
                saved_connection: Some(ssh_two.clone()),
            },
            TerminalBroadcastEntry {
                pane_id: PaneId(3),
                label: "temporary".to_string(),
                kind: TabKind::SshTerminal,
                saved_connection: None,
            },
        ];

        assert_eq!(
            resolve_terminal_broadcast_entries(
                &[ssh_one.clone(), ssh_one, offline],
                entries.clone(),
            ),
            vec![PaneId(1)]
        );
        assert_eq!(
            resolve_terminal_broadcast_entries(&[ssh_two], entries),
            vec![PaneId(2)]
        );
    }
}

fn terminal_recording_default_name_label(session_label: &str) -> String {
    // Tauri uses sessionId.slice(0, 8) in the suggested asciicast file name.
    session_label.chars().take(8).collect()
}

pub(super) fn classify_command_risk(command: &str) -> Option<&'static str> {
    // Completion suggestions still store presentation labels as strings, so
    // adapt the domain result at the existing app boundary.
    match classify_quick_command_risk(command) {
        Some(QuickCommandRisk::High) => Some("high"),
        Some(QuickCommandRisk::Medium) => Some("medium"),
        None => None,
    }
}

#[cfg(test)]
mod keybinding_update_tests {
    use super::*;
    use gpui::{FocusHandle, KeyBinding, TestAppContext};

    struct ShortcutTarget {
        focus: FocusHandle,
        actions: usize,
        input: Vec<String>,
    }

    impl Render for ShortcutTarget {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Workspace")
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &NewTerminal, _, _| this.actions += 1))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    this.input
                        .push(event.keystroke.unparse(cx.platform_info().os));
                }))
        }
    }

    #[gpui::test]
    fn runtime_rebind_releases_old_shortcut_during_window_update(cx: &mut TestAppContext) {
        use crate::keybindings::{KeybindingSide, action_definition, runtime_rebind_key_bindings};

        cx.update(|cx| cx.bind_keys([KeyBinding::new("ctrl-t", NewTerminal, Some("Workspace"))]));
        let previous = action_definition("app.newTerminal")
            .unwrap()
            .default_combo(KeybindingSide::Other)
            .clone();
        let mut next = previous.clone();
        next.key = "p".into();
        let (target, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            ShortcutTarget {
                focus,
                actions: 0,
                input: Vec::new(),
            }
        });
        cx.simulate_keystrokes("ctrl-t");
        target.read_with(cx, |target, _| assert_eq!(target.actions, 1));
        for (label, previous, next, expected_input, expected_actions) in [
            ("rebind", Some(&previous), Some(&next), vec!["ctrl-t"], 1),
            ("unbind", Some(&next), None, vec!["ctrl-t", "ctrl-p"], 0),
            ("restore", None, Some(&previous), vec!["ctrl-p"], 1),
        ] {
            target.update(cx, |target, _| {
                target.actions = 0;
                target.input.clear();
            });
            // Settings callbacks already hold the window when updating the keymap.
            cx.update(|_window, cx| {
                WorkspaceApp::apply_runtime_key_bindings(
                    runtime_rebind_key_bindings("app.newTerminal", previous, next),
                    cx,
                );
            });
            cx.simulate_keystrokes("ctrl-t ctrl-p");
            target.read_with(cx, |target, _| {
                assert_eq!(target.input, expected_input, "{label}");
                assert_eq!(target.actions, expected_actions, "{label}");
            });
        }
    }
}

#[cfg(all(test, unix))]
mod quick_command_audit_tests {
    use super::*;
    use gpui::{AppContext, IntoElement, Render, TestAppContext, div};
    use oxideterm_audit::{AuditContext, AuditOutcome, AuditQuery, AuditService, AuditSource};

    struct Root;
    impl Render for Root {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct Keys;
    impl oxideterm_audit::AuditKeyProvider for Keys {
        fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(Zeroizing::new(vec![7; 32]))
        }
        fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[gpui::test]
    fn quick_command_three_target_dispatch_records_partial_and_target_results(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let _registration = AuditContext::new(service.client(), AuditSource::User).install();
        let (_, cx) = cx.add_window_view(|_, _| Root);
        let panes = cx.update(|window, cx| {
            (0..3)
                .map(|_| {
                    let config = oxideterm_terminal::LocalPtyConfig {
                        shell: Some(oxideterm_terminal::ShellInfo::new(
                            "test-cat", "cat", "/bin/cat",
                        )),
                        load_profile: false,
                        ..Default::default()
                    };
                    cx.new(|cx| {
                        TerminalPane::new_local_with_config_and_preferences(
                            config,
                            Default::default(),
                            window,
                            cx,
                        )
                        .unwrap()
                    })
                })
                .collect::<Vec<_>>()
        });
        let sessions = panes
            .iter()
            .map(|pane| {
                pane.read_with(cx, |pane, _| {
                    pane.audit_context().unwrap().session_id.unwrap()
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(sessions.iter().collect::<HashSet<_>>().len(), 3);
        panes[2].update(cx, |pane, cx| pane.set_input_locked(true, cx));
        let targets = vec![
            (PaneId(10), Zeroizing::new("one".to_string())),
            (PaneId(20), Zeroizing::new("two".to_string())),
            (PaneId(30), Zeroizing::new("three".to_string())),
        ];
        let sent = dispatch_quick_command_batch(
            "config-three",
            targets,
            3,
            Some(PaneId(10)),
            |pane_id, command, source, parent_id| {
                let index = match pane_id {
                    PaneId(10) => 0,
                    PaneId(20) => 1,
                    PaneId(30) => 2,
                    _ => unreachable!(),
                };
                panes[index].update(cx, |pane, cx| {
                    pane.send_command_line_with_mark(command, source, parent_id, cx)
                })
            },
        );
        assert_eq!(sent, 2);

        let page = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(service.client().query(AuditQuery {
                limit: 80,
                ..Default::default()
            }))
            .unwrap();
        let operations = page
            .records
            .iter()
            .filter_map(|record| record.details.operation.as_ref())
            .collect::<Vec<_>>();
        let batch = operations
            .iter()
            .find(|operation| {
                operation.action == "quick_command_batch"
                    && operation.outcome == AuditOutcome::Partial
            })
            .unwrap();
        let commands = operations
            .iter()
            .filter(|operation| {
                operation.action == "command_execute"
                    && operation.parent_id.as_deref() == Some(batch.id.as_str())
            })
            .collect::<Vec<_>>();
        let dispatches = operations
            .iter()
            .filter(|operation| {
                operation.action == "command_dispatch"
                    && operation.phase == Some(oxideterm_audit::AuditPhase::Result)
            })
            .collect::<Vec<_>>();
        assert_eq!(dispatches.len(), 3);
        for (session, expected) in
            sessions
                .iter()
                .zip([AuditOutcome::Sent, AuditOutcome::Sent, AuditOutcome::Failed])
        {
            let dispatch = dispatches
                .iter()
                .find(|operation| operation.session_id.as_deref() == Some(session.as_str()))
                .unwrap();
            assert_eq!(dispatch.outcome, expected);
            assert!(
                dispatch.parent_id.as_deref() == Some(batch.id.as_str())
                    || commands
                        .iter()
                        .any(|command| command.id == *dispatch.parent_id.as_ref().unwrap())
            );
        }
    }
}
