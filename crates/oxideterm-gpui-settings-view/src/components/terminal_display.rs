use super::*;

/// Platform-resolved font metrics supplied by the terminal renderer.
pub struct TerminalPreviewFont {
    pub font: gpui::Font,
    pub unavailable_families: Vec<String>,
    pub font_size: gpui::Pixels,
    pub line_height: gpui::Pixels,
    pub letter_spacing: Option<gpui::Pixels>,
}

fn width_preview(
    settings: &oxideterm_settings::TerminalSettings,
    mode: oxideterm_settings::CharacterWidthMode,
    font: gpui::Font,
    tokens: &ThemeTokens,
) -> AnyElement {
    oxideterm_gpui_terminal_view::WidthPreview {
        font,
        font_size: px(settings.font_size as f32),
        line_height: settings.line_height as f32,
        character_spacing: if cfg!(target_family = "wasm") {
            (settings.character_spacing
                * oxideterm_settings::TERMINAL_CHARACTER_SPACING_BASELINE_SCALE) as f32
        } else {
            settings.character_spacing as f32
        },
        theme: oxideterm_gpui_terminal_view::TerminalUiTheme::from_tokens(*tokens),
        mode,
    }
    .into_any_element()
}

pub fn connection_width_preview(
    settings: &oxideterm_settings::TerminalSettings,
    mode: oxideterm_settings::CharacterWidthMode,
    tokens: &ThemeTokens,
    cx: &App,
) -> AnyElement {
    #[cfg(not(target_family = "wasm"))]
    let font = oxideterm_gpui_terminal_view::metrics::resolve_terminal_font(
        cx.text_system(),
        &settings
            .font_family
            .terminal_family_name(&settings.custom_font_family),
        Some(settings.cjk_font_family.trim()),
        settings.font_ligatures,
        settings.font_weight as f32,
    )
    .font;
    #[cfg(target_family = "wasm")]
    let font = oxideterm_gpui_terminal_view::metrics::resolve_portable_terminal_font(
        cx.text_system(),
        settings,
    )
    .font;
    width_preview(settings, mode, font, tokens)
}

impl SettingsComponents<'_> {
    pub fn terminal_preview(
        &self,
        resolved: TerminalPreviewFont,
        settings: &oxideterm_settings::TerminalSettings,
    ) -> AnyElement {
        let unavailable_message = (!resolved.unavailable_families.is_empty()).then(|| {
            self.i18n
                .t("settings_view.terminal.font_unavailable")
                .replace("{{fonts}}", &resolved.unavailable_families.join(", "))
                .replace("{{font}}", &resolved.font.family)
        });
        let grid = width_preview(
            settings,
            settings.unicode.width_mode,
            resolved.font.clone(),
            self.tokens,
        );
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
            .child(grid)
            .into_any_element()
    }
}
