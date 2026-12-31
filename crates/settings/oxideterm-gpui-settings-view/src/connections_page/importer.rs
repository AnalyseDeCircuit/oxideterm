use super::*;
use crate::entity::{AiSmartImportFeedback, ConnectionImportSnapshot};
use oxideterm_ai::{AiSmartImportStage, web_doc_lookup_available};
use oxideterm_gpui_ui::{
    SegmentedControlOptions, segmented_control, segmented_control::sunken_segmented_item,
};

impl ConnectionPage<'_> {
    pub fn connection_importers_section(&self, cx: &App) -> AnyElement {
        let mut importer = self.state.read(cx).connection_import_snapshot();
        let is_ai = importer.source == ConnectionImportSource::AiSmartImport;
        let last_client_source = importer.last_client_source;
        let mode_switcher = self.connection_import_mode_switcher(is_ai, last_client_source);
        let mut rows = Vec::new();

        if is_ai {
            rows.push(self.ai_import_workflow(&importer, cx));
        } else {
            rows.push(self.connection_import_input_row(&importer, cx));
        }

        if let Some(preview) = importer.preview.take() {
            if importer.source == ConnectionImportSource::XTerminal && !preview.errors.is_empty() {
                rows.push(self.connection_status_row(self.i18n.t_count(
                    "settings_view.connections.importers.xterminal_skipped",
                    preview.errors.len() as u64,
                )));
            }
            let matched_key = match importer.source {
                ConnectionImportSource::MobaXterm => {
                    Some("settings_view.connections.importers.mobaxterm_passwords_matched")
                }
                ConnectionImportSource::WindTerm => {
                    Some("settings_view.connections.importers.windterm_passwords_matched")
                }
                _ => None,
            };
            if let Some(key) = matched_key {
                if preview.saved_passwords_matched > 0 {
                    rows.push(
                        self.connection_status_row(
                            self.i18n
                                .t_count(key, preview.saved_passwords_matched as u64),
                        ),
                    );
                }
                for notice in &preview.notices {
                    if let Some(key) = connection_import_notice_key(notice) {
                        rows.push(self.connection_status_row(self.i18n.t(key)));
                    }
                }
            }
            if is_ai && importer.staged_password_count > 0 {
                rows.push(self.connection_status_row(self.i18n.t_count(
                    "settings_view.connections.importers.ai_staged_passwords",
                    importer.staged_password_count as u64,
                )));
            }
            if is_ai && !preview.errors.is_empty() {
                rows.push(self.ai_import_skipped_callout(&preview.errors));
            }
            rows.push(self.connection_import_preview_toolbar(
                &preview,
                &importer.selected_draft_ids,
                importer.duplicate_strategy,
                cx,
            ));
            rows.push(self.connection_import_preview_list(
                preview,
                &importer.selected_draft_ids,
                cx,
            ));
        }
        if let Some(status) = importer.status {
            rows.push(self.connection_status_row(status));
        }
        if is_ai {
            rows.push(self.ai_import_legal_footer());
        }

        self.settings_card_with_header(
            "settings_view.connections.importers.title",
            match importer.source {
                ConnectionImportSource::AiSmartImport => {
                    "settings_view.connections.importers.ai_hint"
                }
                ConnectionImportSource::XTerminal => {
                    "settings_view.connections.importers.xterminal_hint"
                }
                ConnectionImportSource::MobaXterm => {
                    "settings_view.connections.importers.mobaxterm_hint"
                }
                ConnectionImportSource::WindTerm => {
                    "settings_view.connections.importers.windterm_hint"
                }
                ConnectionImportSource::Csv => "settings_view.connections.importers.csv_hint",
                _ => "settings_view.connections.importers.description",
            },
            None,
            Some(mode_switcher),
            rows,
        )
    }

    fn connection_import_mode_switcher(
        &self,
        is_ai: bool,
        last_client_source: ConnectionImportSource,
    ) -> AnyElement {
        let active_index = usize::from(is_ai);
        let client_item = sunken_segmented_item(
            self.tokens,
            self.i18n
                .t("settings_view.connections.importers.mode_client"),
            !is_ai,
        )
        .on_mouse_down(
            MouseButton::Left,
            self.select(move |state, cx| {
                if state.connection_import_source() == ConnectionImportSource::AiSmartImport {
                    state.set_connection_import_source(last_client_source, cx);
                }
            }),
        )
        .into_any_element();

        let ai_item = sunken_segmented_item(
            self.tokens,
            self.i18n
                .t("settings_view.connections.importers.sources.ai_smart_import"),
            is_ai,
        )
        .on_mouse_down(
            MouseButton::Left,
            self.select(move |state, cx| {
                state.set_connection_import_source(ConnectionImportSource::AiSmartImport, cx);
            }),
        )
        .into_any_element();

        div()
            .flex_none()
            .child(segmented_control(
                self.tokens,
                "connection-import-mode-switcher",
                SegmentedControlOptions::new(active_index, active_index, 2).sunken(),
                vec![client_item, ai_item],
            ))
            .into_any_element()
    }

    fn connection_import_input_row(
        &self,
        importer: &ConnectionImportSnapshot,
        cx: &App,
    ) -> AnyElement {
        let source = importer.source;
        let paths = &importer.paths;
        let password_placeholder = match source {
            ConnectionImportSource::MobaXterm => {
                Some("settings_view.connections.importers.mobaxterm_master_password")
            }
            ConnectionImportSource::WindTerm => {
                Some("settings_view.connections.importers.windterm_master_password")
            }
            _ => None,
        };
        let can_preview = if source == ConnectionImportSource::AiSmartImport {
            !paths.is_empty() || importer.ai_has_pasted_text
        } else {
            !paths.is_empty()
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(px(16.0))
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .flex_1()
                    .flex_basis(px(CONNECTION_IMPORT_SOURCE_BASIS))
                    .child(self.connection_import_source_picker(source, cx)),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .flex_1()
                    .flex_basis(px(CONNECTION_IMPORT_PATH_BASIS))
                    .grid()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t("settings_view.connections.importers.paths")),
                    )
                    .child(self.connection_import_path_toolbar(source, can_preview, cx))
                    .when_some(password_placeholder, |column, key| {
                        column.child(self.field(
                            SettingsInput::ConnectionImportMasterPassword,
                            "",
                            self.i18n.t(key),
                            None,
                            TextInputContentAlign::Start,
                            true,
                            cx,
                        ))
                    })
                    .child(self.connection_import_path_summary(
                        paths,
                        source == ConnectionImportSource::AiSmartImport,
                    )),
            )
            .into_any_element()
    }

    fn connection_import_source_picker(
        &self,
        source: ConnectionImportSource,
        cx: &App,
    ) -> AnyElement {
        let selected_label = connection_import_source_label(source, &self.i18n);
        div()
            .w_full()
            .min_w_0()
            .grid()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.i18n.t("settings_view.connections.importers.source")),
            )
            .child(self.settings_select_control(
                SettingsSelect::ConnectionImportSource,
                selected_label,
                false,
                None,
                cx,
            ))
            .into_any_element()
    }

    fn connection_import_path_toolbar(
        &self,
        source: ConnectionImportSource,
        can_preview: bool,
        _cx: &App,
    ) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(8.0))
            .when(connection_import_supports_files(source), |row| {
                row.child(self.connection_import_pick_files_button(_cx))
            })
            .when(connection_import_supports_directory(source), |row| {
                row.child(self.connection_import_pick_directory_button(_cx))
            })
            .when(source == ConnectionImportSource::Csv, |row| {
                row.child(self.connection_import_copy_ai_prompt_button(_cx))
            })
            .child(self.connection_import_preview_button(false, can_preview, _cx))
            .into_any_element()
    }

    fn connection_import_pick_files_button(&self, _cx: &App) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.choose_files"),
            Some(render_icon(
                "lucide/folder-input.svg",
                16.0,
                rgb(self.tokens.ui.text),
            )),
            self.connection_import_secondary_button_options(false),
            self.press(ConnectionRequest::PickImport(false)),
        )
        .into_any_element()
    }

    fn connection_import_pick_directory_button(&self, _cx: &App) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.choose_directory"),
            Some(render_icon(
                "lucide/folder-open.svg",
                16.0,
                rgb(self.tokens.ui.text),
            )),
            self.connection_import_secondary_button_options(false),
            self.press(ConnectionRequest::PickImport(true)),
        )
        .into_any_element()
    }

    fn connection_import_copy_ai_prompt_button(&self, _cx: &App) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.copy_csv_ai_prompt"),
            Some(render_icon(
                "lucide/sparkles.svg",
                16.0,
                rgb(self.tokens.ui.text),
            )),
            self.connection_import_secondary_button_options(false),
            self.press(ConnectionRequest::Local(ConnectionAction::CopyCsvAiPrompt)),
        )
        .into_any_element()
    }

    fn connection_import_preview_button(
        &self,
        is_ai: bool,
        can_preview: bool,
        _cx: &App,
    ) -> AnyElement {
        let label = self.i18n.t(if is_ai {
            "settings_view.connections.importers.ai_analyze_preview"
        } else {
            "settings_view.connections.importers.preview"
        });
        let icon = if is_ai {
            "lucide/sparkles.svg"
        } else {
            "lucide/refresh-cw.svg"
        };
        self.workspace_toolbar_action_button(
            label,
            Some(render_icon(
                icon,
                16.0,
                rgb(if can_preview {
                    self.tokens.ui.bg
                } else {
                    self.tokens.ui.text_muted
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Default,
                    radius: ButtonRadius::Md,
                    disabled: !can_preview,
                },
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(ConnectionAction::PreviewImport)),
        )
        .into_any_element()
    }

    fn ai_import_workflow(&self, importer: &ConnectionImportSnapshot, cx: &App) -> AnyElement {
        let can_preview = !importer.paths.is_empty() || importer.ai_has_pasted_text;
        let needs_password_inline = matches!(
            importer.ai_feedback,
            Some(AiSmartImportFeedback::NeedsPassword { .. })
        ) && !importer.ai_running;
        let builtin_ai_ready =
            self.settings.ai.enabled
                && self.settings.ai.providers.iter().any(|provider| {
                    provider.get("enabled").and_then(|v| v.as_bool()) == Some(true)
                });
        let external_expanded = importer.ai_external_expanded.unwrap_or(!builtin_ai_ready);

        let state = self.state.read(cx);
        let pasted_value = state
            .settings_entity_input_value(SettingsInput::ConnectionImportAiText)
            .unwrap_or_default();
        let pasted_frame = self
            .ime
            .frame(SettingsInput::ConnectionImportAiText, pasted_value, cx);
        let pasted_scroll = (self.scroll)(&format!("multiline-input-{}", pasted_frame.anchor_id.0));
        let pasted_field = crate::components::settings_multiline_patterns_field(
            self.tokens,
            pasted_frame,
            &self
                .i18n
                .t("settings_view.connections.importers.ai_paste_placeholder"),
            &pasted_scroll,
            self.controls.dispatch.clone(),
        );

        let input_surface = div()
            .w_full()
            .min_w_0()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
            .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x26))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        self.workspace_toolbar_action_button(
                            self.i18n
                                .t("settings_view.connections.importers.choose_files"),
                            Some(render_icon(
                                "lucide/folder-input.svg",
                                14.0,
                                rgb(self.tokens.ui.text),
                            )),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    radius: ButtonRadius::Md,
                                    disabled: importer.ai_running,
                                },
                                icon_gap: Some(6.0),
                                ..ToolbarButtonOptions::default()
                            },
                            self.press(ConnectionRequest::PickImport(false)),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(120.0))
                            .child(self.connection_import_path_summary(&importer.paths, true)),
                    ),
            )
            .child(pasted_field);

        let advanced_chevron = if importer.ai_docs_expanded {
            "lucide/chevron-down.svg"
        } else {
            "lucide/chevron-right.svg"
        };
        let advanced_toggle = div()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .flex()
            .items_center()
            .gap(px(5.0))
            .cursor_pointer()
            .hover(|style| style.bg(rgba((self.tokens.ui.bg_hover << 8) | 0x80)))
            .on_mouse_down(
                MouseButton::Left,
                self.select(|state, cx| state.toggle_ai_import_docs_expanded(cx)),
            )
            .child(render_icon(
                advanced_chevron,
                13.0,
                rgb(self.tokens.ui.text_muted),
            ))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(
                        self.i18n
                            .t("settings_view.connections.importers.ai_advanced_options"),
                    ),
            )
            .when(importer.ai_has_doc_input, |row| {
                row.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(rgba((self.tokens.ui.accent << 8) | 0x20))
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(self.tokens.ui.accent))
                        .child(
                            self.i18n
                                .t("settings_view.connections.importers.ai_docs_attached"),
                        ),
                )
            });

        let action_bar = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        self.ai_import_option_switch(
                            "ai-import-include-passwords",
                            self.i18n
                                .t("settings_view.connections.importers.ai_include_passwords"),
                            importer.ai_include_passwords,
                            false,
                            self.select(|state, cx| state.toggle_ai_import_include_passwords(cx)),
                        ),
                    )
                    .child(advanced_toggle),
            )
            .child(if importer.ai_running {
                self.ai_import_cancel_button()
            } else {
                self.connection_import_preview_button(true, can_preview, cx)
            });

        let mut stack = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(input_surface)
            .child(action_bar);

        if importer.ai_running {
            if let Some(stage) = importer.ai_stage {
                stack = stack.child(self.ai_import_stage_callout(stage));
            }
        } else if let Some(feedback) = importer.ai_feedback.as_ref() {
            stack = stack.child(self.ai_import_feedback_callout(feedback, cx));
        }

        if importer.ai_docs_expanded {
            stack =
                stack.child(self.ai_import_advanced_panel(importer, !needs_password_inline, cx));
        }

        stack = stack.child(self.ai_import_external_panel(external_expanded, importer.ai_running));

        stack.into_any_element()
    }

    fn ai_import_paste_clipboard_button(&self, disabled: bool) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.ai_from_clipboard"),
            Some(render_icon(
                "lucide/file-json.svg",
                14.0,
                rgb(if disabled {
                    self.tokens.ui.text_muted
                } else {
                    self.tokens.ui.text
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                icon_gap: Some(6.0),
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(ConnectionAction::PasteAiClipboard)),
        )
        .into_any_element()
    }

    fn ai_import_choose_json_file_button(&self, disabled: bool) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.ai_choose_json_file"),
            Some(render_icon(
                "lucide/folder-open.svg",
                14.0,
                rgb(if disabled {
                    self.tokens.ui.text_muted
                } else {
                    self.tokens.ui.text
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                icon_gap: Some(6.0),
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(
                ConnectionAction::ChooseAiImportJsonFile,
            )),
        )
        .into_any_element()
    }

    fn ai_import_copy_prompt_button(&self) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.ai_copy_prompt"),
            Some(render_icon(
                "lucide/copy.svg",
                14.0,
                rgb(self.tokens.ui.text),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                icon_gap: Some(6.0),
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(
                ConnectionAction::CopyAiSmartImportPrompt,
            )),
        )
        .into_any_element()
    }

    fn ai_import_copy_script_prompt_button(&self) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n
                .t("settings_view.connections.importers.ai_copy_script_prompt"),
            Some(render_icon(
                "lucide/terminal.svg",
                14.0,
                rgb(self.tokens.ui.text),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                icon_gap: Some(6.0),
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(
                ConnectionAction::CopyAiLocalScriptPrompt,
            )),
        )
        .into_any_element()
    }

    fn ai_import_skipped_callout(
        &self,
        errors: &[oxideterm_connections::ConnectionImportErrorInfo],
    ) -> AnyElement {
        let mut details = div().flex().flex_col().gap(px(4.0)).child(
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(self.tokens.ui.text))
                .child(self.i18n.t_count(
                    "settings_view.connections.importers.ai_skipped_entries",
                    errors.len() as u64,
                )),
        );
        for err in errors.iter().take(5) {
            details = details.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(format!("• {}", err.message)),
            );
        }
        if errors.len() > 5 {
            details = details.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t_with(
                        "settings_view.connections.importers.ai_skipped_more",
                        &[("count", &(errors.len() - 5).to_string())],
                    )),
            );
        }
        self.settings_callout(
            SettingsCalloutTone::Warning,
            Some("lucide/alert-triangle.svg"),
            details.into_any_element(),
        )
    }

    fn ai_import_cancel_button(&self) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n.t("settings_view.connections.importers.ai_cancel"),
            Some(render_icon("lucide/x.svg", 16.0, rgb(self.tokens.ui.text))),
            self.connection_import_secondary_button_options(false),
            self.press(ConnectionRequest::Local(ConnectionAction::CancelAiImport)),
        )
        .into_any_element()
    }

    fn ai_import_legal_footer(&self) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .pt(px(2.0))
            .child(render_icon(
                "lucide/shield.svg",
                12.0,
                rgb(self.tokens.ui.text_muted),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(
                        self.i18n
                            .t("settings_view.connections.importers.ai_legal_notice"),
                    ),
            )
            .into_any_element()
    }

    fn ai_import_option_switch(
        &self,
        id: &'static str,
        label: String,
        checked: bool,
        disabled: bool,
        on_toggle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .opacity(if disabled { 0.55 } else { 1.0 })
            .child(
                switch(&self.tokens, id, String::new(), checked).when(!disabled, |control| {
                    control
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, on_toggle)
                }),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(label),
            )
            .into_any_element()
    }

    fn ai_import_advanced_panel(
        &self,
        importer: &ConnectionImportSnapshot,
        show_passphrase_field: bool,
        cx: &App,
    ) -> AnyElement {
        let web_available = web_doc_lookup_available(&self.settings.ai);
        let allow_web_docs = web_available && importer.ai_allow_web_docs;
        let state = self.state.read(cx);
        let doc_text_value = state
            .settings_entity_input_value(SettingsInput::ConnectionImportAiDocText)
            .unwrap_or_default();
        let doc_text_frame =
            self.ime
                .frame(SettingsInput::ConnectionImportAiDocText, doc_text_value, cx);
        let doc_text_scroll =
            (self.scroll)(&format!("multiline-input-{}", doc_text_frame.anchor_id.0));
        let doc_text_field = crate::components::settings_multiline_patterns_field(
            self.tokens,
            doc_text_frame,
            &self
                .i18n
                .t("settings_view.connections.importers.ai_doc_text_placeholder"),
            &doc_text_scroll,
            self.controls.dispatch.clone(),
        );
        let doc_summary = if importer.ai_doc_paths.is_empty() {
            None
        } else {
            Some(importer.ai_doc_paths.join(" · "))
        };

        div()
            .w_full()
            .min_w_0()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
            .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x26))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.ai_import_option_switch(
                "ai-import-allow-web-docs",
                if web_available {
                    self.i18n
                        .t("settings_view.connections.importers.ai_allow_web_docs")
                } else {
                    self.i18n
                        .t("settings_view.connections.importers.ai_allow_web_docs_unavailable")
                },
                allow_web_docs,
                !web_available,
                self.select(|state, cx| state.toggle_ai_import_allow_web_docs(cx)),
            ))
            .when(show_passphrase_field, |panel| {
                panel.child(
                    self.field(
                        SettingsInput::ConnectionImportMasterPassword,
                        "",
                        self.i18n
                            .t("settings_view.connections.importers.ai_passphrase_placeholder"),
                        None,
                        TextInputContentAlign::Start,
                        true,
                        cx,
                    ),
                )
            })
            .child(self.card_separator())
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text_secondary))
                            .child(
                                self.i18n
                                    .t("settings_view.connections.importers.ai_docs_toggle"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                self.workspace_toolbar_action_button(
                                    self.i18n.t(
                                        "settings_view.connections.importers.ai_choose_doc_files",
                                    ),
                                    Some(render_icon(
                                        "lucide/file-text.svg",
                                        14.0,
                                        rgb(self.tokens.ui.text),
                                    )),
                                    ToolbarButtonOptions {
                                        button: ButtonOptions {
                                            variant: ButtonVariant::Outline,
                                            size: ButtonSize::Sm,
                                            radius: ButtonRadius::Md,
                                            disabled: false,
                                        },
                                        icon_gap: Some(6.0),
                                        ..ToolbarButtonOptions::default()
                                    },
                                    self.press(ConnectionRequest::PickAiImportDocs),
                                ),
                            )
                            .when(importer.ai_has_doc_input, |row| {
                                row.child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .text_color(rgb(self.tokens.ui.accent))
                                        .cursor_pointer()
                                        .hover(|style| {
                                            style.text_color(rgb(self.tokens.ui.accent_hover))
                                        })
                                        .child(
                                            self.i18n.t(
                                                "settings_view.connections.importers.ai_clear_docs",
                                            ),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            self.select(|state, cx| state.clear_ai_import_docs(cx)),
                                        ),
                                )
                            }),
                    ),
            )
            .when_some(doc_summary, |panel, summary| {
                panel.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(summary),
                )
            })
            .child(
                self.field(
                    SettingsInput::ConnectionImportAiDocUrl,
                    "",
                    self.i18n
                        .t("settings_view.connections.importers.ai_doc_url_placeholder"),
                    None,
                    TextInputContentAlign::Start,
                    false,
                    cx,
                ),
            )
            .child(doc_text_field)
            .into_any_element()
    }

    fn ai_import_external_panel(&self, expanded: bool, ai_running: bool) -> AnyElement {
        let chevron = if expanded {
            "lucide/chevron-down.svg"
        } else {
            "lucide/chevron-right.svg"
        };
        let header = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                self.select(move |state, cx| {
                    state.toggle_ai_import_external_expanded(expanded, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(render_icon(chevron, 13.0, rgb(self.tokens.ui.text_muted)))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text_secondary))
                            .child(self.i18n.t(
                                "settings_view.connections.importers.ai_external_workflow_toggle",
                            )),
                    ),
            );

        let mut panel = div()
            .w_full()
            .min_w_0()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
            .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x1a))
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(header);

        if expanded {
            panel = panel
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(
                            self.i18n
                                .t("settings_view.connections.importers.ai_external_workflow_hint"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(self.ai_import_copy_prompt_button())
                        .child(self.ai_import_copy_script_prompt_button())
                        .child(render_icon(
                            "lucide/arrow-right.svg",
                            13.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(self.ai_import_paste_clipboard_button(ai_running))
                        .child(self.ai_import_choose_json_file_button(ai_running)),
                );
        }

        panel.into_any_element()
    }

    fn ai_import_stage_callout(&self, stage: AiSmartImportStage) -> AnyElement {
        let key = match stage {
            AiSmartImportStage::Inspecting => {
                "settings_view.connections.importers.ai_stage_inspecting"
            }
            AiSmartImportStage::FetchingDocs => {
                "settings_view.connections.importers.ai_stage_fetching_docs"
            }
            AiSmartImportStage::SearchingPublicDocs => {
                "settings_view.connections.importers.ai_stage_searching_docs"
            }
            AiSmartImportStage::AnalyzingStructure => {
                "settings_view.connections.importers.ai_stage_analyzing"
            }
            AiSmartImportStage::DecryptingLocally => {
                "settings_view.connections.importers.ai_stage_decrypting"
            }
            AiSmartImportStage::MappingLocally => {
                "settings_view.connections.importers.ai_stage_mapping"
            }
        };
        self.settings_callout(
            SettingsCalloutTone::Info,
            Some("lucide/sparkles.svg"),
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text))
                .child(self.i18n.t(key))
                .into_any_element(),
        )
    }

    fn ai_import_feedback_callout(&self, feedback: &AiSmartImportFeedback, cx: &App) -> AnyElement {
        match feedback {
            AiSmartImportFeedback::NeedsPassword { file_name, note } => {
                let mut body = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t_with(
                                "settings_view.connections.importers.ai_needs_password",
                                &[("file", file_name)],
                            )),
                    );
                if let Some(note) = note.as_deref().filter(|s| !s.trim().is_empty()) {
                    body = body.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(note.to_string()),
                    );
                }
                body = body.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w(px(200.0)).child(
                            self.field(
                                SettingsInput::ConnectionImportMasterPassword,
                                "",
                                self.i18n.t(
                                    "settings_view.connections.importers.ai_passphrase_placeholder",
                                ),
                                None,
                                TextInputContentAlign::Start,
                                true,
                                cx,
                            ),
                        ))
                        .child(
                            self.workspace_toolbar_action_button(
                                self.i18n
                                    .t("settings_view.connections.importers.ai_decrypt_continue"),
                                Some(render_icon(
                                    "lucide/key-round.svg",
                                    14.0,
                                    rgb(self.tokens.ui.bg),
                                )),
                                ToolbarButtonOptions {
                                    button: ButtonOptions {
                                        variant: ButtonVariant::Default,
                                        size: ButtonSize::Sm,
                                        radius: ButtonRadius::Md,
                                        disabled: false,
                                    },
                                    icon_gap: Some(6.0),
                                    ..ToolbarButtonOptions::default()
                                },
                                self.press(ConnectionRequest::Local(
                                    ConnectionAction::PreviewImport,
                                )),
                            ),
                        ),
                );
                self.settings_callout(
                    SettingsCalloutTone::Warning,
                    Some("lucide/lock.svg"),
                    body.into_any_element(),
                )
            }
            AiSmartImportFeedback::UnknownFormat {
                reason,
                missing_details,
                searched_web,
            } => {
                let title_key = if *searched_web {
                    "settings_view.connections.importers.ai_unknown_format_searched"
                } else {
                    "settings_view.connections.importers.ai_unknown_format_title"
                };
                let mut body = div().flex().flex_col().gap(px(4.0)).child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(self.i18n.t(title_key)),
                );
                if !reason.trim().is_empty() {
                    body = body.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(reason.clone()),
                    );
                }
                if !missing_details.is_empty() {
                    body = body.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(missing_details.join(" · ")),
                    );
                }
                body = body.child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(
                            self.i18n
                                .t("settings_view.connections.importers.ai_unknown_format_hint"),
                        ),
                );
                self.settings_callout(
                    SettingsCalloutTone::Warning,
                    Some("lucide/alert-triangle.svg"),
                    body.into_any_element(),
                )
            }
        }
    }

    pub(super) fn connection_import_secondary_button_options(
        &self,
        disabled: bool,
    ) -> ToolbarButtonOptions {
        ToolbarButtonOptions {
            button: ButtonOptions {
                variant: ButtonVariant::Outline,
                size: ButtonSize::Default,
                radius: ButtonRadius::Md,
                disabled,
            },
            background: Some(self.settings_panel_background(self.tokens.ui.bg_panel)),
            border: Some(rgb(self.tokens.ui.border)),
            text_color: Some(rgb(self.tokens.ui.text)),
            hover_background: Some(rgb(self.tokens.ui.bg_hover)),
            height: Some(36.0),
            padding_x: Some(12.0),
            font_size: Some(self.tokens.metrics.ui_text_sm),
            ..ToolbarButtonOptions::default()
        }
    }

    fn connection_import_path_summary(&self, paths: &[String], allow_clear: bool) -> AnyElement {
        let summary = if paths.is_empty() {
            self.i18n.t("settings_view.connections.importers.no_paths")
        } else {
            paths.join(" · ")
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(summary),
            )
            .when(allow_clear && !paths.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.accent))
                        .cursor_pointer()
                        .hover(|style| style.text_color(rgb(self.tokens.ui.accent_hover)))
                        .child(
                            self.i18n
                                .t("settings_view.connections.importers.ai_clear_files"),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            self.select(|state, cx| state.clear_ai_import_paths(cx)),
                        ),
                )
            })
            .into_any_element()
    }

    fn connection_import_preview_toolbar(
        &self,
        preview: &ConnectionImportPreview,
        selected_draft_ids: &HashSet<String>,
        duplicate_strategy: ConnectionImportDuplicateStrategy,
        cx: &App,
    ) -> AnyElement {
        let importable = preview
            .drafts
            .iter()
            .filter(|draft| draft.importable)
            .count();
        let all_selected = importable > 0
            && preview
                .drafts
                .iter()
                .filter(|draft| draft.importable)
                .all(|draft| selected_draft_ids.contains(&draft.id));
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(self.connection_import_toggle_all_button(all_selected, importable, cx))
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .flex_1()
                    .flex_basis(px(CONNECTION_IMPORT_PREVIEW_ACTIONS_BASIS))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(self.connection_import_duplicate_strategy_picker(duplicate_strategy, cx))
                    .child(
                        self.settings_text_input_control(
                            SettingsInput::ConnectionImportTargetGroup,
                            String::new(),
                            self.i18n
                                .t("settings_view.connections.importers.target_group"),
                            192.0,
                            cx,
                        )
                        .into_any_element(),
                    )
                    .child(self.connection_import_apply_button(selected_draft_ids.len(), cx)),
            )
            .into_any_element()
    }

    fn connection_import_toggle_all_button(
        &self,
        all_selected: bool,
        importable_count: usize,
        _cx: &App,
    ) -> AnyElement {
        let disabled = importable_count == 0;
        let label = if all_selected {
            self.i18n
                .t("settings_view.connections.importers.deselect_all")
        } else {
            self.i18n
                .t("settings_view.connections.importers.select_all")
        };
        div()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.accent))
            .opacity(if disabled { 0.45 } else { 1.0 })
            .cursor_pointer()
            .hover(|style| style.text_color(rgb(self.tokens.ui.accent_hover)))
            .child(label)
            .when(!disabled, |button| {
                button.on_mouse_down(
                    MouseButton::Left,
                    self.select(move |state, cx| {
                        state.toggle_all_connection_import_drafts(all_selected, cx)
                    }),
                )
            })
            .into_any_element()
    }

    fn connection_import_duplicate_strategy_picker(
        &self,
        strategy: ConnectionImportDuplicateStrategy,
        _cx: &App,
    ) -> AnyElement {
        let selected_label = connection_import_duplicate_strategy_label(strategy, &self.i18n);
        // Tauri renders duplicate strategy as a compact SelectTrigger (w-36 h-8)
        // in the import preview toolbar, not as adjacent action buttons.
        {
            let select = SettingsSelect::ConnectionImportDuplicateStrategy;
            let trigger = self
                .select_trigger(
                    selected_label,
                    false,
                    false,
                    self.open_select == Some(select),
                    self.select_origin,
                )
                .h(px(32.0))
                .text_size(px(self.tokens.metrics.ui_text_xs));
            self.select_control(
                select,
                false,
                Some(144.0),
                trigger,
                self.controls.dispatch.clone(),
            )
        }
    }

    fn connection_import_apply_button(&self, selected_count: usize, _cx: &App) -> AnyElement {
        let label = self
            .i18n
            .t("settings_view.connections.importers.import_selected")
            .replace("{{count}}", &selected_count.to_string());
        self.workspace_toolbar_action_button(
            label,
            Some(render_icon(
                "lucide/upload.svg",
                16.0,
                rgb(if selected_count == 0 {
                    self.tokens.ui.text_muted
                } else {
                    self.tokens.ui.bg
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: selected_count == 0,
                },
                height: Some(32.0),
                padding_x: Some(10.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(ConnectionAction::ApplyImport)),
        )
        .into_any_element()
    }

    fn connection_import_preview_list(
        &self,
        preview: ConnectionImportPreview,
        selected_draft_ids: &HashSet<String>,
        cx: &App,
    ) -> AnyElement {
        if preview.drafts.is_empty() {
            return div()
                .w_full()
                .h(px(288.0))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgb(self.tokens.ui.border))
                .bg(self.settings_panel_background(self.tokens.ui.bg_panel))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("settings_view.connections.importers.no_drafts"))
                .into_any_element();
        }

        let rows = preview
            .drafts
            .into_iter()
            .map(|draft| {
                let selected = selected_draft_ids.contains(&draft.id);
                self.connection_import_preview_row(draft, selected, cx)
            })
            .collect();
        div()
            .id("settings-connection-import-scroll")
            .w_full()
            .h(px(288.0))
            .overflow_y_scroll()
            .track_scroll(&(self.scroll)("settings-connection-import-scroll"))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(self.tokens.ui.border))
            .bg(self.settings_panel_background(self.tokens.ui.bg_panel))
            .child(
                div()
                    .w_full()
                    .py(px(10.0))
                    .children(self.separated_settings_rows(rows)),
            )
            .into_any_element()
    }

    fn connection_import_preview_row(
        &self,
        draft: oxideterm_connections::ImportedConnectionDraft,
        selected: bool,
        _cx: &App,
    ) -> AnyElement {
        let disabled = !draft.importable;
        let endpoint = match (draft.domain.as_deref(), draft.username.trim()) {
            (Some(domain), user) if !domain.is_empty() && !user.is_empty() => {
                format!("{domain}\\{user}@{}:{}", draft.host, draft.port)
            }
            (_, user) if !user.is_empty() => format!("{user}@{}:{}", draft.host, draft.port),
            _ => format!("{}:{}", draft.host, draft.port),
        };
        let detail = match draft.protocol {
            oxideterm_connections::ImportedConnectionProtocol::Ssh => endpoint,
            oxideterm_connections::ImportedConnectionProtocol::Rdp => format!("RDP · {endpoint}"),
            oxideterm_connections::ImportedConnectionProtocol::Vnc => format!("VNC · {endpoint}"),
            oxideterm_connections::ImportedConnectionProtocol::Sftp => format!("SFTP · {endpoint}"),
            oxideterm_connections::ImportedConnectionProtocol::Ftp => format!("FTP · {endpoint}"),
            oxideterm_connections::ImportedConnectionProtocol::Ftps => format!("FTPS · {endpoint}"),
        };
        let origin_detail = [
            draft.group.clone(),
            draft.initial_remote_path.clone(),
            Some(connection_import_source_label(draft.source, &self.i18n)),
            Some(draft.source_path.clone()),
            if draft.source == ConnectionImportSource::XTerminal {
                draft.key_path.clone()
            } else {
                None
            },
        ]
        .into_iter()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let warnings = draft
            .warnings
            .iter()
            .chain(draft.unsupported_fields.iter())
            .map(|warning| {
                if draft.source == ConnectionImportSource::XTerminal {
                    self.i18n
                        .t(&format!("settings_view.connections.importers.{warning}"))
                } else {
                    warning.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let draft_id = draft.id.clone();
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_start()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(2.0))
            .opacity(if disabled { 0.5 } else { 1.0 })
            .child(
                div()
                    .w(px(28.0))
                    .flex_none()
                    .child(self.ssh_config_checkbox(selected)),
            )
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(draft.name),
                            )
                            .when(draft.duplicate, |row| {
                                row.child(self.connection_import_duplicate_badge())
                            })
                            .when(draft.has_password, |row| {
                                row.child(self.connection_import_password_badge())
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(detail),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(origin_detail),
                    )
                    .when(!warnings.is_empty(), |column| {
                        column.child(
                            div()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.warning))
                                .child(warnings),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(CONNECTION_IMPORT_AUTH_WIDTH))
                    .flex_none()
                    .text_align(gpui::TextAlign::Right)
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(imported_auth_label(draft.auth_type, &self.i18n)),
            )
            .when(!disabled, |row| {
                row.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    self.select(move |state, cx| {
                        state.toggle_connection_import_draft(draft_id.clone(), cx)
                    }),
                )
            })
            .into_any_element()
    }

    fn connection_import_duplicate_badge(&self) -> AnyElement {
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(self.tokens.radii.sm))
            .bg(rgba((self.tokens.ui.accent << 8) | 0x20))
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .text_color(rgb(self.tokens.ui.accent))
            .child(self.i18n.t("settings_view.connections.importers.duplicate"))
            .into_any_element()
    }

    fn connection_import_password_badge(&self) -> AnyElement {
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(self.tokens.radii.sm))
            .bg(rgba((self.tokens.ui.info << 8) | 0x20))
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .text_color(rgb(self.tokens.ui.info))
            .child(
                self.i18n
                    .t("settings_view.connections.importers.password_staged_badge"),
            )
            .into_any_element()
    }
}

