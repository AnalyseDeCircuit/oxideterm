use super::*;

impl SftpDialogView {
    pub(super) fn render_sftp_preview_audio(
        &self,
        path: &str,
        mime_type: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let snapshot = self.sftp_view().read(cx).preview_audio.snapshot();
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(path)
            .to_string();
        let duration = snapshot.duration.unwrap_or_default();
        let position = snapshot.position.min(duration);
        let progress = if duration.is_zero() {
            0.0
        } else {
            (position.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        let play_icon = if snapshot.state == AudioPreviewState::Playing {
            LucideIcon::Pause
        } else {
            LucideIcon::Play
        };
        let playback_disabled = snapshot.state == AudioPreviewState::Error;
        let can_seek = snapshot.duration.is_some() && snapshot.state != AudioPreviewState::Error;

        div()
            .w_full()
            .min_h(px(456.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p_4()
            .gap(px(16.0))
            .child(
                div()
                    .text_size(px(56.0))
                    .line_height(px(64.0))
                    .text_color(rgb(theme.text_muted))
                    .child("♪"),
            )
            .child(
                div()
                    .max_w(px(448.0))
                    .truncate()
                    .text_size(px(ui.text_sm))
                    .text_color(rgb(theme.text_muted))
                    .child(self.render_selectable_display_text(
                        "sftp-preview-audio-name",
                        path,
                        name,
                        theme.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(448.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.bg_panel))
                    .px_3()
                    .py_2()
                    .child(self.workspace_icon_action_button(
                        play_icon,
                        14.0,
                        rgb(theme.text),
                        IconButtonOptions {
                            disabled: playback_disabled,
                            background: Some(rgb(theme.bg)),
                            border: Some(rgb(theme.border)),
                            hover_background: Some(rgb(theme.bg_hover)),
                            // Tauri disables media playback when preview decode fails. The
                            // shared action wrapper keeps that disabled guard identical to
                            // FileManager preview controls.
                            ..IconButtonOptions::opaque_toolbar(32.0, ButtonRadius::Md)
                        },
                        |this, _event, _window, cx| {
                            this.sftp_view()
                                .update(cx, |state, cx| state.toggle_preview_audio(cx));
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .h(px(6.0))
                            .rounded(px(self.tokens.radii.sm))
                            .overflow_hidden()
                            .bg(rgb(theme.bg_sunken))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress))
                                    .rounded(px(self.tokens.radii.sm))
                                    .bg(rgb(theme.accent)),
                            ),
                    )
                    .child(
                        div()
                            .min_w(px(92.0))
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.render_selectable_display_text(
                                "sftp-preview-audio-time",
                                path,
                                format!(
                                    "{} / {}",
                                    format_sftp_media_time(position),
                                    format_sftp_media_time(duration)
                                ),
                                theme.text_muted,
                                cx,
                            )),
                    )
                    .when(can_seek, |row| {
                        row.child(self.workspace_toolbar_action_button(
                            "-15s".to_string(),
                            None,
                            ToolbarButtonOptions {
                                text_color: Some(rgb(theme.text_muted)),
                                hover_background: Some(rgb(theme.bg_hover)),
                                hover_text_color: Some(rgb(theme.text)),
                                // Seek labels are buttons, not selectable document text.
                                ..ToolbarButtonOptions::compact_text(
                                    ButtonVariant::Ghost,
                                    ButtonRadius::Sm,
                                    ui.size(24.0),
                                    8.0,
                                    ui.text_xs,
                                )
                            },
                            cx.listener(move |this, _event, _window, cx| {
                                let now =
                                    this.sftp_view().read(cx).preview_audio.snapshot().position;
                                let next = now.saturating_sub(std::time::Duration::from_secs(15));
                                this.sftp_view()
                                    .update(cx, |state, cx| state.seek_preview_audio(next, cx));
                                cx.notify();
                            }),
                        ))
                        .child(self.workspace_toolbar_action_button(
                            "+15s".to_string(),
                            None,
                            ToolbarButtonOptions {
                                text_color: Some(rgb(theme.text_muted)),
                                hover_background: Some(rgb(theme.bg_hover)),
                                hover_text_color: Some(rgb(theme.text)),
                                // Seek labels are buttons, not selectable document text.
                                ..ToolbarButtonOptions::compact_text(
                                    ButtonVariant::Ghost,
                                    ButtonRadius::Sm,
                                    ui.size(24.0),
                                    8.0,
                                    ui.text_xs,
                                )
                            },
                            cx.listener(move |this, _event, _window, cx| {
                                let snapshot = this.sftp_view().read(cx).preview_audio.snapshot();
                                let Some(duration) = snapshot.duration else {
                                    return;
                                };
                                let next = (snapshot.position + std::time::Duration::from_secs(15))
                                    .min(duration);
                                this.sftp_view()
                                    .update(cx, |state, cx| state.seek_preview_audio(next, cx));
                                cx.notify();
                            }),
                        ))
                    })
                    .when_some(snapshot.error, |row, error| {
                        row.child(
                            div()
                                .text_size(px(ui.text_xs))
                                .text_color(rgb(theme.error))
                                .child(self.render_selectable_display_text(
                                    "sftp-preview-audio-error",
                                    path,
                                    error,
                                    theme.error,
                                    cx,
                                )),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(px(ui.text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.render_selectable_display_text(
                        "sftp-preview-audio-mime",
                        path,
                        mime_type.to_string(),
                        theme.text_muted,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_preview_video(
        &self,
        path: &str,
        mime_type: &str,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            let video_surface = self.sftp_view().read(_cx).preview_video_surface.clone();
            let snapshot = video_surface.snapshot();
            let detail = snapshot
                .error
                .unwrap_or_else(|| "Native video playback is initializing.".to_string());
            let fallback = self.render_sftp_native_asset_status_with_external(
                "Video", path, mime_type, &detail, _cx,
            );
            sftp_native_video_element(path.to_string(), video_surface, fallback).into_any_element()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            #[cfg(not(target_family = "wasm"))]
            let snapshot = self.sftp_view().read(_cx).preview_video_surface.snapshot();
            #[cfg(target_family = "wasm")]
            let snapshot = oxideterm_preview::PlatformVideoBackend::snapshot(
                &oxideterm_preview::UnsupportedPlatformVideoBackend,
            );
            let detail = snapshot.error.unwrap_or_else(|| {
                self.i18n
                    .t("sftp.preview.video_backend_unavailable")
                    .replace("{{backend}}", snapshot.backend)
            });
            let title = self.i18n.t("sftp.preview.video");
            self.render_sftp_native_asset_status_with_external(
                &title, path, mime_type, &detail, _cx,
            )
            .into_any_element()
        }
    }

    pub(super) fn render_sftp_preview_office(
        &self,
        path: &str,
        mime_type: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self.i18n.t("sftp.preview.office");
        let detail = self.i18n.t("sftp.preview.office_unavailable");
        self.render_sftp_native_asset_status_with_external(&title, path, mime_type, &detail, cx)
            .into_any_element()
    }

    fn render_sftp_native_asset_status_with_external(
        &self,
        title: &str,
        path: &str,
        mime_type: &str,
        detail: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.render_sftp_native_asset_status(title, path, mime_type, detail, cx)
            .child(self.render_sftp_external_open_button(path.to_string(), cx))
    }

    pub(super) fn render_sftp_native_asset_status(
        &self,
        title: &str,
        path: &str,
        mime_type: &str,
        detail: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        div()
            .w_full()
            .min_h(px(456.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.bg_panel))
            .text_size(px(ui.text_xs))
            .text_color(rgb(theme.text_muted))
            .child(
                div()
                    .text_size(px(ui.text_sm))
                    .text_color(rgb(theme.text))
                    .child(self.render_selectable_text_scoped(
                        "sftp-native-asset-title",
                        path,
                        title.to_string(),
                        theme.text,
                        cx,
                    )),
            )
            .child(self.render_selectable_text_scoped(
                "sftp-native-asset-mime",
                path,
                mime_type.to_string(),
                theme.text_muted,
                cx,
            ))
            .child(
                div()
                    .max_w(px(680.0))
                    .child(self.render_selectable_text_scoped(
                        "sftp-native-asset-detail",
                        path,
                        detail.to_string(),
                        theme.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .max_w(px(680.0))
                    .truncate()
                    .font_family(self.mono_font.clone())
                    .child(self.render_selectable_text_scoped(
                        "sftp-native-asset-path",
                        path,
                        path.to_string(),
                        theme.text_muted,
                        cx,
                    )),
            )
    }

    fn render_sftp_external_open_button(&self, path: String, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        self.workspace_toolbar_action_button(
            self.i18n.t("sftp.preview.open_external"),
            Some(render_lucide_icon(
                LucideIcon::ExternalLink,
                ui.size(SFTP_ICON_MD),
                rgb(theme.text),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                icon_gap: Some(8.0),
                background: Some(rgb(theme.bg)),
                border: Some(rgb(theme.border)),
                text_color: Some(rgb(theme.text)),
                // SFTP preview uses a normal panel hover, not the shared
                // active-background alpha path used by dense toolbars.
                hover_background: Some(rgb(theme.bg_hover)),
                hover_text_color: None,
                ..ToolbarButtonOptions::default()
            },
            cx.listener(move |this, _event, _window, cx| {
                this.send(SftpDialogRequest::OpenExternal(path.clone()), _window, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .mt_2()
        .into_any_element()
    }

    pub(super) fn render_sftp_preview_image(
        &self,
        source: impl Into<gpui::ImageSource>,
        fallback_label: String,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let image = gpui::img(source)
            .w_full()
            .h(px(456.0))
            .object_fit(ObjectFit::Contain)
            .with_fallback(move || {
                div()
                    .w_full()
                    .h(px(456.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(ui.text_sm))
                    .text_color(rgb(theme.text_muted))
                    .child(fallback_label.clone())
                    .into_any_element()
            })
            .into_any_element();
        gpui::image_cache(gpui::retain_recent("sftp-preview-image", 0))
            .child(image)
            .into_any_element()
    }
}
