use super::*;

impl SftpDialogView {
    pub(super) fn render_sftp_preview_body(
        &self,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (preview_loading, preview_error, preview_content) = {
            let sftp_view = self.sftp_view().read(cx);
            (
                sftp_view.preview_loading,
                sftp_view.preview_error.clone(),
                sftp_view.preview_content.clone(),
            )
        };
        let body = if preview_loading {
            self.render_sftp_preview_text(self.i18n.t("sftp.preview.loading"))
        } else if let Some(error) = preview_error {
            self.render_sftp_preview_text(error)
        } else if let Some(content) = preview_content.as_deref() {
            self.render_sftp_preview_content(content, cx)
        } else {
            self.render_sftp_preview_text(String::new())
        };
        let uses_virtual_text = self.sftp_preview_uses_virtual_text(cx);
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(rgb(theme.bg_sunken))
            .child(
                div()
                    .id("sftp-preview-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .when(uses_virtual_text, |container| {
                        container.flex().flex_col().overflow_hidden()
                    })
                    .when(!uses_virtual_text, |scroll| {
                        scroll
                            .selectable_overflow_y_scroll(
                                &self.sftp_view().read(cx).preview_document_scroll,
                            )
                            .p(px(16.0))
                    })
                    .text_color(rgb(theme.text))
                    .child(body),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_editor_body(
        &self,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let (language, encoding, editor, editor_saving, editor_dirty, editor_last_atomic_write) = {
            let sftp_view = self.sftp_view().read(cx);
            (
                sftp_view
                    .preview_editor_language
                    .clone()
                    .unwrap_or_else(|| "text".to_string()),
                sftp_view.preview_editor_encoding.clone(),
                sftp_view.preview_editor.clone(),
                sftp_view.preview_editor_saving,
                sftp_view.preview_editor_dirty,
                sftp_view.preview_editor_last_atomic_write,
            )
        };
        let (line, column) = editor
            .as_ref()
            .and_then(|editor| {
                let editor = editor.read(cx);
                editor
                    .buffer()
                    .offset_to_line_col(editor.cursor().selection().head)
                    .ok()
                    .map(|pos| (pos.line + 1, pos.column + 1))
            })
            .unwrap_or((1, 1));
        let status = if editor_saving {
            Some((self.i18n.t("sftp.preview.saving"), rgb(theme.text_muted)))
        } else if editor_dirty {
            Some((self.i18n.t("sftp.preview.modified"), rgb(theme.warning)))
        } else if let Some(atomic) = editor_last_atomic_write {
            let key = if atomic {
                "sftp.preview.saved_atomic"
            } else {
                "sftp.preview.saved_direct"
            };
            Some((self.i18n.t(key), rgb(theme.success)))
        } else {
            None
        };

        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(rgb(theme.bg_sunken))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .when_some(editor.clone(), |body, editor| body.child(editor))
                    .when(editor.is_none(), |body| {
                        body.child(self.render_sftp_preview_text(String::new()))
                    }),
            )
            .child(
                div()
                    .h(px(ui.size(32.0)))
                    .flex_none()
                    .px(px(16.0))
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.bg_panel))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(ui.text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(
                        div()
                            .flex()
                            .gap(px(16.0))
                            .child(self.render_selectable_text_scoped(
                                "sftp-editor-cursor-position",
                                (),
                                format!(
                                    "{} {}, {} {}",
                                    self.i18n.t("sftp.preview.line"),
                                    line,
                                    self.i18n.t("sftp.preview.column"),
                                    column
                                ),
                                theme.text_muted,
                                cx,
                            ))
                            .child(self.render_selectable_text_scoped(
                                "sftp-editor-language",
                                (),
                                language,
                                theme.text_muted,
                                cx,
                            ))
                            .child(self.render_selectable_text_scoped(
                                "sftp-editor-encoding",
                                (),
                                format!("{} {}", self.i18n.t("sftp.preview.encoding"), encoding),
                                theme.text_muted,
                                cx,
                            )),
                    )
                    .child(self.render_sftp_editor_status(status, cx)),
            )
            .into_any_element()
    }

    fn render_sftp_editor_status(
        &self,
        status: Option<(String, gpui::Rgba)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let (save_error, network_error, retry_count) = {
            let sftp_view = self.sftp_view().read(cx);
            (
                sftp_view.preview_editor_save_error.clone(),
                sftp_view.preview_editor_network_error,
                sftp_view.preview_editor_retry_count,
            )
        };
        if let Some(message) = save_error {
            if network_error {
                let label = if retry_count > 0 {
                    format!("{} ({retry_count})", self.i18n.t("sftp.preview.retry"))
                } else {
                    self.i18n.t("sftp.preview.retry")
                };
                return div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_color(rgb(theme.warning))
                            .child(render_lucide_icon(
                                LucideIcon::WifiOff,
                                ui.size(SFTP_ICON_MD),
                                rgb(theme.warning),
                            ))
                            .child(div().max_w(px(320.0)).truncate().child(
                                self.render_selectable_text_scoped(
                                    "sftp-editor-save-error",
                                    (),
                                    message,
                                    theme.warning,
                                    cx,
                                ),
                            )),
                    )
                    .child(
                        div()
                            .h(px(ui.size(20.0)))
                            .px(px(8.0))
                            .rounded(px(self.tokens.radii.sm))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.warning))
                            .hover(|style| {
                                style.bg(rgba((theme.warning << 8) | SFTP_EDITOR_RETRY_HOVER_ALPHA))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |state, cx| {
                                        state.retry_preview_editor_save(cx)
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(render_lucide_icon(
                                LucideIcon::RefreshCcw,
                                ui.size(SFTP_ICON_SM),
                                rgb(theme.warning),
                            ))
                            .child(label),
                    )
                    .into_any_element();
            }
            return div()
                .max_w(px(360.0))
                .truncate()
                .text_color(rgb(theme.error))
                .child(message)
                .into_any_element();
        }

        if let Some((message, color)) = status {
            div()
                .max_w(px(360.0))
                .truncate()
                .text_color(color)
                .child(message)
                .into_any_element()
        } else {
            div().into_any_element()
        }
    }

    pub(super) fn render_sftp_preview_text(&self, text: String) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        div()
            .font_family(self.mono_font.clone())
            .text_size(px(ui.text_xs))
            .child(text)
            .into_any_element()
    }
}
