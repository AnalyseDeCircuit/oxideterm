use super::*;
use oxideterm_gpui_settings_view::cli_companion::run_cli_companion_operation;

impl WorkspaceApp {
    pub(in crate::workspace) fn refresh_cli_companion_status(&mut self, cx: &mut Context<Self>) {
        self.start_cli_companion_operation(CliCompanionOperation::Refresh, cx);
    }

    pub(super) fn start_cli_companion_operation(
        &mut self,
        operation: CliCompanionOperation,
        cx: &mut Context<Self>,
    ) {
        let runtime = self.forwarding_runtime.clone();
        self.settings_workspace.update(cx, |settings, cx| {
            settings.start_cli_companion_operation(
                operation,
                runtime,
                run_cli_companion_operation,
                cx,
            );
        });
    }
}
