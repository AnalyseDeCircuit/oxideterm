use oxideterm_settings::{BackgroundStyle, PersistedSettings};
use oxideterm_settings_model::{
    SettingsInputDraftApply, ThemeEditorState, apply_background_input_draft,
    apply_persisted_settings_input_draft, editor_terminal_theme, editor_ui_colors,
    theme_tokens_for_system,
};

use super::{SettingsDraftEdit, SettingsInput};

pub(super) fn background_settings_for_controls(
    persisted: &PersistedSettings,
    editor: Option<&ThemeEditorState>,
    dark: bool,
) -> BackgroundStyle {
    editor
        .map(|editor| editor.background.clone())
        .unwrap_or_else(|| persisted.terminal.background_for_scheme(Some(dark)))
}

pub fn prepare_draft_edit(
    settings: &PersistedSettings,
    input: SettingsInput,
    draft: &str,
    editor: Option<&ThemeEditorState>,
    dark: bool,
) -> SettingsDraftEdit {
    if !input.is_background() {
        let mut next = settings.clone();
        return match apply_persisted_settings_input_draft(&mut next, input, draft) {
            SettingsInputDraftApply::Applied => SettingsDraftEdit::Settings(next),
            SettingsInputDraftApply::Invalid => SettingsDraftEdit::Invalid,
            SettingsInputDraftApply::Unhandled => SettingsDraftEdit::Unhandled,
        };
    }
    let mut style = background_settings_for_controls(settings, editor, dark);
    if matches!(input, SettingsInput::BackgroundEffectColor(_))
        && !draft.trim().is_empty()
        && let Some(effect) = &mut style.effect
    {
        let palette = if let Some(editor) = editor {
            [
                editor_ui_colors(&editor.ui_colors).accent,
                editor_terminal_theme(&editor.terminal_colors).cyan,
            ]
        } else {
            let tokens = theme_tokens_for_system(settings, dark);
            [tokens.ui.accent, tokens.terminal.cyan]
        };
        effect.colors.get_or_insert(palette);
    }
    match apply_background_input_draft(&mut style, input, draft) {
        SettingsInputDraftApply::Applied => SettingsDraftEdit::Background(style),
        SettingsInputDraftApply::Invalid => SettingsDraftEdit::Invalid,
        SettingsInputDraftApply::Unhandled => SettingsDraftEdit::Unhandled,
    }
}
