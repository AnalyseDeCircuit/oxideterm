// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    page::{KNOWLEDGE_DOCUMENT_PAGE_SIZE, KnowledgePage},
    workspace::KnowledgeViews,
};
use gpui::{App, Entity, PathPromptOptions, SharedString, Window};
use oxideterm_gpui_settings_view::knowledge_page::{KnowledgeSection, KnowledgeSettingsFrame};
use oxideterm_i18n::I18n;
use oxideterm_settings::SettingsStore;
use oxideterm_settings_model::{KnowledgeDeleteTarget, SettingsSectionId};
use std::path::{Path, PathBuf};

pub struct KnowledgeSettings<'a> {
    pub page: Entity<KnowledgePage>,
    pub views: &'a KnowledgeViews,
    pub i18n: &'a I18n,
    pub settings_store: &'a SettingsStore,
    pub open_path: fn(&Path) -> bool,
}
impl KnowledgeSettings<'_> {
    pub fn prepare(&self, section: SettingsSectionId, cx: &mut App) -> KnowledgeSection {
        let ai = &self.page;
        let model = ai.read(cx);
        let store = model.rag_store();
        let selected = model.knowledge_selected_collection_id().map(str::to_owned);
        let error = model.knowledge_error().map(str::to_owned);
        KnowledgeSection::load(
            section,
            &store,
            selected.as_deref(),
            error.as_deref(),
            |collection| {
                let stats = ai.update(cx, |ai, cx| {
                    ai.request_knowledge_collection_stats(collection, cx)
                });
                (ai.read(cx).knowledge_document_page(collection), stats)
            },
        )
    }

    pub fn frame<'a>(
        &self,
        compact_row_height: f32,
        has_background: bool,
        cx: &'a App,
    ) -> KnowledgeSettingsFrame<'a> {
        let ai = self.page.read(cx);
        KnowledgeSettingsFrame {
            page_size: KNOWLEDGE_DOCUMENT_PAGE_SIZE,
            compact_row_height,
            has_background,
            import_progress: ai.knowledge_import_progress(),
            embedding_progress: ai.knowledge_embedding_progress(),
            reindex_progress: ai.knowledge_reindex_progress(),
            embedding_config_expanded: ai.knowledge_embedding_config_expanded(),
            external_edit_id: ai
                .knowledge_external_edit()
                .map(|edit| edit.doc_id.as_str()),
            embedding_model: "",
        }
    }
    pub fn knowledge_create_collection(&self, cx: &mut App) {
        let error_message = self
            .i18n
            .t("settings_view.knowledge.error_create_collection");
        self.page.update(cx, |entity, cx| {
            entity.create_knowledge_collection(error_message);
            cx.notify();
        });

        self.views.view.update(cx, |view, cx| {
            view.refresh_knowledge_navigator(true, cx);
        });
    }

    pub fn knowledge_create_blank_document(&self, cx: &mut App) -> bool {
        let error_message = self.i18n.t("settings_view.knowledge.error_create_document");
        let creation = self.page.update(cx, |entity, cx| {
            let creation = entity.create_blank_knowledge_document(error_message);
            cx.notify();
            creation
        });
        let Some((document, open_in_workspace)) = creation else {
            return false;
        };
        let document_id = document.id.clone();

        self.views.state.update(cx, |workspace, _cx| {
            workspace.insert_created_document(document);
        });
        self.views.view.update(cx, |view, cx| {
            view.refresh_knowledge_navigator(true, cx);
        });
        {
            if open_in_workspace {
                self.views.view.update(cx, |view, cx| {
                    view.select_knowledge_document(document_id, cx);
                });
            } else {
                self.knowledge_open_external(document_id, cx);
            }
        }

        true
    }

    fn knowledge_delete_collection(&self, collection_id: String, cx: &mut App) {
        let error_message = self.i18n.t("settings_view.knowledge.error_delete");
        let deleted = self.page.update(cx, |entity, cx| {
            let deleted = entity.delete_knowledge_collection(&collection_id, error_message);
            cx.notify();
            deleted
        });
        if deleted {
            self.views.state.update(cx, |workspace, entity_cx| {
                workspace.remove_collection(&collection_id, entity_cx);
            });
            self.views.view.update(cx, |view, cx| {
                view.refresh_knowledge_navigator(true, cx);
            });
        }
    }

    fn knowledge_delete_document(&self, document_id: String, cx: &mut App) {
        let error_message = self.i18n.t("settings_view.knowledge.error_delete");
        let deleted = self.page.update(cx, |entity, cx| {
            let deleted = entity.delete_knowledge_document(&document_id, error_message);
            cx.notify();
            deleted
        });
        if deleted {
            self.views.state.update(cx, |workspace, _cx| {
                workspace.remove_document(&document_id);
            });
            self.views.view.update(cx, |view, cx| {
                view.refresh_knowledge_navigator(true, cx);
            });
        }
    }

    pub fn knowledge_reindex(&self, collection_id: String, cx: &mut App) {
        self.page.update(cx, |entity, cx| {
            entity.request_knowledge_reindex(collection_id, cx);
        });
    }

    pub fn knowledge_cancel_reindex(&self, cx: &mut App) {
        self.page.update(cx, |entity, _| {
            entity.cancel_knowledge_reindex();
        });
    }

    pub fn knowledge_import_files(
        &self,
        collection_id: String,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(
                self.i18n.t("settings_view.knowledge.import_files"),
            )),
        });
        let paths = async move {
            match receiver.await {
                Ok(Ok(paths)) => paths,
                _ => None,
            }
        };
        let error_message = self.i18n.t("settings_view.knowledge.error_import");
        self.page.update(cx, |entity, cx| {
            entity.start_knowledge_import(paths, collection_id, error_message, cx);
        });
    }

    pub fn knowledge_generate_embeddings(&self, collection_id: String, cx: &mut App) {
        let job = super::page::EmbeddingJob::prepare(self.settings_store.settings(), self.i18n);
        self.page.update(cx, |page, cx| {
            page.request_embeddings(collection_id, job, cx)
        });
    }

    pub fn knowledge_open_external(&self, document_id: String, cx: &mut App) {
        let error_message = self.i18n.t("settings_view.knowledge.error_open_external");
        let edit_dir = self
            .settings_store
            .path()
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("rag-edit");
        let prepared = self.page.update(cx, |entity, _cx| {
            entity.prepare_knowledge_external_edit(&document_id, edit_dir, error_message.clone())
        });
        let Some((path, edit)) = prepared else {
            return;
        };
        // Launching the platform editor is a window adapter; document content
        // and edit ownership remain inside the AI entity.
        let opened = (self.open_path)(&path);
        self.page.update(cx, |entity, cx| {
            entity.finish_knowledge_external_open(edit, opened, error_message);
            cx.notify();
        });
    }

    pub fn knowledge_confirm_delete(&self, cx: &mut App) {
        let confirm = self
            .page
            .update(cx, |entity, _cx| entity.take_knowledge_delete_confirm());
        let Some(confirm) = confirm else {
            return;
        };
        match confirm.target {
            KnowledgeDeleteTarget::Collection => {
                self.knowledge_delete_collection(confirm.id, cx);
            }
            KnowledgeDeleteTarget::Document => {
                self.knowledge_delete_document(confirm.id, cx);
            }
        }
    }
}
