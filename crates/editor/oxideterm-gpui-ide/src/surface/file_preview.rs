// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_ide_fs::{
    IdePreviewPrepare, IdePreviewTarget, SQLITE_SNAPSHOT_REQUIRED_KEY, classify_ide_preview,
    path_prefers_auto_preview, path_supports_toggle_preview, write_ide_preview_temp_asset,
};
use oxideterm_preview::PreviewAssetOwner;

enum IdeFilePreviewContent {
    Image {
        asset: PreviewAssetOwner,
    },
    Plugin {
        view: gpui::AnyView,
        update_appearance: std::rc::Rc<dyn Fn(ThemeTokens, oxideterm_i18n::I18n, &mut App)>,
        _asset: PreviewAssetOwner,
    },
}

struct IdeFilePreviewState {
    active: bool,
    toggleable: bool,
    mime_type: String,
    size_bytes: u64,
    content: IdeFilePreviewContent,
}

fn format_preview_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MIB {
        format!("{:.1} KiB", bytes as f64 / KIB)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB)
    }
}

impl IdeSurface {
    pub fn set_preview_bridge(&mut self, bridge: Option<IdePreviewBridge>) {
        self.desktop.preview_bridge = bridge;
    }

    fn clear_tab_preview(&mut self, tab_id: EditorTabId) {
        if let Some((_, cancel)) = self.desktop.preview_cancels.remove(&tab_id) {
            cancel.send_replace(true);
        }
        self.desktop.file_previews.remove(&tab_id);
    }

    fn clear_all_file_previews(&mut self) {
        for (tab_id, (_, cancel)) in self.desktop.preview_cancels.drain() {
            cancel.send_replace(true);
            self.loading_file_tabs.remove(&tab_id);
            if let Some(buffer) = self.workspace.buffer(tab_id) {
                self.loading_paths.remove(&buffer.location.stable_key());
            }
        }
        self.desktop.file_previews.clear();
    }

    fn update_open_preview_appearances(&self, cx: &mut App) {
        for preview in self.desktop.file_previews.values() {
            if let IdeFilePreviewContent::Plugin {
                update_appearance, ..
            } = &preview.content
            {
                (update_appearance)(self.tokens, self.labels.i18n.clone(), cx);
            }
        }
    }

    fn active_file_preview_tab(&self) -> Option<EditorTabId> {
        self.workspace.active_tab().filter(|tab_id| {
            self.desktop
                .file_previews
                .get(tab_id)
                .is_some_and(|preview| preview.active)
        })
    }

    fn is_file_preview_active(&self) -> bool {
        self.active_file_preview_tab().is_some()
    }

    fn is_preview_only_tab(&self, tab_id: EditorTabId) -> bool {
        self.desktop.file_previews.contains_key(&tab_id) && !self.editors.contains_key(&tab_id)
    }

    fn extra_plugin_preview_mime(&self, path: &str, cx: &App) -> Option<String> {
        self.desktop
            .preview_bridge
            .as_ref()
            .and_then(|bridge| (bridge.plugin_mime_for_path)(path, cx))
    }

    fn has_plugin_provider_for_mime(&self, mime: &str, cx: &App) -> bool {
        self.desktop
            .preview_bridge
            .as_ref()
            .is_some_and(|bridge| (bridge.has_plugin_provider)(mime, cx))
    }

