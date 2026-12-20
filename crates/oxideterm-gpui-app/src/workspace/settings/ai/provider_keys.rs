use super::*;
use oxideterm_gpui_ai::provider_settings::ProviderSettingsHost;
use oxideterm_gpui_settings_view::ai::{
    confirm::AiSettingsConfirmIntent, providers::AiProviderBindings,
};

impl ProviderSettingsHost for WorkspaceApp {
    fn ai_state(&self) -> &Entity<ai_state::AiWorkspaceEntity> {
        &self.ai.state
    }
    fn preferences(&self) -> &PersistedSettings {
        self.settings_store.settings()
    }
    fn locale(&self) -> &I18n {
        &self.i18n
    }
    fn edit_preferences(
        &mut self,
        edit: impl FnOnce(&mut PersistedSettings),
        cx: &mut Context<Self>,
    ) {
        self.edit_settings(edit, cx);
    }
    fn clear_model_selection(&mut self) {
        self.clear_ime_selection();
    }
    fn confirm_provider_edit(
        &mut self,
        intent: AiSettingsConfirmIntent,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ai_settings_confirm(intent, name, cx);
    }
    fn provider_notice(
        &mut self,
        message: String,
        variant: TerminalNoticeVariant,
        cx: &mut Context<Self>,
    ) {
        self.push_ai_settings_toast(message, variant, cx);
    }
}
impl WorkspaceApp {
    pub(in crate::workspace) fn ai_provider_settings_bindings(
        cx: &Context<Self>,
    ) -> AiProviderBindings {
        Self::provider_bindings(cx)
    }
    pub(in crate::workspace) fn ai_provider_has_key_cached(
        &self,
        provider_id: &str,
        cx: &App,
    ) -> bool {
        self.ai.state.read(cx).provider_has_key(provider_id)
    }

    pub(in crate::workspace) fn ensure_ai_provider_key_statuses(&mut self, cx: &mut Context<Self>) {
        let provider_views = ai_provider_views(self.settings_store.settings());
        self.ensure_ai_provider_key_statuses_for_views(&provider_views, cx);
    }

    pub(in crate::workspace) fn remove_ai_provider_api_key(
        &mut self,
        provider_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.ai.state.update(cx, |ai, cx| {
            ai.remove_provider_key(provider_id.to_string(), cx);
        });
        cx.notify();
    }
}
