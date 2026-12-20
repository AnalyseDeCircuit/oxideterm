impl WorkspaceApp {
    pub(in crate::workspace) fn ensure_ai_chat_initialized(&mut self, cx: &mut App) {
        self.ai.state.update(cx, |ai, cx| {
            ai.ensure_chat_initialized(default_ai_conversations_path(), cx);
        });
    }

    pub(in crate::workspace) fn bootstrap_ai_mcp_registry(&self, cx: &App) {
        self.ai.state.read(cx).bootstrap_chat_mcp_registry(&self.settings_store.settings().ai);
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
        self.ai.state.update(cx, |state, _| state.dismiss_model_selector());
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
        if self.settings_store.settings().sidebar_ui.zen_mode {
            self.toggle_zen_mode(cx);
        }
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
        if !self.ai.state.update(cx, |ai, cx| ai.save_conversation_rename(cx)) { return; }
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

    pub(in crate::workspace) fn clear_ai_conversations(&mut self, cx: &mut App) {
        self.ai.conversations.clear_ai_conversations(cx);
        self.ime_marked_text = None;
    }

    pub(in crate::workspace) fn cancel_ai_chat_stream_without_notify(&mut self, cx: &mut App) {
        self.ai.conversations.cancel_ai_chat_stream_without_notify(cx);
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