    fn tab_remote_path(&self, tab_id: EditorTabId) -> Option<String> {
        self.workspace
            .tabs()
            .iter()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| match &tab.location {
                IdeLocation::Remote { path, .. } => Some(path.clone()),
                IdeLocation::Local { path } => Some(path.to_string_lossy().into_owned()),
            })
    }

    fn active_toggleable_preview_tab(&self, cx: &App) -> Option<(EditorTabId, bool)> {
        let tab_id = self.workspace.active_tab()?;
        if self.is_markdown_tab(tab_id) {
            return None;
        }
        if let Some(preview) = self.desktop.file_previews.get(&tab_id) {
            return preview.toggleable.then_some((tab_id, preview.active));
        }
        if !self.editors.contains_key(&tab_id) {
            return None;
        }
        let path = self.tab_remote_path(tab_id)?;
        let extra = self.extra_plugin_preview_mime(&path, cx);
        path_supports_toggle_preview(&path, extra.as_deref()).then_some((tab_id, false))
    }

    fn active_file_preview_status(&self) -> Option<(String, String)> {
        let tab_id = self.active_file_preview_tab()?;
        let preview = self.desktop.file_previews.get(&tab_id)?;
        Some((
            preview.mime_type.clone(),
            format_preview_size(preview.size_bytes),
        ))
    }

    fn build_inline_preview_state(
        &self,
        target: IdePreviewTarget,
        asset: PreviewAssetOwner,
        size_bytes: u64,
        toggleable: bool,
        cx: &mut Context<Self>,
    ) -> Result<IdeFilePreviewState, IdeFileError> {
        let mime_type = asset.mime_type().to_string();
        let content = match target {
            IdePreviewTarget::Image => IdeFilePreviewContent::Image { asset },
            IdePreviewTarget::PluginDocument => {
                let Some(bridge) = self.desktop.preview_bridge.as_ref() else {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::Unsupported,
                        self.labels.preview_unsupported.clone(),
                    ));
                };
                let (view, update_appearance) = (bridge.create_plugin_preview)(
                    asset.clone(),
                    self.tokens,
                    self.labels.i18n.clone(),
                    cx,
                );
                IdeFilePreviewContent::Plugin {
                    view,
                    update_appearance,
                    _asset: asset,
                }
            }
            IdePreviewTarget::Sqlite => {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    self.labels.preview_unsupported.clone(),
                ));
            }
        };
        Ok(IdeFilePreviewState {
            active: true,
            toggleable,
            mime_type,
            size_bytes,
            content,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn start_remote_file_preview(
        &mut self,
        tab_id: EditorTabId,
        location: IdeLocation,
        force_preview: bool,
        fallback_error: Option<IdeFileError>,
        source: Option<FileOrigin>,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        self.clear_tab_preview(tab_id);
        self.file_open_errors.remove(&tab_id);
        self.loading_file_tabs.insert(tab_id);
        let key = location.stable_key();
        self.loading_paths.insert(key.clone());

        self.desktop.next_preview_request_id = self.desktop.next_preview_request_id.wrapping_add(1);
        let request_id = self.desktop.next_preview_request_id;
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let (progress_tx, _progress_rx) = tokio::sync::watch::channel((0u64, 0u64));
        self.desktop
            .preview_cancels
            .insert(tab_id, (request_id, cancel_tx));

        let extra_plugin_mime =
            remote_path(&location).and_then(|path| self.extra_plugin_preview_mime(path, cx));
        let max_preview_size = self.runtime_settings.preview_max_size_bytes;
        let fs = self.fs.clone();
        let generation = self.generation;
        let jobs = self.file_jobs();
        let audit_request = FileRequest::capture(source);
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let result = jobs
                .run({
                    let location = location.clone();
                    async move {
                        let task = fs.prepare_preview(
                            location,
                            max_preview_size,
                            force_preview,
                            extra_plugin_mime,
                            cancel_rx,
                            progress_tx,
                        );
                        audit_request.run(task).await
                    }
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                let finalize_restore = |this: &mut Self, cx: &mut Context<Self>| {
                    if restore {
                        this.pending_reconnect_restore_files_remaining = this
                            .pending_reconnect_restore_files_remaining
                            .saturating_sub(1);
                        this.finish_pending_reconnect_file_restore_if_needed(cx);
                    }
                };

                if this.generation != generation {
                    finalize_restore(this, cx);
                    return;
                }
                let is_current = this
                    .desktop
                    .preview_cancels
                    .get(&tab_id)
                    .is_some_and(|(id, _)| *id == request_id);
                if !is_current {
                    finalize_restore(this, cx);
                    return;
                }
                this.desktop.preview_cancels.remove(&tab_id);
                this.loading_paths.remove(&key);
                this.loading_file_tabs.remove(&tab_id);

                let tab_still_matches = this
                    .workspace
                    .buffer(tab_id)
                    .is_some_and(|current| current.location == location);
                if !tab_still_matches {
                    finalize_restore(this, cx);
                    cx.notify();
                    return;
                }

                match result {
                    Ok(IdePreviewPrepare::OpenAsText) => {
                        // Never overwrite an already-open editor with a preview fallback.
                        if this.editors.contains_key(&tab_id) {
                            this.last_error = Some(this.labels.preview_unsupported.clone());
                        } else if let Some(error) = fallback_error {
                            this.pending_search_queries.remove(&tab_id);
                            this.file_open_errors.insert(tab_id, error);
                        } else {
                            this.start_remote_text_open(tab_id, location, source, restore, cx);
                            return;
                        }
                    }
                    Ok(IdePreviewPrepare::Inline {
                        target,
                        asset,
                        size_bytes,
                    }) => {
                        let toggleable = this.editors.contains_key(&tab_id);
                        match this
                            .build_inline_preview_state(target, asset, size_bytes, toggleable, cx)
                        {
                            Ok(preview) => {
                                this.desktop.file_previews.insert(tab_id, preview);
                                this.file_open_errors.remove(&tab_id);
                                this.sync_tab_render_caches(cx);
                            }
                            Err(error) => {
                                this.file_open_errors.insert(tab_id, error);
                            }
                        }
                    }
                    Ok(IdePreviewPrepare::SqliteSnapshot {
                        snapshot_dir,
                        local_path,
                        file_name,
                        ..
                    }) => {
                        let is_shell_ide = this.is_shell_ide();
                        this.close_tab(tab_id, cx);
                        cx.emit(IdeSurfaceEvent::OpenSqliteSnapshot {
                            snapshot_dir,
                            local_path,
                            file_name,
                            is_shell_ide,
                        });
                    }
                    Err(error) if error.kind == IdeFileErrorKind::Cancelled => {}
                    Err(error) => {
                        if !this.editors.contains_key(&tab_id) {
                            this.pending_search_queries.remove(&tab_id);
                            this.file_open_errors.insert(tab_id, error);
                        } else {
                            this.last_error = Some(this.file_error_message(&error));
                        }
                    }
                }
                finalize_restore(this, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn open_tree_entry_as_preview(&mut self, location: IdeLocation, cx: &mut Context<Self>) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let key = location.stable_key();
        if self.loading_paths.contains(&key) {
            return;
        }
        let existing = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.location == location)
            .map(|tab| tab.id);
        self.autosave_before_switch(existing, cx);
        if let Some(tab_id) = existing {
            let _ = self.workspace.set_active_tab(tab_id);
            if self.is_markdown_tab(tab_id) && self.editors.contains_key(&tab_id) {
                self.markdown_previews.entry(tab_id).or_default().editing = false;
                self.sync_tab_render_caches(cx);
                cx.notify();
                return;
            }
            if let Some(preview) = self.desktop.file_previews.get_mut(&tab_id) {
                preview.active = true;
                self.sync_tab_render_caches(cx);
                cx.notify();
                return;
            }
            if self.editors.contains_key(&tab_id) {
                // Never reload an already-open text editor over the network (protects unsaved edits).
                if !self.start_editor_tab_preview_materialization(tab_id, cx) {
                    self.last_error = Some(self.labels.preview_unsupported.clone());
                }
                cx.notify();
                return;
            }
            self.start_remote_file_preview(
                tab_id,
                location,
                true,
                None,
                Some(FileOrigin::User),
                false,
                cx,
            );
            return;
        }

        let tab_id = match self.workspace.open_file(
            location.clone(),
            String::new(),
            SavedFileVersion::unknown(),
        ) {
            Ok(oxideterm_ide_core::OpenFileOutcome::Opened(tab_id))
            | Ok(oxideterm_ide_core::OpenFileOutcome::Reused(tab_id)) => tab_id,
            Err(error) => {
                self.last_error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.sync_tab_render_caches(cx);
        self.start_remote_file_preview(
            tab_id,
            location,
            true,
            None,
            Some(FileOrigin::User),
            false,
            cx,
        );
    }

    /// Materializes an already-open text editor buffer into a preview asset off the UI thread,
    /// respecting the configured preview size limit and stripping private keys from PEM files.
    fn start_editor_tab_preview_materialization(
        &mut self,
        tab_id: EditorTabId,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_editor_to_workspace(tab_id, cx);
        let Some(path) = self.tab_remote_path(tab_id) else {
            return false;
        };
        let Some(buffer) = self.workspace.buffer(tab_id) else {
            return false;
        };
        let size_bytes = buffer.text.len() as u64;
        if size_bytes > self.runtime_settings.preview_max_size_bytes {
            self.last_error = Some(self.labels.file_too_large.clone());
            return true;
        }
        let mut prefix = zeroize::Zeroizing::new(Vec::with_capacity(buffer.text.len().min(8192)));
        for chunk in buffer.text.chunks() {
            let remaining = 8192usize.saturating_sub(prefix.len());
            if remaining == 0 {
                break;
            }
            let chunk_bytes = chunk.as_bytes();
            prefix.extend_from_slice(&chunk_bytes[..chunk_bytes.len().min(remaining)]);
        }
        let extra = self.extra_plugin_preview_mime(&path, cx);
        let Some(classification) = classify_ide_preview(&path, &prefix, extra.as_deref()) else {
            return false;
        };
        if classification.target == IdePreviewTarget::Sqlite {
            return false;
        }
        if classification.target == IdePreviewTarget::PluginDocument
            && !self.has_plugin_provider_for_mime(&classification.mime_type, cx)
        {
            self.last_error = Some(self.labels.i18n.t("file_preview.plugin_required"));
            return true;
        }

        let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(buffer.text.len()));
        for chunk in buffer.text.chunks() {
            bytes.extend_from_slice(chunk.as_bytes());
        }
        let target = classification.target;
        let mime_type = classification.mime_type;
        self.desktop.next_preview_request_id = self.desktop.next_preview_request_id.wrapping_add(1);
        let request_id = self.desktop.next_preview_request_id;
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        self.desktop
            .preview_cancels
            .insert(tab_id, (request_id, cancel_tx));
        let generation = self.generation;
        let jobs = self.file_jobs();

        cx.spawn(async move |weak, cx| {
            let result = jobs
                .run(async move {
                    if *cancel_rx.borrow() {
                        return Err(IdeFileError::new(
                            IdeFileErrorKind::Cancelled,
                            "Preview cancelled",
                        ));
                    }
                    tokio::task::spawn_blocking(move || {
                        write_ide_preview_temp_asset(&path, &bytes, mime_type, target)
                    })
                    .await
                    .map_err(|error| {
                        IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                    })?
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                let is_current = this
                    .desktop
                    .preview_cancels
                    .get(&tab_id)
                    .is_some_and(|(id, _)| *id == request_id);
                if !is_current {
                    return;
                }
                this.desktop.preview_cancels.remove(&tab_id);
                if !this.editors.contains_key(&tab_id) {
                    return;
                }
                match result {
                    Ok(asset) => {
                        match this.build_inline_preview_state(target, asset, size_bytes, true, cx) {
                            Ok(preview) => {
                                this.desktop.file_previews.insert(tab_id, preview);
                                this.sync_tab_render_caches(cx);
                            }
                            Err(error) => {
                                this.last_error = Some(error.message);
                            }
                        }
                    }
                    Err(error) if error.kind == IdeFileErrorKind::Cancelled => {}
                    Err(error) => {
                        this.last_error = Some(error.message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    fn toggle_file_preview_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tab_id, currently_previewing)) = self.active_toggleable_preview_tab(cx) else {
            return;
        };
        if currently_previewing {
            self.clear_tab_preview(tab_id);
            self.sync_tab_render_caches(cx);
            if let Some(editor) = self.editors.get(&tab_id) {
                window.focus(&editor.focus_handle(cx), cx);
            }
            cx.notify();
            return;
        }
        if self.start_editor_tab_preview_materialization(tab_id, cx) {
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn render_file_preview_toggle(&self, preview: bool, cx: &mut Context<Self>) -> AnyElement {
        let label = if preview {
            self.labels.markdown_edit.clone()
        } else {
            self.labels.preview.clone()
        };
        let tokens = self.tokens;
        div()
            .flex_none()
            .px_1()
            .child(
                icon_button(
                    &tokens,
                    self.icon(
                        if preview {
                            "lucide/pencil.svg"
                        } else {
                            "lucide/eye.svg"
                        },
                        IDE_TREE_TOOLBAR_ICON_SIZE,
                        tokens.ui.text_muted,
                    ),
                    IconButtonOptions::compact(IDE_TREE_TOOLBAR_BUTTON_SIZE),
                )
                .id("ide-file-preview-toggle")
                .debug_selector(|| "ide-file-preview-toggle".into())
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.toggle_file_preview_mode(window, cx);
                        cx.stop_propagation();
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_preview_download_button(
        &self,
        tab_id: EditorTabId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.id == tab_id)
            .filter(|tab| matches!(tab.location, IdeLocation::Remote { .. }))
            .cloned()?;
        if !self.remote_actions_ready() || self.desktop.transfer.is_some() {
            return None;
        }
        let tokens = self.tokens;
        let label = self.labels.download.clone();
        let location = tab.location;
        let name = tab.title;
        Some(
            div()
                .flex_none()
                .px_1()
                .child(
                    icon_button(
                        &tokens,
                        self.icon(
                            "lucide/download.svg",
                            IDE_TREE_TOOLBAR_ICON_SIZE,
                            tokens.ui.text_muted,
                        ),
                        IconButtonOptions::compact(IDE_TREE_TOOLBAR_BUTTON_SIZE),
                    )
                    .id("ide-file-preview-download")
                    .debug_selector(|| "ide-file-preview-download".into())
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.pick_transfer_file(
                                TreeContextMenu {
                                    location: location.clone(),
                                    is_directory: false,
                                    name: name.clone(),
                                    x: 0.0,
                                    y: 0.0,
                                },
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ),
                )
                .into_any_element(),
        )
    }

    fn render_active_file_preview(
        &self,
        tab_id: EditorTabId,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(preview) = self.desktop.file_previews.get(&tab_id) else {
            return div().into_any_element();
        };
        let theme = self.tokens.ui;
        match &preview.content {
            IdeFilePreviewContent::Image { asset } => {
                let fallback = self.labels.preview_unsupported.clone();
                let text_size = self.tokens.metrics.ui_text_sm;
                let source = asset.path().to_path_buf();
                let image = gpui::img(source)
                    .max_w_full()
                    .max_h_full()
                    .object_fit(gpui::ObjectFit::Contain)
                    .with_fallback(move || {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(text_size))
                            .text_color(rgb(theme.text_muted))
                            .child(fallback.clone())
                            .into_any_element()
                    })
                    .into_any_element();
                div()
                    .debug_selector(|| "ide-image-preview".into())
                    .size_full()
                    .min_h_0()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(self.ide_editor_content_bg(theme.bg))
                    .child(
                        gpui::image_cache(gpui::retain_recent("ide-preview-image", 0))
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(image),
                    )
                    .into_any_element()
            }
            IdeFilePreviewContent::Plugin { view, .. } => div()
                .debug_selector(|| "ide-plugin-preview".into())
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .bg(self.ide_editor_content_bg(theme.bg))
                .child(view.clone())
                .into_any_element(),
        }
    }
}
