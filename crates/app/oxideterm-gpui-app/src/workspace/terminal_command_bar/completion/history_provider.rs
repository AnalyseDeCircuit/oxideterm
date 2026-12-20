use super::*;

impl WorkspaceApp {
    pub(super) fn terminal_command_history_suggestions(
        &self,
        input: &str,
        allow_empty_history: bool,
        context: &TerminalCommandContext,
        cx: &mut Context<Self>,
    ) -> Vec<TerminalCommandSuggestion> {
        oxideterm_gpui_terminal_tools::history::suggestions(
            input,
            allow_empty_history,
            self.terminal_history_all_connections
                .then_some(&self.terminal_history_store),
            &context.target_label,
            || {
                let tab_host = self.tab_host.read(cx);
                context
                    .pane_id
                    .and_then(|id| tab_host.panes().get(&id))
                    .map(|pane| pane.read(cx).history_command_records())
                    .unwrap_or_default()
            },
            classify_command_risk,
        )
    }
}
