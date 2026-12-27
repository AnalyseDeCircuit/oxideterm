use gpui::Context;
use oxideterm_ai::{
    AiSmartImportDocInput, AiSmartImportError, AiSmartImportOutcome, AiSmartImportRequest,
    AiSmartImportStage, run_ai_smart_import, web_doc_lookup_available,
};
use oxideterm_connections::{
    AiImportInput, AiImportResolutionMode, ClipboardAiImportError, ConnectionImportSource,
    ConnectionStore, EXTERNAL_AI_JSON_EXAMPLE, EXTERNAL_AI_PARSER_SOURCE_URL,
    EXTERNAL_AI_SCHEMA_DOC_URL, ManagedSshKeyInfo, apply_connection_import, apply_imported_drafts,
    parse_clipboard_ai_import_detailed, preview_connection_import_with_password,
    refresh_preview_duplicates,
};
use oxideterm_i18n::I18n;
use oxideterm_settings::AiSettings;
use std::{collections::HashSet, io::Read, path::PathBuf, sync::Arc};
use zeroize::Zeroizing;

use super::ConnectionAction;
use crate::entity::{AiSmartImportFeedback, SettingsWorkspaceEntity};

impl SettingsWorkspaceEntity {
    /// Applies a settings page action and reports whether saved connections changed.
    pub fn apply_connection_action(
        &mut self,
        request: ConnectionAction,
        store: &mut ConnectionStore,
        ai_settings: &AiSettings,
        use_agent: bool,
        runtime: Arc<tokio::runtime::Runtime>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        match request {
            ConnectionAction::ImportSelectedSsh => {
                return self.import_selected_settings_ssh_hosts(store, use_agent, i18n, cx);
            }
            ConnectionAction::ImportSsh(alias) => {
                return self.import_settings_ssh_host(alias, store, use_agent, i18n, cx);
            }
            ConnectionAction::PreviewImport => {
                if self.connection_import_source == ConnectionImportSource::AiSmartImport {
                    self.start_ai_smart_import(store, ai_settings, runtime, i18n, cx);
                } else {
                    self.preview_settings_connection_import(store, i18n, cx);
                }
            }
            ConnectionAction::ApplyImport => {
                return self.apply_settings_connection_import(store, i18n, cx);
            }
            ConnectionAction::CopyCsvAiPrompt => {
                let prompt = i18n.t("settings_view.connections.importers.csv_ai_prompt_body");
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt));
                self.set_connection_import_status(
                    Some(i18n.t("settings_view.connections.importers.csv_ai_prompt_copied")),
                    cx,
                );
            }
            ConnectionAction::CopyAiSmartImportPrompt => {
                let prompt = Self::format_external_ai_prompt(
                    i18n,
                    "settings_view.connections.importers.ai_external_prompt_json_body",
                    self.connection_import_ai_include_passwords,
                );
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt));
                self.set_connection_import_status(
                    Some(i18n.t("settings_view.connections.importers.ai_prompt_copied")),
                    cx,
                );
            }
            ConnectionAction::CopyAiLocalScriptPrompt => {
                let prompt = Self::format_external_ai_prompt(
                    i18n,
                    "settings_view.connections.importers.ai_external_prompt_script_body",
                    self.connection_import_ai_include_passwords,
                );
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt));
                self.set_connection_import_status(
                    Some(i18n.t("settings_view.connections.importers.ai_script_prompt_copied")),
                    cx,
                );
            }
            ConnectionAction::PasteAiClipboard => {
                self.paste_ai_import_clipboard(store, i18n, cx);
            }
            ConnectionAction::ChooseAiImportJsonFile => {
                self.choose_ai_import_json_file(store, i18n, cx);
            }
            ConnectionAction::CancelAiImport => {
                self.abort_connection_import_ai_task();
                self.set_connection_import_status(
                    Some(i18n.t("settings_view.connections.importers.ai_cancelled")),
                    cx,
                );
            }
            ConnectionAction::OpenKeyFile => self.open_managed_key_import_file_dialog(cx),
            ConnectionAction::OpenKeyPaste => self.open_managed_key_paste_dialog(cx),
            ConnectionAction::OpenKeyGenerate => self.open_managed_key_generate_dialog(cx),
            ConnectionAction::SetKeyGenerateAlgorithm(algorithm) => {
                self.set_managed_key_generate_algorithm(algorithm, cx);
            }
            ConnectionAction::CopyKeyPublic(name, public_key) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(public_key));
                let status = i18n
                    .t("settings_view.ssh_keys.public_key_copied")
                    .replace("{{name}}", &name);
                self.set_managed_key_status(status, cx);
            }
            ConnectionAction::OpenKeyRename(id, name) => {
                self.open_managed_key_rename_dialog(id, name, cx)
            }
            ConnectionAction::OpenKeyDelete(key) => {
                self.prepare_managed_key_delete(key, store, i18n, cx)
            }
            ConnectionAction::ImportKeyFile => {
                return self.import_managed_key_from_file(store, i18n, cx);
            }
            ConnectionAction::ImportKeyPaste => {
                return self.import_managed_key_from_paste(store, i18n, cx);
            }
            ConnectionAction::RenameKey => return self.rename_managed_key(store, i18n, cx),
            ConnectionAction::DeleteKey => return self.delete_managed_key(store, i18n, cx),
        }
        false
    }

    fn prepare_managed_key_delete(
        &mut self,
        key: ManagedSshKeyInfo,
        store: &ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        match store.managed_ssh_key_usage(&key.id) {
            Ok(usage) => {
                self.open_managed_key_delete_dialog(key, usage, cx);
            }
            Err(error) => self.set_managed_key_action_error(error, i18n, cx),
        }
    }

    fn import_managed_key_from_file(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(request) = self.take_managed_key_file_import_request() else {
            return false;
        };
        match store.create_managed_ssh_key_from_file(
            &request.path,
            request.name,
            request.passphrase,
        ) {
            Ok(info) => {
                let status = i18n
                    .t("settings_view.ssh_keys.import_success")
                    .replace("{{name}}", &info.name);
                self.finish_managed_key_action(status, true, cx);
                true
            }
            Err(error) => {
                self.set_managed_key_action_error(error, i18n, cx);
                false
            }
        }
    }

    fn import_managed_key_from_paste(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(request) = self.take_managed_key_paste_import_request() else {
            return false;
        };
        // The Entity moves the private key into this one-shot request without a plaintext clone.
        match store.create_managed_ssh_key_from_text(
            request.private_key,
            request.name,
            request.passphrase,
        ) {
            Ok(info) => {
                let status = i18n
                    .t("settings_view.ssh_keys.import_success")
                    .replace("{{name}}", &info.name);
                self.finish_managed_key_action(status, true, cx);
                true
            }
            Err(error) => {
                self.set_managed_key_action_error(error, i18n, cx);
                false
            }
        }
    }

    fn rename_managed_key(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((key_id, name)) = self.take_managed_key_rename_request() else {
            return false;
        };
        match store.rename_managed_ssh_key(&key_id, name) {
            Ok(info) => {
                let status = i18n
                    .t("settings_view.ssh_keys.rename_success")
                    .replace("{{name}}", &info.name);
                self.finish_managed_key_action(status, true, cx);
                true
            }
            Err(error) => {
                self.set_managed_key_action_error(error, i18n, cx);
                false
            }
        }
    }

    fn delete_managed_key(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key_id) = self.managed_key_delete_id() else {
            return false;
        };
        match store.delete_managed_ssh_key(&key_id, false) {
            Ok(result) => {
                let status = i18n
                    .t("settings_view.ssh_keys.delete_success")
                    .replace("{{count}}", &result.deleted.to_string());
                self.finish_managed_key_action(status, true, cx);
                true
            }
            Err(error) => {
                self.set_managed_key_action_error(error, i18n, cx);
                false
            }
        }
    }

    fn set_managed_key_action_error(
        &mut self,
        error: impl std::fmt::Display,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        let status = i18n
            .t("settings_view.ssh_keys.action_failed")
            .replace("{{error}}", &error.to_string());
        self.finish_managed_key_action(status, false, cx);
    }

    fn import_settings_ssh_host(
        &mut self,
        alias: String,
        store: &mut ConnectionStore,
        use_agent: bool,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let (completed, status) = match oxideterm_connections::import_ssh_config_alias_with_policy(
            store, &alias, use_agent,
        ) {
            Ok(true) => {
                let status = i18n
                    .t("settings_view.errors.import_success")
                    .replace("{{name}}", &alias);
                (true, status)
            }
            Ok(false) => (
                false,
                i18n.t_count(
                    "settings_view.connections.ssh_config.batch_import_skipped",
                    1,
                ),
            ),
            Err(error) => (
                false,
                i18n.t("settings_view.errors.import_failed")
                    .replace("{{error}}", &error.to_string()),
            ),
        };
        if completed {
            self.ssh_config_selected_hosts.remove(&alias);
        }
        self.connection_import_status = Some(status);
        cx.notify();

        completed
    }

    fn import_selected_settings_ssh_hosts(
        &mut self,
        store: &mut ConnectionStore,
        use_agent: bool,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let aliases = self.selected_ssh_config_hosts();
        let result = match oxideterm_connections::import_ssh_config_hosts(
            store,
            Some(&aliases),
            use_agent,
        ) {
            Ok(result) => result,
            Err(error) => {
                self.connection_import_status = Some(
                    i18n.t("settings_view.errors.import_failed")
                        .replace("{{error}}", &error.to_string()),
                );
                cx.notify();
                return false;
            }
        };
        let imported = result.imported.len();
        let skipped = result.skipped.len();
        let completed_aliases = result.imported.into_iter().chain(result.skipped);
        let errors = result
            .errors
            .into_iter()
            .map(|e| e.alias)
            .collect::<Vec<_>>();

        let mut parts = Vec::new();
        if imported > 0 {
            parts.push(i18n.t_count(
                "settings_view.connections.ssh_config.batch_import_success",
                imported as u64,
            ));
        }
        if skipped > 0 {
            parts.push(i18n.t_count(
                "settings_view.connections.ssh_config.batch_import_skipped",
                skipped as u64,
            ));
        }
        if !errors.is_empty() {
            parts.push(
                i18n.t("settings_view.errors.import_failed")
                    .replace("{{error}}", &errors.join(", ")),
            );
        }
        let status = (!parts.is_empty()).then(|| parts.join("; "));
        for alias in completed_aliases {
            self.ssh_config_selected_hosts.remove(&alias);
        }
        self.connection_import_status = status;
        cx.notify();
        imported > 0
    }

    fn collect_existing_import_names(store: &ConnectionStore) -> HashSet<String> {
        store
            .connections()
            .iter()
            .map(|conn| conn.name.clone())
            .chain(
                store
                    .remote_desktop_profiles()
                    .iter()
                    .map(|profile| profile.name.clone()),
            )
            .chain(
                store
                    .standalone_sftp_profiles()
                    .iter()
                    .map(|profile| profile.name.clone()),
            )
            .chain(
                store
                    .ftp_profiles()
                    .iter()
                    .map(|profile| profile.name.clone()),
            )
            .collect()
    }

    fn format_external_ai_prompt(
        i18n: &I18n,
        template_key: &str,
        include_passwords: bool,
    ) -> String {
        let legal_notice = i18n.t("settings_view.connections.importers.ai_legal_notice");
        let password_policy = i18n.t(if include_passwords {
            "settings_view.connections.importers.ai_prompt_password_local_only"
        } else {
            "settings_view.connections.importers.ai_prompt_password_omit"
        });
        i18n.t_with(
            template_key,
            &[
                ("legal_notice", &legal_notice),
                ("example", EXTERNAL_AI_JSON_EXAMPLE),
                ("password_policy", &password_policy),
                ("schema_doc_url", EXTERNAL_AI_SCHEMA_DOC_URL),
                ("parser_source_url", EXTERNAL_AI_PARSER_SOURCE_URL),
            ],
        )
    }

    fn paste_ai_import_clipboard(
        &mut self,
        store: &ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|text| !text.trim().is_empty())
        else {
            self.set_connection_import_status(
                Some(i18n.t("settings_view.connections.importers.ai_clipboard_empty")),
                cx,
            );
            return;
        };
        self.abort_connection_import_ai_task();
        let existing_names = Self::collect_existing_import_names(store);
        self.apply_external_ai_payload(Zeroizing::new(text), false, &existing_names, i18n, cx);
    }

    fn choose_ai_import_json_file(
        &mut self,
        store: &ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        enum ReadError {
            TooLarge,
            InvalidUtf8,
            Io,
        }

        const MAX_JSON_FILE_BYTES: usize = 32 * 1024 * 1024;
        self.abort_connection_import_ai_task();
        let generation = self.connection_import_ai_generation;
        let existing_names = Self::collect_existing_import_names(store);
        let prompt = i18n.t("settings_view.connections.importers.ai_choose_json_file");
        let selection = crate::entity::picker::pick_path(cx, prompt, false);
        let i18n = i18n.clone();
        self.connection_import_ai_task = Some(cx.spawn(async move |settings, cx| {
            let Some(path) = selection.await else {
                return;
            };
            let read_result = cx
                .background_executor()
                .spawn(async move {
                    let file = std::fs::File::open(&path).map_err(|_| ReadError::Io)?;
                    let mut bytes = Zeroizing::new(Vec::new());
                    file.take(MAX_JSON_FILE_BYTES as u64 + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|_| ReadError::Io)?;
                    if bytes.len() > MAX_JSON_FILE_BYTES {
                        return Err(ReadError::TooLarge);
                    }
                    let text = std::str::from_utf8(&bytes)
                        .map_err(|_| ReadError::InvalidUtf8)?
                        .to_owned();
                    Ok(Zeroizing::new(text))
                })
                .await;
            let _ = settings.update(cx, |settings, cx| {
                if settings.connection_import_ai_generation != generation {
                    return;
                }
                settings.connection_import_ai_task = None;
                match read_result {
                    Ok(text) => settings.apply_external_ai_payload(
                        text,
                        true,
                        &existing_names,
                        &i18n,
                        cx,
                    ),
                    Err(err) => {
                        settings.connection_import_preview = None;
                        settings.selected_connection_import_drafts.clear();
                        settings.connection_import_staged_passwords.clear();
                        settings.connection_import_ai_feedback = None;
                        let key = match err {
                            ReadError::TooLarge => {
                                "settings_view.connections.importers.ai_clipboard_error_too_large"
                            }
                            ReadError::InvalidUtf8 => {
                                "settings_view.connections.importers.ai_clipboard_error_malformed_json"
                            }
                            ReadError::Io => {
                                "settings_view.connections.importers.ai_json_file_read_failed"
                            }
                        };
                        settings.set_connection_import_status(Some(i18n.t(key)), cx);
                    }
                }
            });
        }));
    }

    fn apply_external_ai_payload(
        &mut self,
        text: Zeroizing<String>,
        from_file: bool,
        existing_names: &HashSet<String>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        match parse_clipboard_ai_import_detailed(
            &text,
            existing_names,
            self.connection_import_ai_include_passwords,
        ) {
            Ok(result) => {
                let ready = result.preview.drafts.len();
                let skipped = result.preview.errors.len();
                let omitted_passwords = result.omitted_passwords;
                let mut status = if ready == 0 && skipped > 0 {
                    i18n.t_count(
                        "settings_view.connections.importers.ai_clipboard_all_skipped",
                        skipped as u64,
                    )
                } else if skipped > 0 {
                    i18n.t_with(
                        "settings_view.connections.importers.ai_resolved_clipboard_partial",
                        &[
                            ("ready", &ready.to_string()),
                            ("skipped", &skipped.to_string()),
                        ],
                    )
                } else {
                    i18n.t("settings_view.connections.importers.ai_resolved_clipboard")
                };
                if omitted_passwords > 0 {
                    status.push_str(&i18n.t_count(
                        "settings_view.connections.importers.ai_omitted_passwords_suffix",
                        omitted_passwords as u64,
                    ));
                }
                self.apply_ai_smart_import_local_result(result, Some(status), cx);
            }
            Err(ClipboardAiImportError::NotConnectionDocument) if !from_file => {
                self.connection_import_preview = None;
                self.selected_connection_import_drafts.clear();
                self.connection_import_staged_passwords.clear();
                self.connection_import_ai_text = text;
                self.connection_import_ai_feedback = None;
                self.set_connection_import_status(
                    Some(i18n.t("settings_view.connections.importers.ai_clipboard_pasted")),
                    cx,
                );
            }
            Err(error) => {
                // Clear any previous preview so a failed external AI import can never
                // be mistaken for stale previously parsed connections.
                self.connection_import_preview = None;
                self.selected_connection_import_drafts.clear();
                self.connection_import_staged_passwords.clear();
                self.connection_import_ai_feedback = None;
                let key = match error {
                    ClipboardAiImportError::ExceedsSizeLimit => {
                        "settings_view.connections.importers.ai_clipboard_error_too_large"
                    }
                    ClipboardAiImportError::MalformedJson => {
                        "settings_view.connections.importers.ai_clipboard_error_malformed_json"
                    }
                    ClipboardAiImportError::MultipleJsonDocuments => {
                        "settings_view.connections.importers.ai_clipboard_error_multiple_json"
                    }
                    ClipboardAiImportError::InvalidRootShape
                    | ClipboardAiImportError::NotConnectionDocument => {
                        "settings_view.connections.importers.ai_clipboard_error_invalid_root"
                    }
                    ClipboardAiImportError::EmptyConnections => {
                        "settings_view.connections.importers.ai_clipboard_error_empty_connections"
                    }
                    ClipboardAiImportError::InvalidCsv => {
                        "settings_view.connections.importers.ai_clipboard_error_invalid_csv"
                    }
                };
                self.set_connection_import_status(Some(i18n.t(key)), cx);
            }
        }
    }

    fn start_ai_smart_import(
        &mut self,
        store: &ConnectionStore,
        ai_settings: &AiSettings,
        runtime: Arc<tokio::runtime::Runtime>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        let has_files = !self.connection_import_paths.is_empty();
        let has_text = !self.connection_import_ai_text.trim().is_empty();
        if !has_files && !has_text {
            self.set_connection_import_status(
                Some(i18n.t("settings_view.connections.importers.ai_input_required")),
                cx,
            );
            return;
        }

        self.abort_connection_import_ai_task();
        let generation = self.connection_import_ai_generation;
        let existing_names = Self::collect_existing_import_names(store);
        let input = AiImportInput {
            paths: self
                .connection_import_paths
                .iter()
                .map(PathBuf::from)
                .collect(),
            pasted_text: has_text
                .then(|| Zeroizing::new(self.connection_import_ai_text.as_str().to_string())),
            passphrase: (!self.connection_import_master_password.is_empty()).then(|| {
                Zeroizing::new(self.connection_import_master_password.as_str().to_string())
            }),
            include_passwords: self.connection_import_ai_include_passwords,
        };
        let docs = AiSmartImportDocInput {
            pasted_text: (!self.connection_import_ai_doc_text.trim().is_empty())
                .then(|| self.connection_import_ai_doc_text.clone()),
            file_paths: self
                .connection_import_ai_doc_paths
                .iter()
                .map(PathBuf::from)
                .collect(),
            doc_url: (!self.connection_import_ai_doc_url.trim().is_empty())
                .then(|| self.connection_import_ai_doc_url.trim().to_string()),
        };
        let allow_web_doc_lookup =
            self.connection_import_ai_allow_web_docs && web_doc_lookup_available(ai_settings);
        let request = AiSmartImportRequest {
            input,
            docs,
            allow_web_doc_lookup,
            existing_names,
        };

        let ai_settings = ai_settings.clone();
        let i18n = i18n.clone();
        let (stage_tx, mut stage_rx) = tokio::sync::mpsc::unbounded_channel();
        let worker = runtime.spawn(async move {
            run_ai_smart_import(request, &ai_settings, move |stage| {
                let _ = stage_tx.send(stage);
            })
            .await
        });

        self.connection_import_ai_abort = Some(worker.abort_handle());
        self.connection_import_ai_running = true;
        self.connection_import_ai_stage = Some(AiSmartImportStage::Inspecting);
        self.connection_import_ai_feedback = None;
        self.connection_import_status = None;
        self.connection_import_ai_task = Some(cx.spawn(async move |settings, cx| {
            // Keep the shared runtime alive until this Entity-owned worker completes.
            let _runtime_owner = runtime;
            while let Some(stage) = stage_rx.recv().await {
                let _ = settings.update(cx, |settings, cx| {
                    if settings.connection_import_ai_generation == generation {
                        settings.connection_import_ai_stage = Some(stage);
                        cx.notify();
                    }
                });
            }
            let outcome = worker.await;
            let _ = settings.update(cx, |settings, cx| {
                if settings.connection_import_ai_generation != generation {
                    return;
                }
                settings.connection_import_ai_task = None;
                settings.connection_import_ai_abort = None;
                settings.connection_import_ai_running = false;
                settings.connection_import_ai_stage = None;
                match outcome {
                    Ok(Ok(AiSmartImportOutcome::Preview(result))) => {
                        let status = ai_import_resolution_status(result.resolved_via, &i18n);
                        settings.apply_ai_smart_import_local_result(result, Some(status), cx);
                    }
                    Ok(Ok(AiSmartImportOutcome::NeedsPassword { file_name, note })) => {
                        settings.connection_import_preview = None;
                        settings.selected_connection_import_drafts.clear();
                        settings.connection_import_staged_passwords.clear();
                        settings.connection_import_ai_feedback =
                            Some(AiSmartImportFeedback::NeedsPassword { file_name, note });
                        settings.connection_import_status = None;
                        cx.notify();
                    }
                    Ok(Ok(AiSmartImportOutcome::UnknownFormat {
                        reason,
                        missing_details,
                        searched_web,
                    })) => {
                        settings.connection_import_preview = None;
                        settings.selected_connection_import_drafts.clear();
                        settings.connection_import_staged_passwords.clear();
                        settings.connection_import_ai_docs_expanded = true;
                        settings.connection_import_ai_feedback =
                            Some(AiSmartImportFeedback::UnknownFormat {
                                reason,
                                missing_details,
                                searched_web,
                            });
                        settings.connection_import_status = None;
                        cx.notify();
                    }
                    Ok(Err(error)) => {
                        let status = format_ai_smart_import_error(&error, &i18n);
                        settings.connection_import_status = Some(status);
                        cx.notify();
                    }
                    Err(_) => {
                        settings.connection_import_status =
                            Some(i18n.t("settings_view.connections.importers.ai_cancelled"));
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    fn preview_settings_connection_import(
        &mut self,
        store: &ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        let Some((source, paths)) = self.connection_import_preview_request() else {
            return;
        };
        let existing_names = Self::collect_existing_import_names(store);
        let master_password = self.connection_import_master_password();
        match preview_connection_import_with_password(
            source,
            &paths,
            &existing_names,
            master_password.as_ref(),
        ) {
            Ok(preview) => {
                self.apply_connection_import_preview(Ok(preview), cx);
            }
            Err(error) => {
                let status = i18n
                    .t("settings_view.connections.importers.preview_failed")
                    .replace("{{error}}", &error.to_string());
                self.apply_connection_import_preview(Err(status), cx);
            }
        }
    }

    fn apply_settings_connection_import(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.connection_import_source == ConnectionImportSource::AiSmartImport {
            return self.apply_ai_smart_import_drafts(store, i18n, cx);
        }
        let Some(request) = self.connection_import_apply_request() else {
            return false;
        };
        match apply_connection_import(store, request) {
            Ok(result) => {
                let status = format_import_apply_summary(&result, i18n);
                if result.imported > 0 {
                    // Wipe the master password draft once credentials have been stored.
                    self.clear_connection_import_master_password();
                }
                self.set_connection_import_status(Some(status), cx);
                self.preview_settings_connection_import(store, i18n, cx);
                result.imported > 0
            }
            Err(error) => {
                let status = i18n
                    .t("settings_view.connections.importers.apply_failed")
                    .replace("{{error}}", &error.to_string());
                self.set_connection_import_status(Some(status), cx);
                false
            }
        }
    }

    fn apply_ai_smart_import_drafts(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = self.connection_import_preview.as_ref() else {
            return false;
        };
        if self.selected_connection_import_drafts.is_empty() {
            return false;
        }
        let drafts = preview.drafts.clone();
        let selected_ids = self
            .selected_connection_import_drafts
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        let target_group = (!self.connection_import_target_group.trim().is_empty())
            .then(|| self.connection_import_target_group.trim().to_string());
        let staged = (!self.connection_import_staged_passwords.is_empty())
            .then_some(&self.connection_import_staged_passwords);
        match apply_imported_drafts(
            store,
            &drafts,
            &selected_ids,
            self.connection_import_duplicate_strategy,
            target_group.as_deref(),
            staged,
        ) {
            Ok(result) => {
                let status = format_import_apply_summary(&result, i18n);
                if result.imported > 0 {
                    // Wipe local passphrase and staged passwords once import succeeds.
                    self.clear_connection_import_master_password();
                    self.connection_import_staged_passwords.clear();
                }
                if let Some(preview) = self.connection_import_preview.as_mut() {
                    if result.imported > 0 {
                        for draft in &mut preview.drafts {
                            draft.has_password = false;
                        }
                    }
                    refresh_preview_duplicates(preview, store);
                    self.selected_connection_import_drafts = preview
                        .drafts
                        .iter()
                        .filter(|draft| draft.importable && !draft.duplicate)
                        .map(|draft| draft.id.clone())
                        .collect();
                }
                self.set_connection_import_status(Some(status), cx);
                result.imported > 0
            }
            Err(error) => {
                let status = i18n
                    .t("settings_view.connections.importers.apply_failed")
                    .replace("{{error}}", &error.to_string());
                self.set_connection_import_status(Some(status), cx);
                false
            }
        }
    }
}

fn format_import_apply_summary(
    result: &oxideterm_connections::ConnectionImportApplyResult,
    i18n: &I18n,
) -> String {
    let mut parts = Vec::new();
    if result.imported > 0 {
        parts.push(
            i18n.t("settings_view.connections.importers.imported_count")
                .replace("{{count}}", &result.imported.to_string()),
        );
    }
    if result.skipped > 0 {
        parts.push(
            i18n.t("settings_view.connections.importers.skipped_count")
                .replace("{{count}}", &result.skipped.to_string()),
        );
    }
    if result.renamed > 0 {
        parts.push(
            i18n.t("settings_view.connections.importers.renamed_count")
                .replace("{{count}}", &result.renamed.to_string()),
        );
    }
    if !result.errors.is_empty() {
        parts.push(i18n.t_count(
            "settings_view.connections.importers.error_count",
            result.errors.len() as u64,
        ));
    }
    if parts.is_empty() {
        i18n.t("settings_view.connections.importers.no_changes")
    } else {
        parts.join(" · ")
    }
}

fn ai_import_resolution_status(mode: AiImportResolutionMode, i18n: &I18n) -> String {
    let key = match mode {
        AiImportResolutionMode::LocalFastPath => {
            "settings_view.connections.importers.ai_resolved_local"
        }
        AiImportResolutionMode::LocalDecryptedAndMapped => {
            "settings_view.connections.importers.ai_resolved_decrypted"
        }
        AiImportResolutionMode::AiMapped => {
            "settings_view.connections.importers.ai_resolved_mapped"
        }
        AiImportResolutionMode::AiDirectText => {
            "settings_view.connections.importers.ai_resolved_text"
        }
        AiImportResolutionMode::ClipboardJson => {
            "settings_view.connections.importers.ai_resolved_clipboard"
        }
    };
    i18n.t(key)
}

fn format_ai_smart_import_error(error: &AiSmartImportError, i18n: &I18n) -> String {
    match error {
        AiSmartImportError::NoAiProviderConfigured => {
            i18n.t("settings_view.connections.importers.ai_error_no_provider")
        }
        AiSmartImportError::InvalidDocUrl => {
            i18n.t("settings_view.connections.importers.ai_error_invalid_doc_url")
        }
        AiSmartImportError::DecryptionFailed(message) => i18n
            .t("settings_view.connections.importers.ai_error_decrypt_failed")
            .replace("{{error}}", message),
        other => i18n
            .t("settings_view.connections.importers.preview_failed")
            .replace("{{error}}", &other.to_string()),
    }
}
