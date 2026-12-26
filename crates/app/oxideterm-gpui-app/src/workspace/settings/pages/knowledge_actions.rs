use super::*;
use oxideterm_gpui_ai::knowledge::settings::KnowledgeSettings;

impl WorkspaceApp {
    pub(in crate::workspace) fn show_knowledge_document_page(
        &mut self,
        collection_id: String,
        page: usize,
        cx: &mut Context<Self>,
    ) {
        self.knowledge_page(cx).update(cx, |ai, cx| {
            ai.set_knowledge_document_page(collection_id, page);
            cx.notify();
        });
        self.sync_settings_section_list_state(cx);
        self.settings_workspace
            .read(cx)
            .section_list
            .scroll_to_section(
                SettingsTab::Knowledge,
                SettingsSectionId::KnowledgeDocuments,
                self.settings_dynamic_section_counts(cx),
            );
        cx.notify();
    }

    pub(super) fn knowledge_settings(&self, cx: &App) -> KnowledgeSettings<'_> {
        KnowledgeSettings {
            page: self.knowledge_page(cx),
            views: &self.knowledge_workspace,
            i18n: &self.i18n,
            settings_store: &self.settings_store,
            open_path: |path| open_path_external(path).is_ok(),
        }
    }
    pub(in crate::workspace) fn knowledge_create_collection(&mut self, cx: &mut Context<Self>) {
        self.knowledge_settings(cx).knowledge_create_collection(cx);
        self.settings_input_draft.clear();
        cx.notify();
    }
    pub(in crate::workspace) fn knowledge_create_blank_document(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let created = self
            .knowledge_settings(cx)
            .knowledge_create_blank_document(cx);
        if created {
            self.settings_input_draft.clear();
        }
        cx.notify();
        created
    }
    pub(in crate::workspace) fn knowledge_import_files(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.knowledge_settings(cx)
            .knowledge_import_files(id, window, cx);
    }
    pub(in crate::workspace) fn knowledge_confirm_delete(&mut self, cx: &mut Context<Self>) {
        self.knowledge_settings(cx).knowledge_confirm_delete(cx);
        cx.notify();
    }
    pub(in crate::workspace) fn knowledge_sync_external_edit(
        &mut self,
        notify_no_changes: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_external_edit()
            .is_none()
        {
            return;
        }
        let error_message = self.i18n.t("settings_view.knowledge.error_sync");
        let outcome = self.knowledge_page(cx).update(cx, |entity, cx| {
            let outcome = entity.sync_knowledge_external_edit(error_message, notify_no_changes, cx);
            cx.notify();
            outcome
        });
        match outcome {
            oxideterm_gpui_ai::knowledge::page::KnowledgeExternalSyncOutcome::NoChanges
                if notify_no_changes =>
            {
                self.push_ai_settings_toast(
                    self.i18n.t("settings_view.knowledge.doc_no_changes"),
                    TerminalNoticeVariant::Success,
                    cx,
                );
            }
            oxideterm_gpui_ai::knowledge::page::KnowledgeExternalSyncOutcome::Updated => {
                self.push_ai_settings_toast(
                    self.i18n.t("settings_view.knowledge.doc_updated"),
                    TerminalNoticeVariant::Success,
                    cx,
                );
            }
            oxideterm_gpui_ai::knowledge::page::KnowledgeExternalSyncOutcome::NoEdit
            | oxideterm_gpui_ai::knowledge::page::KnowledgeExternalSyncOutcome::NoChanges
            | oxideterm_gpui_ai::knowledge::page::KnowledgeExternalSyncOutcome::Failed => {}
        }
        cx.notify();
    }
}
