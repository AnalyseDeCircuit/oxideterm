use super::*;
use oxideterm_editor_syntax::LanguageId;
use oxideterm_gpui_editor::{EditorPresentation, TextEditorView};

// Reuse the editor's immutable version snapshot. No second plaintext draft.
pub struct TextAreaChanged(pub std::sync::Arc<str>);

impl Drop for TextAreaChanged {
    fn drop(&mut self) {
        // If editing advanced before dispatch, the event may be the final
        // owner. Never overwrite the editor's still-live version.
        if let Some(text) = std::sync::Arc::get_mut(&mut self.0) {
            zeroize::Zeroize::zeroize(text);
        }
    }
}

fn resolve_editor_language(language: Option<&str>) -> Option<LanguageId> {
    let raw = language?.trim();
    if raw.is_empty() {
        return None;
    }
    let normalized = raw.to_ascii_lowercase();
    let ext = match normalized.as_str() {
        "javascript" => "js",
        "typescript" => "ts",
        "python" => "py",
        "shell" => "sh",
        "rust" => "rs",
        "ruby" => "rb",
        "csharp" | "c-sharp" => "cs",
        "postgresql" | "postgres" | "mysql" | "sqlite" => "sql",
        other => other,
    };
    // Resolve built-in tree-sitter languages (e.g. SQL, JSON, Python, Bash)
    // before falling back to external plugin grammar keys.
    if let Some(builtin) = LanguageId::from_path(format!("file.{ext}")) {
        return Some(builtin);
    }
    let key = match normalized.as_str() {
        "js" => "javascript",
        "ts" => "typescript",
        "py" => "python",
        "sh" | "shell" => "bash",
        "yml" => "yaml",
        "md" => "markdown",
        "rs" => "rust",
        "rb" => "ruby",
        "kt" => "kotlin",
        "cs" | "csharp" => "c-sharp",
        other => other,
    };
    LanguageId::from_plugin_key(key)
}

fn resolve_editor_height(control: &plugin_host::NativePluginDeclarativeUiControl) -> f32 {
    if let Some(height) = control.height {
        return (height as f32).clamp(80.0, 1600.0);
    }
    let is_code_editor = matches!(control.kind.as_str(), "codeEditor" | "code-editor");
    match control.size.as_deref() {
        Some("small" | "compact") => 110.0,
        Some("large") => 320.0,
        Some("fill") => 380.0,
        _ if is_code_editor => 240.0,
        _ => 180.0,
    }
}

fn resolve_show_line_numbers(control: &plugin_host::NativePluginDeclarativeUiControl) -> bool {
    control.line_numbers || matches!(control.kind.as_str(), "codeEditor" | "code-editor")
}

/// The shared editor owns selection, composition, undo and scroll state.
pub struct PluginTextArea {
    editor: Entity<TextEditorView>,
    source: Zeroizing<String>,
    version: u64,
    tokens: ThemeTokens,
    locale: oxideterm_i18n::Locale,
    language: Option<LanguageId>,
    line_numbers: bool,
    height: f32,
    read_only: bool,
    _observer: Subscription,
}

impl gpui::EventEmitter<TextAreaChanged> for PluginTextArea {}

impl Focusable for PluginTextArea {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl PluginTextArea {
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle(cx).is_focused(window)
    }
    pub fn new(
        control: &plugin_host::NativePluginDeclarativeUiControl,
        tokens: ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = Zeroizing::new(native_plugin_control_value_label(control));
        let language = resolve_editor_language(control.language.as_deref());
        let line_numbers = resolve_show_line_numbers(control);
        let height = resolve_editor_height(control);
        let read_only = control.disabled;
        let editor = cx.new(|cx| {
            let mut editor = TextEditorView::new_verbatim(source.to_string(), &tokens, cx);
            editor.set_presentation(EditorPresentation::Inline, cx);
            editor.set_context_menu_labels(Self::labels(i18n));
            editor.set_read_only(read_only);
            editor.set_placeholder(control.placeholder.clone(), cx);
            if language.is_some() {
                editor.set_language(language.clone(), cx);
            }
            editor.apply_runtime_settings(
                &tokens,
                tokens.metrics.markdown_code_font_family.to_string(),
                tokens.metrics.markdown_body_font_size * tokens.metrics.markdown_code_font_scale,
                1.5,
                line_numbers,
                false,
                cx,
            );
            editor
        });
        let version = editor.read(cx).buffer().version();
        let observer = cx.observe(&editor, |this, editor, cx| {
            let version = editor.read(cx).buffer().version();
            if version != this.version {
                this.version = version;
                cx.emit(TextAreaChanged(editor.read(cx).buffer().text_snapshot()));
            }
        });
        Self {
            editor,
            source,
            version,
            tokens,
            locale: i18n.locale(),
            language,
            line_numbers,
            height,
            read_only,
            _observer: observer,
        }
    }

