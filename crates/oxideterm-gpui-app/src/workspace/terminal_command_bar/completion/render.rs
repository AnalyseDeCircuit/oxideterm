use super::*;
use oxideterm_gpui_terminal_tools::suggestions::{SuggestionAction, SuggestionMenu};
impl WorkspaceApp {
    pub(in crate::workspace) fn render_terminal_command_sender_suggestions(
        &self,
        suggestions: &[TerminalCommandSuggestion],
        highlighted: Option<usize>,
        show_history: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let workspace = cx.entity();
        let weak = workspace.downgrade();
        let control_id = "command-history-scope";
        let active_scope = usize::from(self.terminal_history_all_connections);
        SuggestionMenu {
            tokens: self.tokens,
            i18n: &self.i18n,
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            all: self.terminal_history_all_connections,
            previous_scope: show_history
                .then(|| self.segmented_control_user_previous_index(control_id, active_scope))
                .flatten()
                .unwrap_or(active_scope),
            transition_active: show_history
                && self.segmented_control_user_transition_active(control_id, active_scope),
            paused: show_history
                && self
                    .active_command_history(cx)
                    .is_some_and(|history| history.is_paused()),
            failed: show_history && self.terminal_history_store.failed(),
            button: &|icon, size, key, listener| {
                self.workspace_tooltip_icon_button(
                    icon,
                    size,
                    rgb(self.tokens.ui.text_muted),
                    IconButtonOptions::compact(24.0),
                    self.i18n.t(key),
                    "command-history-action",
                    true,
                    listener,
                    workspace.clone(),
                )
            },
            dispatch: std::rc::Rc::new(move |event, cx| {
                let _ = weak.update(cx, |this, cx| match event {
                    SuggestionAction::Scope(all) => {
                        let index = usize::from(all);
                        if index != active_scope {
                            this.begin_user_segmented_control_transition_from(
                                control_id,
                                active_scope,
                                index,
                                cx,
                            );
                        }
                        this.terminal_history_all_connections = all;
                        this.terminal_command_sender
                            .update(cx, |sender, cx| sender.show_compact_history(cx));
                        cx.notify();
                    }
                    SuggestionAction::Pause => {
                        if let Some(history) = this.active_command_history(cx) {
                            history.set_paused(!history.is_paused());
                        }
                        cx.notify();
                    }
                    SuggestionAction::Clear => this.open_command_history_clear_confirm(
                        this.terminal_history_all_connections,
                        cx,
                    ),
                    SuggestionAction::Accept(item) => {
                        this.accept_terminal_command_sender_suggestion(item, cx)
                    }
                    SuggestionAction::Remove(command) => {
                        this.remove_history_suggestion(command, cx)
                    }
                });
            }),
        }
        .render(suggestions, highlighted, show_history)
    }
}