pub fn connection_import_source_options() -> &'static [ConnectionImportSource] {
    &[
        ConnectionImportSource::SecureCrt,
        ConnectionImportSource::Xshell,
        ConnectionImportSource::Termius,
        ConnectionImportSource::MobaXterm,
        ConnectionImportSource::WindTerm,
        ConnectionImportSource::Electerm,
        ConnectionImportSource::FinalShell,
        ConnectionImportSource::XTerminal,
        ConnectionImportSource::Tabby,
        ConnectionImportSource::WinScp,
        ConnectionImportSource::RemoteDesktopManager,
        ConnectionImportSource::Putty,
        ConnectionImportSource::RoyalTs,
        ConnectionImportSource::MRemoteNg,
        ConnectionImportSource::SuperPutty,
        ConnectionImportSource::FileZilla,
        ConnectionImportSource::Cyberduck,
        ConnectionImportSource::Transmit,
        ConnectionImportSource::Zoc,
        ConnectionImportSource::Csv,
    ]
}

pub fn connection_import_source_label(source: ConnectionImportSource, i18n: &I18n) -> String {
    match source {
        ConnectionImportSource::AiSmartImport => {
            i18n.t("settings_view.connections.importers.sources.ai_smart_import")
        }
        ConnectionImportSource::SecureCrt => {
            i18n.t("settings_view.connections.importers.sources.securecrt")
        }
        ConnectionImportSource::Xshell => {
            i18n.t("settings_view.connections.importers.sources.xshell")
        }
        ConnectionImportSource::Termius => {
            i18n.t("settings_view.connections.importers.sources.termius")
        }
        ConnectionImportSource::MobaXterm => {
            i18n.t("settings_view.connections.importers.sources.mobaxterm")
        }
        ConnectionImportSource::WindTerm => {
            i18n.t("settings_view.connections.importers.sources.windterm")
        }
        ConnectionImportSource::Electerm => {
            i18n.t("settings_view.connections.importers.sources.electerm")
        }
        ConnectionImportSource::FinalShell => {
            i18n.t("settings_view.connections.importers.sources.finalshell")
        }
        ConnectionImportSource::XTerminal => {
            i18n.t("settings_view.connections.importers.sources.xterminal")
        }
        ConnectionImportSource::Tabby => {
            i18n.t("settings_view.connections.importers.sources.tabby")
        }
        ConnectionImportSource::WinScp => {
            i18n.t("settings_view.connections.importers.sources.winscp")
        }
        ConnectionImportSource::RemoteDesktopManager => {
            i18n.t("settings_view.connections.importers.sources.remote_desktop_manager")
        }
        ConnectionImportSource::Putty => {
            i18n.t("settings_view.connections.importers.sources.putty")
        }
        ConnectionImportSource::RoyalTs => {
            i18n.t("settings_view.connections.importers.sources.royal_ts")
        }
        ConnectionImportSource::MRemoteNg => {
            i18n.t("settings_view.connections.importers.sources.mremoteng")
        }
        ConnectionImportSource::SuperPutty => {
            i18n.t("settings_view.connections.importers.sources.superputty")
        }
        ConnectionImportSource::FileZilla => {
            i18n.t("settings_view.connections.importers.sources.filezilla")
        }
        ConnectionImportSource::Cyberduck => {
            i18n.t("settings_view.connections.importers.sources.cyberduck")
        }
        ConnectionImportSource::Transmit => {
            i18n.t("settings_view.connections.importers.sources.transmit")
        }
        ConnectionImportSource::Zoc => i18n.t("settings_view.connections.importers.sources.zoc"),
        ConnectionImportSource::Csv => i18n.t("settings_view.connections.importers.sources.csv"),
    }
}