    fn labels(i18n: &I18n) -> oxideterm_gpui_editor::EditorContextMenuLabels {
        oxideterm_gpui_editor::EditorContextMenuLabels {
            copy: i18n.t("menu.copy"),
            cut: i18n.t("fileManager.cut"),
            paste: i18n.t("menu.paste"),
            select_all: i18n.t("fileManager.selectAll"),
        }
    }

    pub fn update_definition(
        &mut self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        tokens: ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        let source = match control.value.as_ref() {
            Some(serde_json::Value::String(value)) if value == self.source.as_str() => None,
            None if self.source.is_empty() => None,
            _ => Some(Zeroizing::new(native_plugin_control_value_label(control))),
        };
        let language = resolve_editor_language(control.language.as_deref());
        let line_numbers = resolve_show_line_numbers(control);
        let height = resolve_editor_height(control);
        let read_only = control.disabled;
        let source_changed = source.as_ref().is_some_and(|value| value != &self.source);
        if let Some(source) = source {
            self.source = source;
        }
        let theme_changed = tokens != self.tokens;
        let locale_changed = i18n.locale() != self.locale;
        let language_changed = language != self.language;
        let line_numbers_changed = line_numbers != self.line_numbers;
        self.editor.update(cx, |editor, cx| {
            if source_changed {
                editor.replace_text_external(self.source.to_string(), cx);
            }
            editor.set_read_only(read_only);
            editor.set_placeholder(control.placeholder.clone(), cx);
            if locale_changed {
                editor.set_context_menu_labels(Self::labels(i18n));
            }
            if language_changed {
                editor.set_language(language.clone(), cx);
            }
            if theme_changed || line_numbers_changed {
                editor.apply_runtime_settings(
                    &tokens,
                    tokens.metrics.markdown_code_font_family.to_string(),
                    tokens.metrics.markdown_body_font_size
                        * tokens.metrics.markdown_code_font_scale,
                    1.5,
                    line_numbers,
                    false,
                    cx,
                );
            }
        });
        // Host-driven replacement must not echo back as a user edit.
        if source_changed {
            self.version = self.editor.read(cx).buffer().version();
        }
        self.tokens = tokens;
        self.locale = i18n.locale();
        self.language = language;
        self.line_numbers = line_numbers;
        self.height = height;
        self.read_only = read_only;
    }
}

impl Render for PluginTextArea {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let bg = if self.read_only {
            self.tokens.ui.bg_sunken
        } else {
            self.tokens.ui.bg_panel
        };
        div()
            .w_full()
            .h(px(self.height))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(oxideterm_gpui_ui::surface::control_border_color(
                &self.tokens,
            ))
            .bg(rgb(bg))
            .overflow_hidden()
            .child(self.editor.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{PluginTextArea, TextAreaChanged};
    use crate::plugin_host;
    use gpui::AppContext;
    use oxideterm_i18n::I18n;

    #[gpui::test]
    fn textarea_keeps_multiline_draft_on_refresh_and_emits_edits(cx: &mut gpui::TestAppContext) {
        let mut control: plugin_host::NativePluginDeclarativeUiControl = serde_json::from_value(
            serde_json::json!({"kind":"textarea", "id":"body", "value":"first\nsecond"}),
        )
        .unwrap();
        let tokens = oxideterm_theme::default_tokens();
        let i18n = I18n::new(oxideterm_i18n::Locale::En);
        let area = cx.new(|cx| PluginTextArea::new(&control, tokens, &i18n, cx));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let captured = events.clone();
        let _subscription = cx.update(|cx| {
            cx.subscribe(&area, move |_, event: &TextAreaChanged, _| {
                captured.borrow_mut().push(event.0.to_string())
            })
        });
        area.update(cx, |area, cx| {
            area.editor.update(cx, |editor, cx| {
                editor.move_cursor_to_document_end(cx);
                editor.insert_text("\n第三行", cx);
            })
        });
        cx.run_until_parked();
        assert_eq!(*events.borrow(), vec!["first\nsecond\n第三行"]);
        area.update(cx, |area, cx| {
            area.update_definition(&control, tokens, &i18n, cx);
            assert_eq!(
                area.editor.read(cx).buffer().text(),
                "first\nsecond\n第三行"
            );
            area.editor
                .update(cx, |editor, cx| editor.insert_text("!", cx));
        });
        cx.run_until_parked();
        assert_eq!(events.borrow().last().unwrap(), "first\nsecond\n第三行!");
        control.value = Some(serde_json::json!("replacement\nbody"));
        area.update(cx, |area, cx| {
            area.update_definition(&control, tokens, &i18n, cx)
        });
        cx.run_until_parked();
        assert_eq!(
            area.read_with(cx, |area, cx| area.editor.read(cx).buffer().text()),
            "replacement\nbody"
        );
        assert_eq!(events.borrow().len(), 2);
    }
}
