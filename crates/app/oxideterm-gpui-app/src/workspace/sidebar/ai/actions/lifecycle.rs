impl WorkspaceApp {
    pub(in crate::workspace) fn ensure_ai_chat_initialized(&mut self, cx: &mut App) {
        self.ai.state.update(cx, |ai, cx| {
            ai.ensure_chat_initialized(default_ai_conversations_path(), cx);
        });
    }

    pub(in crate::workspace) fn bootstrap_ai_mcp_registry(&self, cx: &App) {
        self.ai
            .state
            .read(cx)
            .bootstrap_chat_mcp_registry(&self.settings_store.settings().ai);
    }

    pub(in crate::workspace) fn clear_ai_sidebar_keyboard_focus(&mut self, cx: &mut App) {
        self.ai.state.update(cx, |ai, _cx| {
            ai.blur_chat_input(false);
        });
        self.close_ai_model_selector(cx);
        self.ime_marked_text = None;
    }

    pub(in crate::workspace) fn close_ai_sidebar_popovers(&mut self, cx: &mut App) {
        self.ai.state.update(cx, |ai, _cx| {
            ai.close_chat_popovers();
        });
        self.close_ai_model_selector(cx);
    }

    pub(in crate::workspace) fn close_ai_model_selector(&mut self, cx: &mut App) {
        self.ai
            .state
            .update(cx, |state, _| state.dismiss_model_selector());
        self.ime_marked_text = None;
    }

    pub(in crate::workspace) fn cancel_ai_chat_stream(&mut self, cx: &mut Context<Self>) {
        self.cancel_ai_chat_stream_without_notify(cx);
        self.ai.state.read(cx).persist_chat_state();
        cx.notify();
    }

    pub(in crate::workspace) fn select_ai_conversation(&mut self, id: String, cx: &mut App) {
        self.ai.state.update(cx, |ai, cx| {
            ai.select_conversation(id);
            ai.reset_chat_for_conversation_selection();
            cx.notify();
        });
    }

    pub(in crate::workspace) fn inspect_ai_floating_approval(
        &mut self,
        conversation_id: String,
        agent_run_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.open_context_sidebar_panel(ContextSidebarPanel::Assistant, cx) {
            return;
        }
        self.select_ai_conversation(conversation_id, cx);
        if let Some(run_id) = agent_run_id
            .as_deref()
            .and_then(|id| oxideterm_ai::agent::AgentRunId::parse(id).ok())
        {
            self.ai.state.update(cx, |ai, cx| {
                ai.open_agent_detail(run_id, cx);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(in crate::workspace) fn begin_ai_conversation_rename(
        &mut self,
        id: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title_len = title.encode_utf16().count();
        self.ai.state.update(cx, |ai, _cx| {
            ai.begin_conversation_rename(id, title);
        });
        self.ime_marked_text = None;
        self.set_ime_selection_from_anchor(WorkspaceImeTarget::AiConversationRename, 0, title_len);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn save_ai_conversation_rename(&mut self, cx: &mut Context<Self>) {
        if !self
            .ai
            .state
            .update(cx, |ai, cx| ai.save_conversation_rename(cx))
        {
            return;
        }
        self.clear_ime_selection();
        self.ime_marked_text = None;
        cx.notify();
    }

    pub(in crate::workspace) fn cancel_ai_conversation_rename(&mut self, cx: &mut Context<Self>) {
        self.ai.state.update(cx, |ai, _cx| {
            ai.clear_conversation_rename();
        });
        self.clear_ime_selection();
        self.ime_marked_text = None;
        cx.notify();
    }

    pub(in crate::workspace) fn delete_ai_conversation(&mut self, id: &str, cx: &mut App) {
        self.ai.conversations.delete_ai_conversation(id, cx);
    }

    pub(in crate::workspace) fn batch_delete_ai_conversations(
        &mut self,
        ids: Vec<String>,
        cx: &mut App,
    ) {
        self.ai.conversations.delete_ai_conversations(&ids, cx);
    }

    pub(in crate::workspace) fn active_ai_session_scope(
        &self,
        cx: &App,
    ) -> Option<oxideterm_ai::AiConversationSessionScope> {
        let tab = self.active_tab(cx)?;
        if let Some((session_id, node_id)) = self.ai_active_ssh_session(cx) {
            let (host_key, host_label) = if let Some(node) = self.ssh_nodes.get(&node_id) {
                let key = if let Some(saved_id) = &node.saved_connection_id {
                    format!(
                        "ssh:saved:{saved_id}:{}@{}:{}",
                        node.endpoint.username, node.endpoint.host, node.endpoint.port
                    )
                } else {
                    format!(
                        "ssh:{}@{}:{}",
                        node.endpoint.username, node.endpoint.host, node.endpoint.port
                    )
                };
                (key, node.title.clone())
            } else {
                (format!("ssh:node:{node_id:?}"), tab.title.clone())
            };
            return Some(oxideterm_ai::AiConversationSessionScope {
                session_id: Some(session_id.0.to_string()),
                host_key: Some(host_key),
                host_label: Some(host_label),
            });
        }
        let session_id = self.ai_active_terminal_session_id(cx)?;
        let host_key = match tab.kind {
            TabKind::LocalTerminal => Some("local".to_string()),
            _ => Some(format!("session:{}", session_id.0)),
        };
        Some(oxideterm_ai::AiConversationSessionScope {
            session_id: Some(session_id.0.to_string()),
            host_key,
            host_label: Some(tab.title.clone()),
        })
    }

    pub(in crate::workspace) fn sync_ai_conversation_search(&mut self, cx: &mut Context<Self>) {
        let scope = self.active_ai_session_scope(cx);
        self.ai.state.update(cx, |ai, cx| {
            ai.sync_conversation_search(scope.as_ref());
            cx.notify();
        });
    }

    pub(in crate::workspace) fn clear_ai_conversation_search(&mut self, cx: &mut Context<Self>) {
        self.ai.state.update(cx, |ai, cx| {
            ai.clear_conversation_search();
            ai.focus_conversation_search();
            cx.notify();
        });
        self.ime_marked_text = None;
        self.clear_ime_selection();
        cx.notify();
    }

    pub(in crate::workspace) fn visible_ai_workbench_count(&self, cx: &App) -> usize {
        let scope = self.active_ai_session_scope(cx);
        let ai = self.ai.state.read(cx);
        oxideterm_gpui_ai::sidebar::transcript::workbench_visible_rows(ai, scope.as_ref()).len()
    }

    pub(in crate::workspace) fn select_highlighted_ai_conversation(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let scope = self.active_ai_session_scope(cx);
        let target_id = {
            let ai = self.ai.state.read(cx);
            let rows =
                oxideterm_gpui_ai::sidebar::transcript::workbench_visible_rows(ai, scope.as_ref());
            let idx = ai
                .chat_ui()
                .conversation_highlight_index
                .unwrap_or(0)
                .min(rows.len().saturating_sub(1));
            rows.get(idx).map(|row| row.id.to_string())
        };
        if let Some(id) = target_id {
            self.select_ai_conversation(id, cx);
            self.ime_marked_text = None;
            self.clear_ime_selection();
            cx.notify();
        }
    }

    pub(in crate::workspace) fn export_ai_conversation_markdown(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(String, String), ()>>();
        let export_task = self.ai.state.read(cx).request_conversation_markdown_export(
            &id,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        let default_dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let failed_message = self.i18n.t("ai.chat.export_markdown_failed");
        let saved_template = self.i18n.t("ai.chat.export_markdown_saved");
        cx.spawn(async move |this, cx| {
            let _keep_task = export_task;
            let Ok(Ok((filename, markdown))) = rx.await else {
                let _ = this.update(cx, |app, cx| {
                    app.push_ai_settings_toast(failed_message, TerminalNoticeVariant::Error, cx);
                });
                return;
            };
            let picker = cx.update(|cx| cx.prompt_for_new_path(&default_dir, Some(&filename)));
            let Ok(Ok(Some(path))) = picker.await else {
                return;
            };
            let write_path = path.clone();
            let write_result = cx
                .background_executor()
                .spawn(async move { std::fs::write(&write_path, markdown) })
                .await;
            let _ = this.update(cx, |app, cx| match write_result {
                Ok(()) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&filename);
                    app.push_ai_settings_toast(
                        saved_template.replace("{{name}}", name),
                        TerminalNoticeVariant::Success,
                        cx,
                    );
                }
                Err(_) => {
                    app.push_ai_settings_toast(failed_message, TerminalNoticeVariant::Error, cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn clear_ai_conversations(&mut self, cx: &mut App) {
        self.ai.conversations.clear_ai_conversations(cx);
        self.ime_marked_text = None;
    }

    pub(in crate::workspace) fn cancel_ai_chat_stream_without_notify(&mut self, cx: &mut App) {
        self.ai
            .conversations
            .cancel_ai_chat_stream_without_notify(cx);
    }

    pub(in crate::workspace) fn open_ai_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_workspace.update(cx, |settings, cx| {
            settings.set_active_tab(SettingsTab::Ai, cx)
        });
        self.open_settings(window, cx);
    }
}