fn connection_import_supports_files(source: ConnectionImportSource) -> bool {
    source != ConnectionImportSource::FinalShell
}

fn connection_import_supports_directory(source: ConnectionImportSource) -> bool {
    matches!(
        source,
        ConnectionImportSource::SecureCrt
            | ConnectionImportSource::Xshell
            | ConnectionImportSource::WindTerm
            | ConnectionImportSource::FinalShell
            | ConnectionImportSource::Putty
            | ConnectionImportSource::SuperPutty
            | ConnectionImportSource::Cyberduck
            | ConnectionImportSource::Zoc
    )
}

pub fn connection_import_duplicate_strategy_label(
    strategy: ConnectionImportDuplicateStrategy,
    i18n: &I18n,
) -> String {
    match strategy {
        ConnectionImportDuplicateStrategy::Skip => {
            i18n.t("settings_view.connections.importers.duplicate_skip")
        }
        ConnectionImportDuplicateStrategy::Rename => {
            i18n.t("settings_view.connections.importers.duplicate_rename")
        }
    }
}

pub fn imported_auth_label(auth_type: ImportedConnectionAuthType, _i18n: &I18n) -> String {
    match auth_type {
        ImportedConnectionAuthType::Password => "password",
        ImportedConnectionAuthType::Key => "key",
        ImportedConnectionAuthType::Certificate => "certificate",
        ImportedConnectionAuthType::Agent => "agent",
    }
    .to_string()
}

