mod code;
mod media;
use super::*;
use gpui::StyledText;
fn render_file_manager_archive_row(
    entry: &LocalArchiveEntry,
    index: usize,
    has_background: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    let background_panel = tokens.ui.bg_panel;
    let text_color = tokens.ui.text;
    let muted_text_color = tokens.ui.text_muted;
    let depth = entry
        .path
        .matches('/')
        .count()
        .saturating_sub(usize::from(entry.is_dir));
    div()
        .w_full()
        .h(px(FILE_MANAGER_ARCHIVE_ROW_HEIGHT))
        .px(px(12.0))
        .flex()
        .gap(px(8.0))
        .items_center()
        .bg(if index.is_multiple_of(2) {
            file_manager_panel_bg(background_panel, has_background, 0x33)
        } else {
            rgba(0)
        })
        .text_size(px(FILE_MANAGER_TEXT_XS))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .pl(px((depth * 16) as f32))
                .child({
                    let icon = if entry.is_dir {
                        oxideterm_gpui_ui::file_icons::folder_icon(&entry.name, false)
                    } else {
                        oxideterm_gpui_ui::file_icons::file_icon(&entry.name)
                    };
                    icon.render(FILE_MANAGER_ICON_SM, tokens)
                })
                // Archive rows are plain display text so the virtual-list
                // closure does not retain WorkspaceApp through selection state.
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .truncate()
                        .text_color(rgb(text_color))
                        .child(entry.name.clone()),
                ),
        )
        .child(
            div()
                .w(px(88.0))
                .flex_none()
                .whitespace_nowrap()
                .text_align(gpui::TextAlign::Right)
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_color(rgb(muted_text_color))
                .child(if entry.is_dir {
                    "-".to_string()
                } else {
                    format_file_size(entry.size)
                }),
        )
        .child(
            div()
                .w(px(88.0))
                .flex_none()
                .whitespace_nowrap()
                .text_align(gpui::TextAlign::Right)
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_color(rgb(muted_text_color))
                .child(if entry.is_dir {
                    "-".to_string()
                } else {
                    format_file_size(entry.compressed_size)
                }),
        )
        .child(
            div()
                .w(px(148.0))
                .flex_none()
                .whitespace_nowrap()
                .text_align(gpui::TextAlign::Right)
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_color(rgb(muted_text_color))
                .child(
                    entry
                        .modified
                        .map(|[y, m, d, h, i, s]| {
                            format!("{y:04}-{m:02}-{d:02} {h:02}:{i:02}:{s:02}")
                        })
                        .unwrap_or_else(|| "-".to_string()),
                ),
        )
        .into_any_element()
}

