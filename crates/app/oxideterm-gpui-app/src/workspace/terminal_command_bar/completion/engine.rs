use super::*;
use crate::workspace::terminal_command_sender::CompactSuggestionMode;
impl WorkspaceApp {
    pub(in crate::workspace) fn terminal_command_sender_quick_command_suggestions(
        &self,
        input: &str,
        cx: &mut Context<Self>,
    ) -> Vec<TerminalCommandSuggestion> {
        if !self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .quick_commands_enabled
        {
            return Vec::new();
        }
        let query = input.trim_start();
        if query.is_empty() {
            return Vec::new();
        }
        let target = self
            .active_pane_id(cx)
            .and_then(|pane_id| self.quick_command_context_for_pane(pane_id, cx));
        let matcher = oxideterm_quick_commands::QuickCommandMatcher::new(target.as_ref());
        let folded_query = zeroize::Zeroizing::new(query.to_lowercase());
        let commands = &self.terminal.read(cx).quick_commands.store.commands;
        let mut ranked: Vec<(f64, &oxideterm_quick_commands::QuickCommand)> = Vec::new();
        for command in commands {
            if !matcher.allows(command) || command.command.trim().is_empty() {
                continue;
            }
            if command.command == query {
                continue;
            }
            let command_score = if command.command.starts_with(query) {
                1000.0 + query.len() as f64 * 8.0
            } else {
                let folded = zeroize::Zeroizing::new(command.command.to_lowercase());
                oxideterm_terminal::folded_autosuggest_score(&folded, &folded_query, query.len())
            };
            let name_score = if command.name.starts_with(query) {
                1000.0 + query.len() as f64 * 8.0
            } else {
                let folded = zeroize::Zeroizing::new(command.name.to_lowercase());
                oxideterm_terminal::folded_autosuggest_score(&folded, &folded_query, query.len())
            };
            let score = command_score.max(name_score);
            if score > 0.0 {
                ranked.push((score, command));
            }
        }
        const MAX_QUICK_COMMAND_SUGGESTIONS: usize = 6;
        ranked.sort_unstable_by(|(left_score, left), (right_score, right)| {
            right_score
                .total_cmp(left_score)
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.command.cmp(&right.command))
        });
        ranked.truncate(MAX_QUICK_COMMAND_SUGGESTIONS);
        ranked
            .into_iter()
            .map(|(score, command)| {
                let label = if command.command.contains(['\n', '\r']) {
                    command
                        .command
                        .replace("\r\n", " ↵ ")
                        .replace(['\n', '\r'], " ↵ ")
                } else {
                    command.command.clone()
                };
                let description = match command.description.as_deref().map(str::trim) {
                    Some(desc) if !desc.is_empty() && desc != command.name => {
                        Some(format!("{} · {desc}", command.name))
                    }
                    _ => Some(command.name.clone()),
                };
                let risk = classify_command_risk(&command.command);
                TerminalCommandSuggestion {
                    kind: oxideterm_terminal::command_completion::TerminalCommandSuggestionKind::QuickCommand,
                    label,
                    insert_text: command.command.clone(),
                    description,
                    executable: false,
                    replacement: 0..input.len(),
                    group_label_key: "terminal.command_bar.group_quick_commands",
                    source_label_key: "terminal.command_bar.source_quick_command",
                    score,
                    risk,
                    inline_safe: false,
                }
            })
            .collect()
    }

    pub(in crate::workspace) fn terminal_command_sender_spec_suggestions(
        &self,
        input: &str,
        cursor: usize,
    ) -> Vec<TerminalCommandSuggestion> {
        if !self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .smart_completion
        {
            return Vec::new();
        }
        oxideterm_terminal_tools::completion::cached_spec_suggestions(
            self.settings_store.path(),
            input,
            cursor,
        )
    }
    pub(in crate::workspace) fn terminal_command_sender_visible_history_suggestions(
        &self,
        input: &str,
        cx: &mut Context<Self>,
    ) -> Vec<TerminalCommandSuggestion> {
        if !self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .smart_completion
            && self
                .terminal_command_sender
                .read(cx)
                .compact_suggestion_mode()
                != CompactSuggestionMode::History
        {
            return Vec::new();
        }
        let context = self.terminal_command_context(cx);
        self.terminal_command_history_suggestions(input, &context, cx)
    }

    pub(in crate::workspace) fn terminal_command_active_target_label(
        &self,
        cx: &mut Context<Self>,
    ) -> String {
        // Rendered command-bar chrome uses the same inferred target label as
        // completion providers without exposing the full private context model.
        self.terminal_command_context(cx).target_label
    }

    pub(in crate::workspace) fn terminal_command_context(
        &self,
        cx: &mut Context<Self>,
    ) -> TerminalCommandContext {
        let pane_id = self.active_pane_id(cx);
        let tab_projection = self.active_tab(cx).map(|tab| {
            let session_id =
                pane_id.and_then(|pane_id| tab.root_pane.as_ref()?.session_id_for_pane(pane_id));
            (
                tab.id,
                pane_id
                    .and_then(|id| self.terminal_tab_kind_for_pane(id, cx))
                    .unwrap_or_else(|| tab.kind.clone()),
                pane_id
                    .map(|id| self.terminal_pane_label(id, cx))
                    .unwrap_or_else(|| tab.title.clone()),
                session_id,
            )
        });
        let session_id = tab_projection
            .as_ref()
            .and_then(|(_, _, _, session_id)| *session_id);
        if let Some(instance) = session_id
            .and_then(|id| self.tab_host.read(cx).local_sessions.get(&id))
            .filter(|instance| instance.discovery.is_some())
        {
            return TerminalCommandContext {
                pane_id,
                session_id,
                tab_id: tab_projection.as_ref().map(|(id, ..)| *id),
                terminal_type: TerminalCommandContextType::Terminal,
                node_id: None,
                cwd: None,
                cwd_host: None,
                target_label: instance.title.clone(),
            };
        }
        let node_id = session_id.and_then(|session_id| {
            self.workspace_runtime
                .read(cx)
                .ssh_terminal_node_id(session_id)
        });
        let cwd = self.terminal_command_context_cwd(
            pane_id,
            tab_projection.as_ref().map(|(_, kind, _, _)| kind),
            cx,
        );
        let cwd_host = pane_id
            .and_then(|pane_id| self.tab_host.read(cx).panes().get(&pane_id))
            .and_then(|pane| pane.read(cx).current_working_directory_host())
            .filter(|host| !host.trim().is_empty());
        let terminal_type = match tab_projection.as_ref().map(|(_, kind, _, _)| kind) {
            Some(TabKind::LocalTerminal) => TerminalCommandContextType::LocalTerminal,
            _ => TerminalCommandContextType::Terminal,
        };
        let target_label = self.terminal_command_target_label(
            tab_projection.as_ref().map(|(_, kind, _, _)| kind),
            tab_projection
                .as_ref()
                .map(|(_, _, title, _)| title.as_str()),
            node_id.as_ref(),
            cwd.as_deref(),
            cwd_host.as_deref(),
            cx,
        );

        TerminalCommandContext {
            pane_id,
            session_id,
            tab_id: tab_projection.as_ref().map(|(tab_id, _, _, _)| *tab_id),
            terminal_type,
            node_id,
            cwd,
            cwd_host,
            target_label,
        }
    }

    fn terminal_command_target_label(
        &self,
        tab_kind: Option<&TabKind>,
        tab_title: Option<&str>,
        node_id: Option<&NodeId>,
        cwd: Option<&str>,
        cwd_host: Option<&str>,
        cx: &mut Context<Self>,
    ) -> String {
        let Some(tab_kind) = tab_kind else {
            return self.i18n.t("terminal.command_bar.remote_shell");
        };
        if *tab_kind != TabKind::LocalTerminal {
            if let Some(node_id) = node_id
                && let Some(node) = self.ssh_nodes.get(node_id)
            {
                return format!("{}@{}", node.endpoint.username, node.endpoint.host);
            }
            return tab_title.unwrap_or_default().to_string();
        }

        if let Some(identity) = self
            .active_pane_id(cx)
            .and_then(|pane_id| self.tab_host.read(cx).panes().get(&pane_id))
            .and_then(|pane| {
                pane.read(cx)
                    .with_context_tail(infer_terminal_ssh_identity_from_buffer)
            })
        {
            return identity;
        }

        if let Some(cwd_host) = cwd_host
            && cwd.is_some_and(terminal_cwd_looks_remote)
        {
            return cwd_host.to_string();
        }

        self.i18n.t("terminal.command_bar.local_shell")
    }
}
