#[cfg(not(target_family = "wasm"))]
use crate::entity::SettingsWorkspaceEntity;
#[cfg(not(target_family = "wasm"))]
use gpui::Entity;
use gpui::{AnyElement, App, div, prelude::*, px};
use oxideterm_i18n::I18n;
use oxideterm_settings::{
    SftpDefaultEditor, SftpExternalEditConflictAction, SftpExternalEditor,
    SftpPresentationPreference,
};
use oxideterm_settings_model::SettingsSectionId;

use crate::{
    SettingsInput, SettingsSelect, components::SettingsControls, conflict_label,
    file_transfer_protocol_label, sftp_transfer_count_label,
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SftpExternalEditorDraft {
    pub editing_id: Option<String>,
    pub name: String,
    pub executable: String,
    pub args: String,
    pub extensions: String,
    pub error: Option<&'static str>,
}

impl SftpExternalEditorDraft {
    pub fn new_blank() -> Self {
        Self::default()
    }

    pub fn from_editor(editor: &SftpExternalEditor) -> Self {
        Self {
            editing_id: Some(editor.id.clone()),
            name: editor.name.clone(),
            executable: editor.executable.clone(),
            args: format_editor_args(&editor.args),
            extensions: editor.extensions.join(", "),
            error: None,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn parse_editor_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();
    let mut has_token = false;
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\'
                    && q == '"'
                    && chars.peek().is_some_and(|&c| c == '"' || c == '\\')
                {
                    if let Some(escaped) = chars.next() {
                        current.push(escaped);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    has_token = true;
                } else if ch.is_whitespace() {
                    if has_token {
                        args.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                } else {
                    current.push(ch);
                    has_token = true;
                }
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

fn format_editor_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() || arg.chars().any(char::is_whitespace) || arg.contains('"') {
                format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl SettingsControls<'_> {
    pub fn settings_sftp_section(
        &self,
        section: SettingsSectionId,
        #[cfg(not(target_family = "wasm"))] state: Option<&Entity<SettingsWorkspaceEntity>>,
        cx: &App,
    ) -> AnyElement {
        let settings = self.settings;
        if section == SettingsSectionId::SftpOpening {
            let rows = vec![
                self.bool_row(
                    "settings_view.sftp.auto_open_on_connect",
                    "",
                    settings.sftp.auto_open_on_connect,
                    |settings, enabled| settings.sftp.auto_open_on_connect = enabled,
                    cx,
                ),
                self.bool_row(
                    "settings_view.sftp.follow_terminal_directory",
                    "",
                    settings.sftp.follow_terminal_directory,
                    |settings, enabled| settings.sftp.follow_terminal_directory = enabled,
                    cx,
                ),
                self.bool_row(
                    "settings_view.sftp.console_enabled",
                    "",
                    settings.sftp.console_enabled,
                    |settings, enabled| settings.sftp.console_enabled = enabled,
                    cx,
                ),
                self.setting_row(
                    "settings_view.sftp.presentation",
                    "",
                    self.sftp_select_control(
                        SettingsSelect::SftpPresentation,
                        sftp_presentation_label(settings.sftp.presentation, self.i18n),
                        cx,
                    ),
                    cx,
                ),
                self.setting_row(
                    "settings_view.sftp.protocol",
                    "",
                    self.sftp_select_control(
                        SettingsSelect::SftpProtocol,
                        file_transfer_protocol_label(settings.sftp.transfer_protocol, self.i18n),
                        cx,
                    ),
                    cx,
                ),
            ];
            #[cfg(not(target_family = "wasm"))]
            let mut rows = rows;
            // Only the desktop host has a local filesystem to choose from.
            #[cfg(not(target_family = "wasm"))]
            if state.is_some() {
                rows.push(self.sftp_default_local_path_row(cx));
            }
            return self.settings_card(
                "settings_view.sftp.opening",
                "",
                self.separated_settings_rows(rows),
            );
        }

        if section == SettingsSectionId::SftpEditing {
            return self.render_sftp_editing_card(
                #[cfg(not(target_family = "wasm"))]
                state,
                cx,
            );
        }

        if section == SettingsSectionId::SftpConflict {
            return self.settings_card(
                "settings_view.sftp.conflict",
                "",
                vec![self.setting_row(
                    "settings_view.sftp.conflict",
                    "",
                    self.sftp_select_control(
                        SettingsSelect::SftpConflict,
                        conflict_label(settings.sftp.conflict_action, self.i18n),
                        cx,
                    ),
                    cx,
                )],
            );
        }

        if section != SettingsSectionId::SftpPerformance {
            return div().into_any_element();
        }

        let mut bandwidth_group = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.bool_row(
                "settings_view.sftp.bandwidth",
                "",
                settings.sftp.speed_limit_enabled,
                |settings, enabled| settings.sftp.speed_limit_enabled = enabled,
                cx,
            ));

        if settings.sftp.speed_limit_enabled {
            bandwidth_group = bandwidth_group.child(self.setting_row(
                "settings_view.sftp.speed_limit",
                "",
                self.settings_text_input_control(
                    SettingsInput::SftpSpeedLimitKbps,
                    settings.sftp.speed_limit_kbps.to_string(),
                    self.i18n.t("settings_view.sftp.unlimited_placeholder"),
                    self.tokens.metrics.settings_select_width,
                    cx,
                ),
                cx,
            ));
        }

        let performance_rows = vec![
            self.setting_row(
                "settings_view.sftp.concurrent",
                "",
                self.sftp_select_control(
                    SettingsSelect::SftpConcurrent,
                    sftp_transfer_count_label(self.i18n, settings.sftp.max_concurrent_transfers),
                    cx,
                ),
                cx,
            ),
            self.setting_row(
                "settings_view.sftp.directory_parallelism",
                "",
                self.sftp_select_control(
                    SettingsSelect::SftpDirectoryParallelism,
                    sftp_transfer_count_label(self.i18n, settings.sftp.directory_parallelism),
                    cx,
                ),
                cx,
            ),
            bandwidth_group.into_any_element(),
        ];

        self.settings_card(
            "settings_view.sftp.performance",
            "",
            self.separated_settings_rows(performance_rows),
        )
    }

    #[cfg(not(target_family = "wasm"))]
    fn sftp_default_local_path_row(&self, cx: &App) -> AnyElement {
        use crate::components::SettingsWindowRequest;
        use oxideterm_gpui_ui::button::ButtonVariant;

        let configured = self.settings.sftp.default_local_path.as_deref();
        let control = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                self.settings_text_input_control(
                    SettingsInput::SftpDefaultLocalPath,
                    configured.unwrap_or_default(),
                    self.i18n
                        .t("settings_view.sftp.default_local_path_placeholder"),
                    self.tokens.metrics.settings_text_input_wide_width,
                    cx,
                ),
            )
            .child(self.directory_button(
                "settings_view.general.change",
                ButtonVariant::Outline,
                || SettingsWindowRequest::PickSftpDefaultLocalPath,
            ))
            .when(configured.is_some(), |row| {
                row.child(self.directory_button(
                    "settings_view.general.reset_to_default",
                    ButtonVariant::Ghost,
                    || {
                        SettingsWindowRequest::Edit(Box::new(|settings| {
                            settings.sftp.default_local_path = None;
                        }))
                    },
                ))
            })
            .into_any_element();
        self.setting_row("settings_view.sftp.default_local_path", "", control, cx)
    }

    fn render_sftp_editing_card(
        &self,
        #[cfg(not(target_family = "wasm"))] state: Option<&Entity<SettingsWorkspaceEntity>>,
        cx: &App,
    ) -> AnyElement {
        let settings = self.settings;
        let rows = vec![
            self.setting_row(
                "settings_view.sftp.default_editor",
                "",
                self.sftp_select_control(
                    SettingsSelect::SftpDefaultEditor,
                    sftp_default_editor_label(&settings.sftp, self.i18n),
                    cx,
                ),
                cx,
            ),
            self.bool_row(
                "settings_view.sftp.external_edit_auto_upload",
                "",
                settings.sftp.external_edit_auto_upload,
                |settings, enabled| settings.sftp.external_edit_auto_upload = enabled,
                cx,
            ),
            self.setting_row(
                "settings_view.sftp.external_edit_conflict",
                "",
                self.sftp_select_control(
                    SettingsSelect::SftpExternalEditConflict,
                    sftp_external_edit_conflict_label(
                        settings.sftp.external_edit_conflict_action,
                        self.i18n,
                    ),
                    cx,
                ),
                cx,
            ),
        ];

        #[cfg(not(target_family = "wasm"))]
        let mut rows = rows;
        #[cfg(not(target_family = "wasm"))]
        if let Some(entity) = state {
            use crate::{
                components::{SettingsWindowRequest, settings_mono_font_family},
                surface::nav::render_icon,
            };
            use gpui::{MouseButton, rgb, rgba};
            use oxideterm_gpui_ui::{
                button::{ButtonTone, IconButtonOptions, button, icon_button},
                icons::LucideIcon,
            };
            use oxideterm_settings::parse_sftp_editor_extensions;

            let theme = self.tokens.ui;
            let text_xs = self.tokens.metrics.ui_text_xs;
            let text_sm = self.tokens.metrics.ui_text_sm;
            let mono_font = settings_mono_font_family(settings);
            let draft = entity.read(cx).sftp_editor_draft.clone();
            let add_entity = entity.clone();
            let header = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(self.i18n.t("settings_view.sftp.external_editors")),
                )
                .child(
                    button(
                        &self.tokens,
                        self.i18n.t("settings_view.sftp.add_editor"),
                        ButtonTone::Secondary,
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        add_entity.update(cx, |s, cx| {
                            s.sftp_editor_draft = Some(SftpExternalEditorDraft::new_blank());
                            s.focus_settings_entity_input(SettingsInput::SftpEditorName, cx);
                        });
                        cx.stop_propagation();
                    }),
                );

            let mut list_section = div().w_full().flex().flex_col().gap(px(8.0)).child(header);

            if settings.sftp.external_editors.is_empty() && draft.is_none() {
                list_section = list_section.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((theme.border << 8) | 0x66))
                        .bg(rgb(theme.bg_sunken))
                        .text_size(px(text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("settings_view.sftp.external_editors_empty")),
                );
            }

            for editor in &settings.sftp.external_editors {
                let edit_entity = entity.clone();
                let edit_clone = editor.clone();
                let delete_id = editor.id.clone();
                let delete_dispatch = self.dispatch.clone();
                let delete_entity = entity.clone();
                let ext_summary = if editor.extensions.is_empty() {
                    None
                } else {
                    Some(
                        editor
                            .extensions
                            .iter()
                            .map(|ext| format!(".{ext}"))
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                };
                let args_summary = if editor.args.is_empty() {
                    None
                } else {
                    Some(format_editor_args(&editor.args))
                };
                let subtitle = match args_summary {
                    Some(args) => format!("{}  {args}", editor.executable),
                    None => editor.executable.clone(),
                };
                list_section = list_section.child(
                    div()
                        .w_full()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((theme.border << 8) | 0x80))
                        .bg(rgb(theme.bg_panel))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(text_sm))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(theme.text))
                                                .child(editor.name.clone()),
                                        )
                                        .when_some(ext_summary, |row, exts| {
                                            row.child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(self.tokens.radii.sm))
                                                    .bg(rgb(theme.bg_sunken))
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(text_xs))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child(exts),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .text_size(px(text_xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    icon_button(
                                        &self.tokens,
                                        render_icon(
                                            LucideIcon::Pencil.path(),
                                            13.0,
                                            rgb(theme.text_muted),
                                        ),
                                        IconButtonOptions::compact(24.0),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        move |_, _, cx| {
                                            let next =
                                                SftpExternalEditorDraft::from_editor(&edit_clone);
                                            edit_entity.update(cx, |s, cx| {
                                                s.sftp_editor_draft = Some(next);
                                                s.focus_settings_entity_input(
                                                    SettingsInput::SftpEditorName,
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        },
                                    ),
                                )
                                .child(
                                    icon_button(
                                        &self.tokens,
                                        render_icon(
                                            LucideIcon::Trash2.path(),
                                            13.0,
                                            rgb(theme.error),
                                        ),
                                        IconButtonOptions::compact(24.0),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        move |_, window, cx| {
                                            let id_for_draft = delete_id.clone();
                                            delete_entity.update(cx, |s, cx| {
                                                if s.sftp_editor_draft
                                                    .as_ref()
                                                    .and_then(|d| d.editing_id.as_deref())
                                                    == Some(id_for_draft.as_str())
                                                {
                                                    s.sftp_editor_draft = None;
                                                    cx.notify();
                                                }
                                            });
                                            let id_for_edit = delete_id.clone();
                                            delete_dispatch(
                                                SettingsWindowRequest::Edit(Box::new(move |s| {
                                                    s.sftp
                                                        .external_editors
                                                        .retain(|item| item.id != id_for_edit);
                                                    if matches!(
                                                        &s.sftp.default_editor,
                                                        SftpDefaultEditor::Custom { id }
                                                            if id == &id_for_edit
                                                    ) {
                                                        s.sftp.default_editor =
                                                            SftpDefaultEditor::BuiltIn;
                                                    }
                                                })),
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        },
                                    ),
                                ),
                        ),
                );
            }

            if let Some(draft) = draft {
                let save_entity = entity.clone();
                let cancel_entity = entity.clone();
                let save_dispatch = self.dispatch.clone();
                let form = div()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgb(theme.accent))
                    .bg(rgb(theme.bg_sunken))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(self.setting_row(
                        "settings_view.sftp.editor_name",
                        "",
                        self.settings_text_input_control_fill(
                            SettingsInput::SftpEditorName,
                            &draft.name,
                            self.i18n.t("settings_view.sftp.editor_name_placeholder"),
                            cx,
                        ),
                        cx,
                    ))
                    .child(
                        self.setting_row(
                            "settings_view.sftp.editor_executable",
                            "",
                            self.settings_text_input_control_fill(
                                SettingsInput::SftpEditorExecutable,
                                &draft.executable,
                                self.i18n
                                    .t("settings_view.sftp.editor_executable_placeholder"),
                                cx,
                            ),
                            cx,
                        ),
                    )
                    .child(self.setting_row(
                        "settings_view.sftp.editor_args",
                        "settings_view.sftp.editor_args_hint",
                        self.settings_text_input_control_fill(
                            SettingsInput::SftpEditorArgs,
                            &draft.args,
                            self.i18n.t("settings_view.sftp.editor_args_placeholder"),
                            cx,
                        ),
                        cx,
                    ))
                    .child(
                        self.setting_row(
                            "settings_view.sftp.editor_extensions",
                            "",
                            self.settings_text_input_control_fill(
                                SettingsInput::SftpEditorExtensions,
                                &draft.extensions,
                                self.i18n
                                    .t("settings_view.sftp.editor_extensions_placeholder"),
                                cx,
                            ),
                            cx,
                        ),
                    )
                    .when_some(draft.error, |form, error_key| {
                        form.child(
                            div()
                                .text_size(px(text_xs))
                                .text_color(rgb(theme.error))
                                .child(self.i18n.t(error_key)),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                button(
                                    &self.tokens,
                                    self.i18n.t("sftp.dialogs.cancel"),
                                    ButtonTone::Secondary,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    move |_, _, cx| {
                                        cancel_entity.update(cx, |s, cx| {
                                            s.sftp_editor_draft = None;
                                            s.settings_focused_input = None;
                                            cx.notify();
                                        });
                                        cx.stop_propagation();
                                    },
                                ),
                            )
                            .child(
                                button(
                                    &self.tokens,
                                    self.i18n.t("settings_view.sftp.save_editor"),
                                    ButtonTone::Primary,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    move |_, window, cx| {
                                        let Some(current) =
                                            save_entity.read(cx).sftp_editor_draft.clone()
                                        else {
                                            return;
                                        };
                                        let name = current.name.trim().to_owned();
                                        let executable = current.executable.trim().to_owned();
                                        if name.is_empty() || executable.is_empty() {
                                            save_entity.update(cx, |s, cx| {
                                            if let Some(d) = s.sftp_editor_draft.as_mut() {
                                                d.error = Some(
                                                    "settings_view.sftp.editor_validation_required",
                                                );
                                            }
                                            cx.notify();
                                        });
                                            cx.stop_propagation();
                                            return;
                                        }
                                        let args = parse_editor_args(&current.args);
                                        let extensions =
                                            parse_sftp_editor_extensions(&current.extensions);
                                        let id = current
                                            .editing_id
                                            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                                        let editor = SftpExternalEditor {
                                            id: id.clone(),
                                            name,
                                            executable,
                                            args,
                                            extensions,
                                        };
                                        save_entity.update(cx, |s, cx| {
                                            s.sftp_editor_draft = None;
                                            s.settings_focused_input = None;
                                            cx.notify();
                                        });
                                        save_dispatch(
                                            SettingsWindowRequest::Edit(Box::new(move |s| {
                                                if let Some(slot) = s
                                                    .sftp
                                                    .external_editors
                                                    .iter_mut()
                                                    .find(|item| item.id == id)
                                                {
                                                    *slot = editor;
                                                } else {
                                                    s.sftp.external_editors.push(editor);
                                                }
                                            })),
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    },
                                ),
                            ),
                    );
                list_section = list_section.child(form);
            }

            rows.push(list_section.into_any_element());
        }

        self.settings_card(
            "settings_view.sftp.editing",
            "",
            self.separated_settings_rows(rows),
        )
    }

    fn sftp_select_control(
        &self,
        select_id: SettingsSelect,
        value: String,
        cx: &App,
    ) -> AnyElement {
        self.settings_select_control(
            select_id,
            value,
            false,
            Some(self.tokens.metrics.settings_select_width),
            cx,
        )
    }
}

pub fn sftp_presentation_label(
    preference: oxideterm_settings::SftpPresentationPreference,
    i18n: &I18n,
) -> String {
    let key = match preference {
        SftpPresentationPreference::Ask => "settings_view.sftp.presentation_ask",
        SftpPresentationPreference::Tab => "settings_view.sftp.presentation_tab",
        SftpPresentationPreference::Sidebar => "settings_view.sftp.presentation_sidebar",
    };
    i18n.t(key)
}

pub fn sftp_default_editor_label(
    settings: &oxideterm_settings::SftpSettings,
    i18n: &I18n,
) -> String {
    match &settings.default_editor {
        SftpDefaultEditor::BuiltIn => i18n.t("settings_view.sftp.editor_builtin"),
        SftpDefaultEditor::SystemDefault => i18n.t("settings_view.sftp.editor_system_default"),
        SftpDefaultEditor::Custom { id } => settings
            .find_external_editor(id)
            .map(|editor| editor.name.clone())
            .unwrap_or_else(|| i18n.t("settings_view.sftp.editor_builtin")),
    }
}

pub fn sftp_external_edit_conflict_label(
    action: SftpExternalEditConflictAction,
    i18n: &I18n,
) -> String {
    let key = match action {
        SftpExternalEditConflictAction::Ask => "settings_view.sftp.external_edit_conflict_ask",
        SftpExternalEditConflictAction::Overwrite => {
            "settings_view.sftp.external_edit_conflict_overwrite"
        }
        SftpExternalEditConflictAction::KeepLocal => {
            "settings_view.sftp.external_edit_conflict_keep_local"
        }
    };
    i18n.t(key)
}