impl FileManagerView {
    pub(super) fn render_file_manager_preview_dialog(
        &self,
        entry: LocalFileEntry,
        shell_radius: f32,
        has_background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (sorted_files, preview, preview_markdown_source, preview_show_metadata) = {
            let file_manager = self.file_manager.read(cx);
            (
                file_manager.sorted_files(),
                file_manager.preview.clone(),
                file_manager.preview_markdown_source,
                file_manager.preview_show_metadata,
            )
        };
        let (current_index, previewable_count) = self
            .file_manager
            .read(cx)
            .preview_position(&sorted_files, &entry);
        let can_navigate = previewable_count > 1;
        let preview_icon = preview.as_deref().map(preview_icon).unwrap_or(
            if entry.file_type == LocalFileType::Symlink {
                LucideIcon::Link2
            } else {
                LucideIcon::File
            },
        );
        let show_markdown_toggle =
            matches!(preview.as_deref(), Some(LocalPreview::Markdown { .. }));
        let can_copy = preview.as_deref().is_some_and(|preview| {
            matches!(
                preview,
                LocalPreview::Text { .. } | LocalPreview::Markdown { .. }
            )
        });
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        div()
            .flex()
            .flex_col()
            .size_full()
            // Modern QuickLook clips via `.clip_rounded()` on the outer dialog;
            // keep manual inner corner radii only for classic mode.
            .when(!modern, |root| root.rounded(px(shell_radius)))
            .overflow_hidden()
            .child(
                div()
                    .h(px(48.0))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when(!modern, |header| header.rounded_t(px(shell_radius)))
                    .border_b_1()
                    .border_color(file_manager_border(theme.border, has_background))
                    .bg(file_manager_panel_bg(
                        theme.bg_panel,
                        has_background,
                        FILE_MANAGER_PANEL_80_ALPHA,
                    ))
                    .when(can_navigate, |header| {
                        header
                            .child(self.render_file_manager_preview_button(
                                LucideIcon::ChevronLeft,
                                false,
                                |this, _event, _window, cx| {
                                    this.navigate_file_manager_preview(-1, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(
                                div()
                                    .min_w(px(48.0))
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .text_center()
                                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                    .text_size(px(FILE_MANAGER_TEXT_XS))
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.render_display_text_with_role(
                                        SelectableTextRole::NonSelectable,
                                        "file-manager-preview-counter",
                                        entry.path.as_str(),
                                        format!("{} / {}", current_index + 1, previewable_count),
                                        theme.text_muted,
                                        cx,
                                    )),
                            )
                            .child(self.render_file_manager_preview_button(
                                LucideIcon::ChevronRight,
                                false,
                                |this, _event, _window, cx| {
                                    this.navigate_file_manager_preview(1, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                },
                                cx,
                            ))
                    })
                    .child(if matches!(preview_icon, LucideIcon::LoaderCircle) {
                        self.render_loading_icon(
                            "file-manager-preview-header-loading",
                            FILE_MANAGER_ICON_MD,
                            rgb(theme.text_muted),
                        )
                    } else {
                        Self::render_lucide_icon(
                            preview_icon,
                            FILE_MANAGER_ICON_MD,
                            rgb(theme.text_muted),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(FILE_MANAGER_TEXT_SM))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(self.render_selectable_display_text(
                                        "file-manager-preview-title",
                                        entry.path.as_str(),
                                        entry.name.clone(),
                                        theme.text,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(FILE_MANAGER_TEXT_XS))
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.render_selectable_display_text(
                                        "file-manager-preview-path",
                                        entry.path.as_str(),
                                        entry.path.clone(),
                                        theme.text_muted,
                                        cx,
                                    )),
                            ),
                    )
                    .when(can_copy, |header| {
                        header.child(self.render_file_manager_preview_button(
                            LucideIcon::Copy,
                            false,
                            |this, _event, _window, cx| {
                                this.copy_file_manager_preview_content(cx);
                                cx.stop_propagation();
                            },
                            cx,
                        ))
                    })
                    .when(show_markdown_toggle, |header| {
                        header.child(self.render_file_manager_preview_button(
                            if preview_markdown_source {
                                LucideIcon::Eye
                            } else {
                                LucideIcon::Code2
                            },
                            preview_markdown_source,
                            |this, _event, _window, cx| {
                                this.file_manager.update(cx, |file_manager, cx| {
                                    file_manager.preview_markdown_source =
                                        !file_manager.preview_markdown_source;
                                    if file_manager.preview_markdown_source {
                                        file_manager
                                            .preview_markdown_cache
                                            .release(&mut file_manager.preview_markdown_scroll);
                                    }
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            },
                            cx,
                        ))
                    })
                    .child(self.render_file_manager_preview_button(
                        LucideIcon::Info,
                        preview_show_metadata,
                        |this, _event, _window, cx| {
                            this.file_manager.update(cx, |file_manager, cx| {
                                file_manager.preview_show_metadata =
                                    !file_manager.preview_show_metadata;
                                cx.notify();
                            });
                            cx.stop_propagation();
                        },
                        cx,
                    ))
                    .child(self.render_file_manager_preview_button(
                        HOST_FILE_ACTION.0,
                        false,
                        |this, _event, _window, cx| {
                            let preview_entry = match this.file_manager.read(cx).dialog.as_ref() {
                                Some(FileManagerDialog::Preview { entry }) => Some(entry.clone()),
                                _ => None,
                            };
                            if let Some(entry) = preview_entry {
                                this.perform_host_file_action(&entry.path, cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_file_manager_preview_button(
                        LucideIcon::X,
                        false,
                        |this, _event, _window, cx| {
                            this.begin_file_manager_rich_dialog_exit(cx);
                            cx.stop_propagation();
                        },
                        cx,
                    )),
            )
            .child({
                let manages_own_scroll = matches!(
                    self.file_manager.read(cx).preview.as_deref(),
                    Some(LocalPreview::Document { .. })
                );
                let scroll_handle = self.file_manager.read(cx).preview_document_scroll.clone();
                let content = self.render_file_manager_preview_content(
                    entry.clone(),
                    has_background,
                    window,
                    cx,
                );
                if manages_own_scroll {
                    div()
                        .id("file-manager-preview-scroll")
                        .flex_1()
                        .min_h(px(0.0))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .bg(file_manager_bg(self.tokens.ui.bg_sunken, has_background))
                        .child(div().flex_1().min_h_0().w_full().child(content))
                        .into_any_element()
                } else {
                    div()
                        .id("file-manager-preview-scroll")
                        .flex_1()
                        .min_h(px(0.0))
                        .selectable_overflow_y_scrollbar(&scroll_handle)
                        .bg(file_manager_bg(self.tokens.ui.bg_sunken, has_background))
                        .child(content)
                        .into_any_element()
                }
            })
            .when(preview_show_metadata, |dialog| {
                dialog.child(self.render_file_manager_preview_metadata(has_background, cx))
            })
            .child(
                div()
                    .px(px(16.0))
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(file_manager_border(theme.border, has_background))
                    // Tauri footer is only bg-theme-bg-card text chrome inside
                    // the rounded QuickLook shell; it is not an independent
                    // card and must not paint a rectangular shadow at the edge.
                    .bg(file_manager_panel_bg(theme.bg_card, has_background, 0xff))
                    .when(!modern, |footer| footer.rounded_b(px(shell_radius)))
                    .text_size(px(FILE_MANAGER_TEXT_XS))
                    .text_color(rgb(theme.text_muted))
                    .child(if can_navigate {
                        self.i18n.t("fileManager.quickLookHintNav")
                    } else {
                        self.i18n.t("fileManager.quickLookHint")
                    }),
            )
            .into_any_element()
    }

    fn render_file_manager_preview_content(
        &self,
        entry: LocalFileEntry,
        has_background: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview = self.file_manager.read(cx).preview.clone();
        match preview.as_deref() {
            Some(LocalPreview::Document { .. }) => self
                .file_manager
                .read(cx)
                .preview_plugin
                .clone()
                .map(|view| view.into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            Some(LocalPreview::Loading) => self.render_file_manager_preview_status(
                LucideIcon::LoaderCircle,
                self.i18n.t("fileManager.loadingMore"),
                None,
                has_background,
                cx,
            ),
            Some(LocalPreview::Text { content, language }) => self
                .render_file_manager_preview_code(
                    content,
                    language.as_deref(),
                    &entry.name,
                    has_background,
                    cx,
                ),
            Some(LocalPreview::TextStream { language, .. }) => self
                .render_file_manager_preview_stream_code(
                    language.as_deref(),
                    &entry.name,
                    has_background,
                    cx,
                ),
            Some(LocalPreview::Markdown { content })
                if self.file_manager.read(cx).preview_markdown_source =>
            {
                self.render_file_manager_preview_code(
                    content,
                    Some("markdown"),
                    &entry.name,
                    has_background,
                    cx,
                )
            }
            Some(LocalPreview::Markdown { content }) => {
                self.render_file_manager_preview_markdown(content, &entry.path, cx)
            }
            Some(LocalPreview::Image { path, mime_type }) => self
                .render_file_manager_preview_image(path, mime_type.clone(), cx)
                .into_any_element(),
            Some(LocalPreview::Video { path, mime_type }) => {
                self.render_file_manager_preview_video(entry.name, path, mime_type, cx)
            }
            Some(LocalPreview::Audio { path, mime_type }) => {
                self.render_file_manager_preview_audio(entry.name, path, mime_type, cx)
            }
            Some(LocalPreview::Font { path, mime_type }) => {
                self.render_file_manager_preview_font(entry.name, path, mime_type, cx)
            }
            Some(LocalPreview::Archive { info }) => self.render_file_manager_archive_tree(
                info,
                preview.clone().unwrap(),
                has_background,
                cx,
            ),
            Some(LocalPreview::TooLarge { size }) => self.render_file_manager_preview_status(
                LucideIcon::HelpCircle,
                self.i18n.t("fileManager.fileTooLarge"),
                Some(format!(
                    "{}: {}",
                    self.i18n.t("fileManager.fileSize"),
                    format_file_size(*size)
                )),
                has_background,
                cx,
            ),
            Some(LocalPreview::Unsupported(key)) => self.render_file_manager_preview_status(
                LucideIcon::HelpCircle,
                self.i18n.t(key),
                Some(entry.path),
                has_background,
                cx,
            ),
            Some(LocalPreview::Error(error)) => self.render_file_manager_preview_status(
                LucideIcon::AlertCircle,
                self.i18n.t("fileManager.previewError"),
                Some(error.clone()),
                has_background,
                cx,
            ),
            None => self.render_file_manager_preview_status(
                LucideIcon::HelpCircle,
                self.i18n.t("fileManager.previewError"),
                None,
                has_background,
                cx,
            ),
        }
    }

    fn render_file_manager_preview_image(
        &self,
        path: &str,
        fallback_label: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let file_manager = self.file_manager.read(cx);
        let zoom = file_manager
            .preview_image_zoom
            .clamp(FILE_MANAGER_PREVIEW_MIN_ZOOM, FILE_MANAGER_PREVIEW_MAX_ZOOM);
        let height = 560.0 * zoom;
        let rotation = file_manager.preview_image_rotation.rem_euclid(360);
        let source = file_manager.fs.image(path, (rotation / 90) as u8);
        let image = gpui::img(source)
            .w_full()
            .h(px(height))
            .object_fit(ObjectFit::Contain)
            .with_fallback(move || {
                div()
                    .w_full()
                    .h(px(height))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(FILE_MANAGER_TEXT_SM))
                    .child(fallback_label.clone())
                    .into_any_element()
            });
        // Pin the visible preview only; changing files/angles or closing the
        // dialog must not leave old decode workers and pixel tiers in a global cache.
        gpui::image_cache(gpui::retain_recent("file-manager-preview-image", 0))
            .child(image)
            .into_any_element()
    }

    fn render_file_manager_native_asset_status_with_external(
        &self,
        title: String,
        path: &str,
        mime_type: &str,
        detail: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let path_for_open = path.to_string();
        div()
            .w_full()
            .min_h(px(520.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.bg_panel))
            .text_size(px(FILE_MANAGER_TEXT_XS))
            .text_color(rgb(theme.text_muted))
            .child(
                div()
                    .text_size(px(FILE_MANAGER_TEXT_SM))
                    .text_color(rgb(theme.text))
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "file-preview-native-status",
                        "title",
                        title,
                        theme.text,
                        cx,
                    )),
            )
            .child(self.render_display_text_with_role(
                SelectableTextRole::PlainDocument,
                "file-preview-native-status",
                "mime",
                mime_type.to_string(),
                theme.text_muted,
                cx,
            ))
            .child(
                div()
                    .max_w(px(680.0))
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "file-preview-native-status",
                        "detail",
                        detail.to_string(),
                        theme.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .max_w(px(680.0))
                    .truncate()
                    .font_family(self.mono_font_family.clone())
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "file-preview-native-status",
                        "path",
                        path.to_string(),
                        theme.text_muted,
                        cx,
                    )),
            )
            .child(
                self.workspace_toolbar_action_button(
                    self.i18n.t(if cfg!(target_family = "wasm") {
                        HOST_FILE_ACTION.1
                    } else {
                        "fileManager.open"
                    }),
                    Some(Self::render_lucide_icon(
                        HOST_FILE_ACTION.0,
                        FILE_MANAGER_ICON_MD,
                        rgb(theme.text),
                    )),
                    ToolbarButtonOptions {
                        icon_gap: Some(8.0),
                        background: Some(rgb(theme.bg)),
                        border: Some(rgb(theme.border)),
                        text_color: Some(rgb(theme.text)),
                        hover_background: Some(rgb(theme.bg_hover)),
                        // Native asset preview's external-open affordance is a real
                        // button; keep the label outside read-only selection ownership.
                        ..ToolbarButtonOptions::compact_text(
                            ButtonVariant::Secondary,
                            ButtonRadius::Md,
                            32.0,
                            12.0,
                            FILE_MANAGER_TEXT_XS,
                        )
                    },
                    cx.listener(move |this, _event, _window, cx| {
                        this.perform_host_file_action(&path_for_open, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .mt_2(),
            )
    }

    fn render_file_manager_archive_tree(
        &self,
        info: &LocalArchiveInfo,
        owner: Arc<LocalPreview>,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let saved = if info.total_size > 0 {
            ((1.0 - (info.compressed_size as f64 / info.total_size as f64)) * 100.0).round() as i64
        } else {
            0
        };
        let mut body = div()
            .w_full()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(self.tokens.radii.md))
                    .bg(file_manager_panel_bg(
                        self.tokens.ui.bg_panel,
                        has_background,
                        FILE_MANAGER_PANEL_80_ALPHA,
                    ))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.0))
                    .text_size(px(FILE_MANAGER_TEXT_XS))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-folders",
                        "archive-summary",
                        format!("{} {}", info.total_dirs, self.i18n.t("fileManager.folders")),
                        self.tokens.ui.text_muted,
                        cx,
                    ))
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-files",
                        "archive-summary",
                        format!("{} {}", info.total_files, self.i18n.t("fileManager.files")),
                        self.tokens.ui.text_muted,
                        cx,
                    ))
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-original-size",
                        "archive-summary",
                        format!(
                            "{}: {}",
                            self.i18n.t("fileManager.originalSize"),
                            format_file_size(info.total_size)
                        ),
                        self.tokens.ui.text_muted,
                        cx,
                    ))
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-compressed-size",
                        "archive-summary",
                        format!(
                            "{}: {}",
                            self.i18n.t("fileManager.compressedSize"),
                            format_file_size(info.compressed_size)
                        ),
                        self.tokens.ui.text_muted,
                        cx,
                    ))
                    .child(div().text_color(rgb(self.tokens.ui.success)).child(
                        self.render_selectable_display_text(
                            "file-manager-archive-saved",
                            "archive-summary",
                            format!("{saved}% {}", self.i18n.t("fileManager.saved")),
                            self.tokens.ui.success,
                            cx,
                        ),
                    )),
            )
            .child(self.render_file_manager_archive_header(has_background, cx));
        // Use the enclosing document's clip, not a second list as tall as the archive.
        let tokens = self.tokens;
        let row_height = FILE_MANAGER_ARCHIVE_ROW_HEIGHT;
        let height = px(info.entries.len() as f32 * row_height);
        body = body.child(
            gpui::canvas(
                move |bounds, window, cx| {
                    let LocalPreview::Archive { info } = owner.as_ref() else {
                        unreachable!()
                    };
                    let clip = window.content_mask().bounds;
                    let first =
                        (f32::from(clip.origin.y - bounds.origin.y) / row_height).floor() as usize;
                    let end =
                        (f32::from(clip.bottom() - bounds.origin.y) / row_height).ceil() as usize;
                    let range = first.saturating_sub(FILE_MANAGER_ARCHIVE_LIST_OVERSCAN)
                        ..end
                            .saturating_add(FILE_MANAGER_ARCHIVE_LIST_OVERSCAN)
                            .min(info.entries.len());
                    range
                        .map(|index| {
                            let mut row = render_file_manager_archive_row(
                                &info.entries[index],
                                index,
                                has_background,
                                &tokens,
                            );
                            row.layout_as_root(
                                gpui::size(
                                    gpui::AvailableSpace::Definite(bounds.size.width),
                                    gpui::AvailableSpace::Definite(px(row_height)),
                                ),
                                window,
                                cx,
                            );
                            row.prepaint_at(
                                bounds.origin + gpui::point(px(0.), px(index as f32 * row_height)),
                                window,
                                cx,
                            );
                            row
                        })
                        .collect::<Vec<_>>()
                },
                |_, rows, window, cx| {
                    for mut row in rows {
                        row.paint(window, cx);
                    }
                },
            )
            .w_full()
            .h(height)
            .flex_none(),
        );
        body.into_any_element()
    }

    fn render_file_manager_archive_header(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .h(px(32.0))
            .px(px(12.0))
            .flex()
            .gap(px(8.0))
            .items_center()
            .border_b_1()
            .border_color(file_manager_border(self.tokens.ui.border, has_background))
            .bg(file_manager_panel_bg(
                self.tokens.ui.bg_panel,
                has_background,
                FILE_MANAGER_PANEL_80_ALPHA,
            ))
            .text_size(px(FILE_MANAGER_TEXT_XS))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-header",
                        "name",
                        self.i18n.t("fileManager.name"),
                        self.tokens.ui.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .w(px(88.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .whitespace_nowrap()
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-header",
                        "size",
                        self.i18n.t("fileManager.size"),
                        self.tokens.ui.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .w(px(88.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .whitespace_nowrap()
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-header",
                        "compressed",
                        self.i18n.t("fileManager.compressed"),
                        self.tokens.ui.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .w(px(148.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .whitespace_nowrap()
                    .child(self.render_selectable_display_text(
                        "file-manager-archive-header",
                        "modified",
                        self.i18n.t("fileManager.modified"),
                        self.tokens.ui.text_muted,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_file_manager_preview_metadata(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let metadata = self.file_manager.read(cx).preview_metadata.clone();
        let Some(metadata) = metadata.as_ref() else {
            return div().into_any_element();
        };
        let mut grid = div()
            .grid()
            .grid_cols(4)
            .gap_x(px(24.0))
            .gap_y(px(8.0))
            .text_size(px(FILE_MANAGER_TEXT_XS));
        grid = grid.child(self.render_file_manager_metadata_item(
            LucideIcon::HardDrive,
            self.i18n.t("fileManager.size"),
            format_file_size(metadata.size),
            false,
            cx,
        ));
        grid = grid.child(self.render_file_manager_metadata_item(
            LucideIcon::Clock,
            self.i18n.t("fileManager.modified"),
            self.format_file_manager_quicklook_timestamp(metadata.modified),
            false,
            cx,
        ));
        if let Some(created) = metadata.created {
            grid = grid.child(self.render_file_manager_metadata_item(
                LucideIcon::Clock,
                self.i18n.t("fileManager.created"),
                self.format_file_manager_quicklook_timestamp(Some(created)),
                false,
                cx,
            ));
        }
        let permissions = metadata
            .mode
            .map(format_unix_permission_bits)
            .unwrap_or_else(|| {
                if metadata.readonly {
                    self.i18n.t("fileManager.readonly")
                } else {
                    self.i18n.t("fileManager.readwrite")
                }
            });
        grid = grid.child(self.render_file_manager_metadata_item(
            LucideIcon::Shield,
            self.i18n.t("fileManager.permissions"),
            permissions,
            metadata.mode.is_some(),
            cx,
        ));
        if let Some(mime_type) = metadata.mime_type.as_ref() {
            grid = grid.child(self.render_file_manager_metadata_item(
                LucideIcon::FileText,
                self.i18n.t("fileManager.type"),
                mime_type.clone(),
                false,
                cx,
            ));
        }
        if metadata.is_symlink {
            grid = grid.child(self.render_file_manager_metadata_item(
                LucideIcon::Link2,
                self.i18n.t("fileManager.symlink"),
                self.i18n.t("fileManager.symlink"),
                false,
                cx,
            ));
        }
        div()
            .px(px(16.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(file_manager_border(self.tokens.ui.border, has_background))
            .bg(file_manager_panel_bg(
                self.tokens.ui.bg_panel,
                has_background,
                FILE_MANAGER_PANEL_80_ALPHA,
            ))
            .child(grid)
            .into_any_element()
    }

    fn render_file_manager_metadata_item(
        &self,
        icon: LucideIcon,
        label: String,
        value: String,
        mono_value: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut value_el = div()
            .min_w(px(0.0))
            .truncate()
            .text_color(rgb(self.tokens.ui.text))
            .child(self.render_selectable_text_scoped(
                "file-manager-preview-metadata",
                (&label, mono_value),
                value,
                self.tokens.ui.text,
                cx,
            ));
        if mono_value {
            value_el = value_el.font_family(self.mono_font_family.clone());
        }
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_w(px(0.0))
            .child(Self::render_lucide_icon(
                icon,
                FILE_MANAGER_ICON_MD,
                rgb(self.tokens.ui.text_muted),
            ))
            .child(div().text_color(rgb(self.tokens.ui.text_muted)).child(
                self.render_selectable_text_scoped(
                    "file-manager-preview-metadata-label",
                    &label,
                    format!("{label}:"),
                    self.tokens.ui.text_muted,
                    cx,
                ),
            ))
            .child(value_el)
            .into_any_element()
    }

    fn format_file_manager_quicklook_timestamp(&self, timestamp: Option<i64>) -> String {
        let Some(timestamp) = timestamp.filter(|timestamp| *timestamp > 0) else {
            return "-".to_string();
        };
        let Some(datetime) = chrono::DateTime::from_timestamp(timestamp, 0) else {
            return "-".to_string();
        };
        let datetime = datetime.with_timezone(&chrono::Local);
        match self.i18n.locale() {
            Locale::ZhCn | Locale::ZhTw => datetime.format("%Y年%-m月%-d日").to_string(),
            _ => datetime.format("%b %-d, %Y").to_string(),
        }
    }

    fn render_file_manager_preview_button(
        &self,
        icon: LucideIcon,
        active: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        self.workspace_icon_action_button(
            icon,
            FILE_MANAGER_ICON_MD,
            rgb(theme.text),
            IconButtonOptions {
                background: Some(if active {
                    file_manager_hover_bg(theme.bg_hover, true)
                } else {
                    rgba(0)
                }),
                // Preview mode buttons keep the active hover tint even without
                // a terminal background, matching the existing QuickLook chrome.
                hover_background: Some(file_manager_hover_bg(theme.bg_hover, true)),
                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
            },
            listener,
            cx,
        )
        .into_any_element()
    }

    fn render_file_manager_preview_status(
        &self,
        icon: LucideIcon,
        title: String,
        description: Option<String>,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .h(px(520.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(if matches!(icon, LucideIcon::LoaderCircle) {
                self.render_loading_icon(
                    "file-manager-preview-loading",
                    40.0,
                    rgb(self.tokens.ui.text_muted),
                )
            } else {
                Self::render_lucide_icon(icon, 40.0, rgb(self.tokens.ui.text_muted))
            })
            .child(div().text_size(px(FILE_MANAGER_TEXT_SM)).child(
                self.render_selectable_text_scoped(
                    "file-manager-preview-status-title",
                    &title,
                    title.clone(),
                    self.tokens.ui.text_muted,
                    cx,
                ),
            ))
            .when_some(description, |el, description| {
                el.child(
                    div()
                        .max_w(px(520.0))
                        .text_center()
                        .text_size(px(FILE_MANAGER_TEXT_XS))
                        .child(self.render_selectable_text_scoped(
                            "file-manager-preview-status-description",
                            &title,
                            description,
                            self.tokens.ui.text_muted,
                            cx,
                        )),
                )
            })
            .into_any_element()
    }

    fn render_file_manager_preview_text_status(
        &self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .h(px(520.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(FILE_MANAGER_TEXT_SM))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.render_selectable_text_scoped(
                "file-manager-preview-text-status",
                (),
                text.to_string(),
                self.tokens.ui.text_muted,
                cx,
            ))
            .into_any_element()
    }
}

fn preview_icon(preview: &LocalPreview) -> LucideIcon {
    match preview {
        LocalPreview::Document { .. } => LucideIcon::FileText,
        LocalPreview::Markdown { .. }
        | LocalPreview::TextStream {
            language: Some(_), ..
        }
        | LocalPreview::Text {
            language: Some(_), ..
        } => LucideIcon::FileCode,
        LocalPreview::TextStream { .. } => LucideIcon::FileText,
        LocalPreview::Text { .. } => LucideIcon::FileText,
        LocalPreview::Image { .. } => LucideIcon::FileImage,
        LocalPreview::Video { .. } => LucideIcon::FileVideo,
        LocalPreview::Audio { .. } => LucideIcon::FileAudio,
        LocalPreview::Font { .. } => LucideIcon::FileText,
        LocalPreview::Archive { .. } => LucideIcon::FileArchive,
        LocalPreview::TooLarge { .. } | LocalPreview::Unsupported(_) => LucideIcon::HelpCircle,
        LocalPreview::Loading => LucideIcon::LoaderCircle,
        LocalPreview::Error(_) => LucideIcon::AlertCircle,
    }
}

fn format_file_manager_media_time(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();
    let minutes = seconds / 60;
    let seconds = seconds % 60;
    format!("{minutes}:{seconds:02}")
}

fn format_unix_permission_bits(mode: u32) -> String {
    let mut output = String::with_capacity(9);
    for bit in [
        0o400, 0o200, 0o100, 0o040, 0o020, 0o010, 0o004, 0o002, 0o001,
    ] {
        output.push(match bit {
            0o400 | 0o040 | 0o004 => {
                if mode & bit != 0 {
                    'r'
                } else {
                    '-'
                }
            }
            0o200 | 0o020 | 0o002 => {
                if mode & bit != 0 {
                    'w'
                } else {
                    '-'
                }
            }
            _ => {
                if mode & bit != 0 {
                    'x'
                } else {
                    '-'
                }
            }
        });
    }
    output
}

fn file_manager_preview_language_for_name(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        ".bashrc" | ".bash_profile" | ".zshrc" | ".zprofile" | ".profile" | ".env" | ".gitignore"
    ) || lower.ends_with("rc")
    {
        return "bash".to_string();
    }
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "js" => "javascript",
        "jsx" => "jsx",
        "ts" => "typescript",
        "tsx" => "tsx",
        "py" => "python",
        "rs" => "rust",
        "go" => "go",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "cxx" => "cpp",
        "cs" => "csharp",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "kt" => "kotlin",
        "scala" => "scala",
        "sh" | "bash" | "zsh" => "bash",
        "fish" => "fish",
        "ps1" | "psm1" => "powershell",
        "bat" | "cmd" => "batch",
        "sql" => "sql",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" | "sass" => "scss",
        "less" => "less",
        "json" | "json5" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        "md" | "mdx" => "markdown",
        "ini" | "editorconfig" | "terminal" => "ini",
        "diff" | "patch" => "diff",
        "log" => "log",
        _ => "plain",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn local_code_preview_shows_language_notice_and_keeps_files_read_only(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let fixture_dir = directory.path();
        let (root, cx) = cx.add_window_view(|_window, cx| {
            oxideterm_gpui_editor::EditorLanguagePlugins::set_labels(
                "Missing {{language}} language support".into(),
                "Failed to load".into(),
                "Manage".into(),
                "Dismiss".into(),
                cx,
            );
            TestFileManagerRoot(
                test_views(&fixture_dir.join("settings.json"), |_, _| {}, cx).dialog,
            )
        });
        let view = root.read_with(cx, |root, _| root.0.clone());
        let source = "fn main() {}\n";
        let path = fixture_dir.join("missing.rs");
        std::fs::write(&path, source).unwrap();
        let entry = LocalFileEntry {
            name: "missing.rs".into(),
            path: path.to_string_lossy().into_owned(),
            file_type: LocalFileType::File,
            size: source.len() as u64,
            modified: None,
            readonly: false,
            symlink_target: None,
        };
        let large = fixture_dir.join("large.log");
        std::fs::write(&large, vec![b'a'; 512 * 1024]).unwrap();
        let mut large_entry = entry.clone();
        large_entry.name = "large.log".into();
        large_entry.path = large.to_string_lossy().into_owned();
        view.update(cx, |view, cx| {
            view.open_file_manager_preview(large_entry.clone(), cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            let pages = view.file_manager.read(cx).preview_stream.pages.borrow();
            assert_eq!(pages.row(0), Some((Some(1), "a".repeat(1024).as_str())));
            assert!(
                !pages.eof(),
                "the first viewport must not consume the whole log"
            );
        });
        view.update(cx, |view, cx| {
            view.open_file_manager_preview(large_entry, cx);
            view.open_file_manager_preview(entry, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = cx
            .debug_bounds("editor-language-notice")
            .expect("missing Rust support must be visible in local preview");
        assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
        let editor = view.read_with(cx, |view, cx| {
            view.file_manager.read(cx).preview_editor.clone().unwrap()
        });
        editor.update(cx, |editor, cx| editor.insert_text("unexpected edit", cx));
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.buffer().text()),
            source
        );
        let weak = editor.downgrade();
        drop(editor);
        view.update(cx, |view, cx| view.close_file_manager_dialog(cx));
        cx.update(|_, _| {});
        assert!(
            weak.upgrade().is_none(),
            "closing preview releases its editor"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    }
}
