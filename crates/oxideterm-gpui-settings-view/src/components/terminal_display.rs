use super::*;

/// Platform-resolved font metrics supplied by the terminal renderer.
pub struct TerminalPreviewFont {
    pub font: gpui::Font,
    pub unavailable_families: Vec<String>,
    pub font_size: gpui::Pixels,
    pub line_height: gpui::Pixels,
    pub letter_spacing: Option<gpui::Pixels>,
}

#[cfg(not(target_family = "wasm"))]
impl TerminalPreviewFont {
    pub fn resolve(settings: &oxideterm_settings::PersistedSettings, cx: &gpui::App) -> Self {
        let family = settings
            .terminal
            .font_family
            .terminal_family_name(&settings.terminal.custom_font_family);
        let cjk_family = settings.terminal.cjk_font_family.trim();
        let cjk_family = (!cjk_family.is_empty()).then_some(cjk_family);
        let resolved = oxideterm_gpui_terminal::terminal_ui::resolve_terminal_font(
            cx.text_system(),
            &family,
            cjk_family,
            settings.terminal.font_ligatures,
            settings.terminal.font_weight as f32,
        );
        let preview_line_height =
            oxideterm_gpui_terminal::terminal_ui::terminal_line_height_for_font(
                cx.text_system(),
                &resolved.font,
                px(settings.terminal.font_size as f32),
                settings.terminal.line_height as f32,
            );
        let preview_letter_spacing =
            oxideterm_gpui_terminal::terminal_ui::terminal_letter_spacing_for_font(
                cx.text_system(),
                &resolved.font,
                px(settings.terminal.font_size as f32),
                settings.terminal.character_spacing as f32,
            );
        Self {
            font: resolved.font,
            unavailable_families: resolved.unavailable_families,
            font_size: px(settings.terminal.font_size as f32),
            line_height: preview_line_height,
            letter_spacing: preview_letter_spacing,
        }
    }
}

impl SettingsComponents<'_> {
    pub fn terminal_preview(&self, resolved: TerminalPreviewFont) -> AnyElement {
        let unavailable_message = (!resolved.unavailable_families.is_empty()).then(|| {
            self.i18n
                .t("settings_view.terminal.font_unavailable")
                .replace("{{fonts}}", &resolved.unavailable_families.join(", "))
                .replace("{{font}}", &resolved.font.family)
        });
        div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(self.tokens.ui.border))
            .bg(rgb(self.tokens.ui.bg_sunken))
            .p(px(self.tokens.metrics.settings_font_preview_padding))
            .flex()
            .flex_col()
            .when_some(unavailable_message, |preview, message| {
                preview.child(
                    div()
                        .mb(px(self.tokens.spacing.two))
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .text_color(rgb(self.tokens.ui.warning))
                        .child(message),
                )
            })
            .child(
                div()
                    .mb(px(self
                        .tokens
                        .metrics
                        .settings_font_preview_label_margin_bottom))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.terminal.font_preview")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .font(resolved.font)
                    .text_size(resolved.font_size)
                    .when_some(resolved.letter_spacing, |style, spacing| {
                        style.letter_spacing(spacing)
                    })
                    .text_color(rgb(self.tokens.ui.text))
                    .child(
                        div()
                            .line_height(resolved.line_height)
                            .child("ABCDEFG abcdefg 0123456789"),
                    )
                    .child(
                        div()
                            .line_height(resolved.line_height)
                            .child("Thực thi lệnh chậm - lưu, tổ chức, chạy"),
                    )
                    .child(
                        div()
                            .line_height(resolved.line_height)
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child("-> => == != <= >= {}"),
                    )
                    .child(
                        div()
                            .line_height(resolved.line_height)
                            .text_color(rgb(self.tokens.ui.success))
                            .child("天地玄黄 The quick brown fox"),
                    )
                    .child(
                        div()
                            .line_height(resolved.line_height)
                            .text_color(rgb(self.tokens.ui.warning))
                            .child("       󰊤  "),
                    ),
            )
            .into_any_element()
    }
}
