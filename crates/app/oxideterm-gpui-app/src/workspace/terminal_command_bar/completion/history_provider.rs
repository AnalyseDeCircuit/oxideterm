use super::*;

impl WorkspaceApp {
    pub(super) fn terminal_command_history_suggestions(
        &self,
        input: &str,
        context: &TerminalCommandContext,
        cx: &mut Context<Self>,
    ) -> Vec<TerminalCommandSuggestion> {
        self.terminal_tools.read(cx).history_suggestions(
            input,
            self.terminal_history_all_connections
                .then_some(&self.terminal_history_store),
            &context.target_label,
            context
                .pane_id
                .and_then(|id| self.tab_host.read(cx).panes().get(&id))
                .map(|pane| pane.read(cx).command_history()),
            classify_command_risk,
        )
    }
}