fn connection_import_notice_key(notice: &str) -> Option<&'static str> {
    match notice {
        "windterm_master_password_required" => {
            Some("settings_view.connections.importers.windterm_master_password_required")
        }
        "windterm_master_password_invalid" => {
            Some("settings_view.connections.importers.windterm_master_password_invalid")
        }
        "windterm_profile_config_missing" => {
            Some("settings_view.connections.importers.windterm_profile_config_missing")
        }
        "windterm_passwords_decrypt_failed" => {
            Some("settings_view.connections.importers.windterm_passwords_decrypt_failed")
        }
        "windterm_passwords_partial_failed" => {
            Some("settings_view.connections.importers.windterm_passwords_partial_failed")
        }
        "mobaxterm_master_password_required" => {
            Some("settings_view.connections.importers.mobaxterm_master_password_required")
        }
        "mobaxterm_master_password_invalid" => {
            Some("settings_view.connections.importers.mobaxterm_master_password_invalid")
        }
        "mobaxterm_passwords_in_registry" => {
            Some("settings_view.connections.importers.mobaxterm_passwords_in_registry")
        }
        "mobaxterm_passwords_decrypt_failed" => {
            Some("settings_view.connections.importers.mobaxterm_passwords_decrypt_failed")
        }
        "mobaxterm_passwords_unmatched" => {
            Some("settings_view.connections.importers.mobaxterm_passwords_unmatched")
        }
        "mobaxterm_passwords_partial_failed" => {
            Some("settings_view.connections.importers.mobaxterm_passwords_partial_failed")
        }
        _ => None,
    }
}
