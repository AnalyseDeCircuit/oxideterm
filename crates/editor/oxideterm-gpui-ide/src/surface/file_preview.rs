// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_gpui_ui::ScrollableElement;
use oxideterm_ide_fs::{
    IDE_TEXT_STREAM_PAGE_BYTES, IdePreviewPrepare, IdePreviewTarget, IdeStreamIdentity,
    SQLITE_SNAPSHOT_REQUIRED_KEY, classify_ide_preview, path_prefers_auto_preview,
    path_supports_toggle_preview, write_ide_preview_temp_asset,
};
use oxideterm_local_files::{LocalArchiveInfo, PreviewPages};
use oxideterm_preview::PreviewAssetOwner;

struct IdeTextStreamState {
    location: IdeLocation,
    file_name: String,
    language: String,
    identity: IdeStreamIdentity,
    total_size: u64,
    pages: std::rc::Rc<std::cell::RefCell<PreviewPages>>,
    max_line_chars: usize,
    scroll: UniformListScrollHandle,
    page_seq: u64,
    page_task: Option<Task<()>>,
    page_cancel: Option<tokio::sync::watch::Sender<bool>>,
    error: Option<String>,
    needs_reload: bool,
    request_id: u64,
}

impl IdeTextStreamState {
    fn cancel_in_flight_page(&mut self) {
        if let Some(cancel) = self.page_cancel.take() {
            cancel.send_replace(true);
        }
        self.page_task = None;
        self.page_seq = self.page_seq.wrapping_add(1);
    }
}

impl Drop for IdeTextStreamState {
    fn drop(&mut self) {
        self.cancel_in_flight_page();
    }
}

fn max_utf8_line_chars(bytes: &[u8]) -> usize {
    bytes
        .split(|&b| b == b'\n')
        .map(|line| std::str::from_utf8(line).map_or(line.len(), |s| s.chars().count()))
        .max()
        .unwrap_or(0)
        .min(1024)
}

enum IdeFilePreviewContent {
    Image {
        asset: PreviewAssetOwner,
    },
    Font {
        specimen: Option<std::rc::Rc<oxideterm_gpui_file_manager::FontSpecimen>>,
        font_size: f32,
        scroll: ScrollHandle,
    },
    Archive {
        info: Arc<LocalArchiveInfo>,
        has_entry_compressed: bool,
        is_compressed_archive: bool,
        viewport_width: f32,
        scroll: UniformListScrollHandle,
    },
    TextStream(IdeTextStreamState),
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
        if let Some(pending) = self.desktop.preview_cancels.remove(&tab_id) {
            pending.cancel.send_replace(true);
            self.loading_file_tabs.remove(&tab_id);
            if let Some(key) = pending.location_key {
                self.loading_paths.remove(&key);
            }
        }
        self.desktop.file_previews.remove(&tab_id);
    }

    fn clear_all_file_previews(&mut self) {
        for (tab_id, pending) in self.desktop.preview_cancels.drain() {
            pending.cancel.send_replace(true);
            self.loading_file_tabs.remove(&tab_id);
            if let Some(key) = pending.location_key {
                self.loading_paths.remove(&key);
            } else if let Some(buffer) = self.workspace.buffer(tab_id) {
                self.loading_paths.remove(&buffer.location.stable_key());
            }
        }
        self.desktop.file_previews.clear();
    }

    /// Reconciles active streaming previews after a workspace rename/move so subsequent
    /// chunked reads target the updated path rather than the stale pre-rename path.
    fn reconcile_renamed_file_previews(&mut self) {
        let updated: Vec<(EditorTabId, IdeLocation, String)> = self
            .workspace
            .tabs()
            .iter()
            .map(|tab| (tab.id, tab.location.clone(), tab.title.clone()))
            .collect();
        for (tab_id, new_location, new_title) in updated {
            if let Some(IdeFilePreviewState {
                content: IdeFilePreviewContent::TextStream(stream),
                ..
            }) = self.desktop.file_previews.get_mut(&tab_id)
                && stream.location != new_location
            {
                stream.cancel_in_flight_page();
                stream.location = new_location;
                stream.file_name = new_title;
                if let IdeLocation::Remote { path, .. } = &stream.location {
                    stream.identity.canonical_path = path.clone();
                } else if let IdeLocation::Local { path } = &stream.location {
                    stream.identity.canonical_path = path.to_string_lossy().into_owned();
                }
            }
        }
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

    pub fn active_plugin_preview_view(&self) -> Option<gpui::AnyView> {
        let tab_id = self.active_file_preview_tab()?;
        match &self.desktop.file_previews.get(&tab_id)?.content {
            IdeFilePreviewContent::Plugin { view, .. } => Some(view.clone()),
            _ => None,
        }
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
        let label = match &preview.content {
            IdeFilePreviewContent::TextStream(stream) => stream.language.clone(),
            _ => preview.mime_type.clone(),
        };
        Some((label, format_preview_size(preview.size_bytes)))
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
            IdePreviewTarget::Sqlite | IdePreviewTarget::Font | IdePreviewTarget::Archive => {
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
        self.desktop.preview_cancels.insert(
            tab_id,
            PendingPreviewRequest {
                request_id,
                location_key: Some(key.clone()),
                cancel: cancel_tx,
            },
        );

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
                    .is_some_and(|pending| pending.request_id == request_id);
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
                    Ok(IdePreviewPrepare::Font {
                        mime_type,
                        bytes,
                        size_bytes,
                    }) => {
                        let fallback_name = this
                            .workspace
                            .tabs()
                            .iter()
                            .find(|tab| tab.id == tab_id)
                            .map(|tab| tab.title.clone())
                            .unwrap_or_default();
                        let specimen =
                            oxideterm_gpui_file_manager::FontSpecimen::new(bytes, fallback_name);
                        this.desktop.file_previews.insert(
                            tab_id,
                            IdeFilePreviewState {
                                active: true,
                                toggleable: false,
                                mime_type,
                                size_bytes,
                                content: IdeFilePreviewContent::Font {
                                    specimen,
                                    font_size: 24.0,
                                    scroll: ScrollHandle::new(),
                                },
                            },
                        );
                        this.file_open_errors.remove(&tab_id);
                        this.sync_tab_render_caches(cx);
                    }
                    Ok(IdePreviewPrepare::Archive {
                        mime_type,
                        info,
                        has_entry_compressed,
                        is_compressed_archive,
                        size_bytes,
                    }) => {
                        this.desktop.file_previews.insert(
                            tab_id,
                            IdeFilePreviewState {
                                active: true,
                                toggleable: false,
                                mime_type,
                                size_bytes,
                                content: IdeFilePreviewContent::Archive {
                                    info,
                                    has_entry_compressed,
                                    is_compressed_archive,
                                    viewport_width: 800.0,
                                    scroll: UniformListScrollHandle::new(),
                                },
                            },
                        );
                        this.file_open_errors.remove(&tab_id);
                        this.sync_tab_render_caches(cx);
                    }
                    Ok(IdePreviewPrepare::TextStream {
                        mime_type,
                        language,
                        total_size,
                        first_chunk,
                    }) => {
                        let file_name = this
                            .workspace
                            .tabs()
                            .iter()
                            .find(|tab| tab.id == tab_id)
                            .map(|tab| tab.title.clone())
                            .unwrap_or_default();
                        let max_line_chars = max_utf8_line_chars(&first_chunk.bytes);
                        let identity = first_chunk.identity;
                        let mut pages = PreviewPages::default();
                        let init_error = pages
                            .insert(0, first_chunk.bytes.to_vec(), first_chunk.eof)
                            .err()
                            .map(|_| this.labels.i18n.t("file_preview.failed"));
                        this.desktop.file_previews.insert(
                            tab_id,
                            IdeFilePreviewState {
                                active: true,
                                toggleable: false,
                                mime_type,
                                size_bytes: total_size,
                                content: IdeFilePreviewContent::TextStream(IdeTextStreamState {
                                    location: location.clone(),
                                    file_name,
                                    language,
                                    identity,
                                    total_size,
                                    pages: std::rc::Rc::new(std::cell::RefCell::new(pages)),
                                    max_line_chars,
                                    scroll: UniformListScrollHandle::new(),
                                    page_seq: 0,
                                    page_task: None,
                                    page_cancel: None,
                                    error: init_error,
                                    needs_reload: false,
                                    request_id,
                                }),
                            },
                        );
                        this.file_open_errors.remove(&tab_id);
                        this.sync_tab_render_caches(cx);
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
        if matches!(
            classification.target,
            IdePreviewTarget::Sqlite | IdePreviewTarget::Font | IdePreviewTarget::Archive
        ) {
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
        self.desktop.preview_cancels.insert(
            tab_id,
            PendingPreviewRequest {
                request_id,
                location_key: None,
                cancel: cancel_tx,
            },
        );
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
                    .is_some_and(|pending| pending.request_id == request_id);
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

    fn load_ide_text_stream_page(
        &mut self,
        tab_id: EditorTabId,
        offset: u64,
        cx: &mut Context<Self>,
    ) {
        let (location, identity, request_id, seq, cancel_rx) =
            match self.desktop.file_previews.get_mut(&tab_id) {
                Some(IdeFilePreviewState {
                    content: IdeFilePreviewContent::TextStream(stream),
                    ..
                }) => {
                    // Allow at most one in-flight page read per stream to avoid queueing
                    // redundant network reads during rapid scrolling.
                    if stream.page_task.is_some() || stream.error.is_some() {
                        return;
                    }
                    stream.page_seq = stream.page_seq.wrapping_add(1);
                    let seq = stream.page_seq;
                    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
                    stream.page_cancel = Some(cancel_tx);
                    (
                        stream.location.clone(),
                        stream.identity.clone(),
                        stream.request_id,
                        seq,
                        cancel_rx,
                    )
                }
                _ => return,
            };
        let fs = self.fs.clone();
        let generation = self.generation;
        let jobs = self.file_jobs();
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let result = jobs
                .run(async move {
                    let chunk = fs
                        .read_file_range(
                            location,
                            offset,
                            IDE_TEXT_STREAM_PAGE_BYTES,
                            Some(&identity),
                            cancel_rx,
                        )
                        .await?;
                    let line_chars = max_utf8_line_chars(&chunk.bytes);
                    let bytes = chunk.bytes.to_vec();
                    let eof = chunk.eof;
                    let prepared =
                        tokio::task::spawn_blocking(move || PreviewPages::prepare(bytes, eof))
                            .await
                            .map_err(|error| {
                                IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                            })?
                            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error))?;
                    Ok((prepared, line_chars))
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                let matches = matches!(
                    this.desktop.file_previews.get(&tab_id),
                    Some(IdeFilePreviewState {
                        content: IdeFilePreviewContent::TextStream(stream),
                        ..
                    }) if stream.request_id == request_id && stream.page_seq == seq
                );
                if !matches {
                    return;
                }
                match result {
                    Ok((prepared, line_chars)) => {
                        let insert_failed = if let Some(IdeFilePreviewState {
                            content: IdeFilePreviewContent::TextStream(stream),
                            ..
                        }) = this.desktop.file_previews.get_mut(&tab_id)
                        {
                            stream.page_task = None;
                            stream.page_cancel = None;
                            stream.max_line_chars = stream.max_line_chars.max(line_chars);
                            stream
                                .pages
                                .borrow_mut()
                                .insert_prepared(offset, prepared)
                                .is_err()
                        } else {
                            false
                        };
                        if insert_failed {
                            let conflict_msg = this.file_error_message(&IdeFileError::new(
                                IdeFileErrorKind::Conflict,
                                "Remote file changed during preview",
                            ));
                            if let Some(IdeFilePreviewState {
                                content: IdeFilePreviewContent::TextStream(stream),
                                ..
                            }) = this.desktop.file_previews.get_mut(&tab_id)
                            {
                                stream.error = Some(conflict_msg);
                                stream.needs_reload = true;
                            }
                        }
                    }
                    Err(err) if err.kind == IdeFileErrorKind::Cancelled => {
                        if let Some(IdeFilePreviewState {
                            content: IdeFilePreviewContent::TextStream(stream),
                            ..
                        }) = this.desktop.file_previews.get_mut(&tab_id)
                        {
                            stream.page_task = None;
                            stream.page_cancel = None;
                        }
                    }
                    Err(err) => {
                        let needs_reload = err.kind == IdeFileErrorKind::Conflict;
                        let localized = this.file_error_message(&err);
                        if let Some(IdeFilePreviewState {
                            content: IdeFilePreviewContent::TextStream(stream),
                            ..
                        }) = this.desktop.file_previews.get_mut(&tab_id)
                        {
                            stream.page_task = None;
                            stream.page_cancel = None;
                            stream.error = Some(localized);
                            stream.needs_reload = needs_reload;
                        }
                    }
                }
                cx.notify();
            });
        });

        if let Some(IdeFilePreviewState {
            content: IdeFilePreviewContent::TextStream(stream),
            ..
        }) = self.desktop.file_previews.get_mut(&tab_id)
            && stream.request_id == request_id
            && stream.page_seq == seq
        {
            stream.page_task = Some(task);
        }
    }

    fn render_ide_font_preview(
        &self,
        tab_id: EditorTabId,
        specimen: &Option<std::rc::Rc<oxideterm_gpui_file_manager::FontSpecimen>>,
        font_size: f32,
        scroll: &ScrollHandle,
        mime_type: &str,
        size_bytes: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let hairline = oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false);
        let control_fill = oxideterm_gpui_ui::control_soft_fill_color(&self.tokens);
        let control_hover = oxideterm_gpui_ui::control_soft_hover_color(&self.tokens);
        let control_border = oxideterm_gpui_ui::control_border_color(&self.tokens);
        let Some(specimen) = specimen.clone() else {
            return div()
                .debug_selector(|| "ide-font-preview-error".into())
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .bg(self.ide_editor_content_bg(theme.bg))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(self.labels.i18n.t("fileManager.fontLoadError")),
                )
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("{mime_type} · {}", format_preview_size(size_bytes))),
                )
                .into_any_element();
        };

        let size_button =
            |label: String, active: bool, on_click: Box<dyn Fn(&mut Self, &mut Context<Self>)>| {
                let active_bg = oxideterm_gpui_ui::surface::color_with_alpha(
                    theme.accent,
                    if theme.is_light() { 0x1a } else { 0x28 },
                );
                let active_border =
                    oxideterm_gpui_ui::surface::color_with_alpha(theme.accent, 0x55);
                div()
                    .h(px(24.0))
                    .min_w(px(26.0))
                    .px(px(7.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(if active {
                        active_border
                    } else {
                        control_border
                    })
                    .bg(if active { active_bg } else { control_fill })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .font_features(oxideterm_gpui_ui::typography::tabular_nums_features())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(rgb(if active { theme.accent } else { theme.text }))
                    .when(!active, |el| el.hover(move |s| s.bg(control_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            on_click(this, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(label)
            };

        let toolbar = div()
            .flex_none()
            .w_full()
            .min_w_0()
            .px_4()
            .py(px(8.0))
            .bg(rgb(theme.bg_panel))
            .border_b_1()
            .border_color(hairline)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(size_button(
                        "-".into(),
                        false,
                        Box::new(move |this, cx| {
                            if let Some(IdeFilePreviewState {
                                content: IdeFilePreviewContent::Font { font_size, .. },
                                ..
                            }) = this.desktop.file_previews.get_mut(&tab_id)
                            {
                                *font_size = (*font_size - 4.0).max(12.0);
                                cx.notify();
                            }
                        }),
                    ))
                    .child(
                        div()
                            .min_w(px(46.0))
                            .text_center()
                            .font_family(self.tokens.metrics.markdown_code_font_family)
                            .font_features(oxideterm_gpui_ui::typography::tabular_nums_features())
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text))
                            .child(format!("{font_size:.0}px")),
                    )
                    .child(size_button(
                        "+".into(),
                        false,
                        Box::new(move |this, cx| {
                            if let Some(IdeFilePreviewState {
                                content: IdeFilePreviewContent::Font { font_size, .. },
                                ..
                            }) = this.desktop.file_previews.get_mut(&tab_id)
                            {
                                *font_size = (*font_size + 4.0).min(120.0);
                                cx.notify();
                            }
                        }),
                    ))
                    .children(
                        [16.0_f32, 24.0, 32.0, 48.0, 72.0]
                            .into_iter()
                            .map(|preset| {
                                size_button(
                                    format!("{preset:.0}"),
                                    (font_size - preset).abs() < 0.1,
                                    Box::new(move |this, cx| {
                                        if let Some(IdeFilePreviewState {
                                            content: IdeFilePreviewContent::Font { font_size, .. },
                                            ..
                                        }) = this.desktop.file_previews.get_mut(&tab_id)
                                        {
                                            *font_size = preset;
                                            cx.notify();
                                        }
                                    }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .child(specimen.family.clone()),
            );

        let sample_section = |title: String, text: &'static str, size: f32, line_mult: f32| {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_muted))
                        .child(title),
                )
                .child(specimen.render(text, size, size * line_mult, theme.text))
        };

        let samples = div()
            .id("ide-font-preview-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scrollbar()
            .track_scroll(scroll)
            .p_6()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(28.0))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_alphabet"),
                        "ABCDEFGHIJKLMNOPQRSTUVWXYZ\nabcdefghijklmnopqrstuvwxyz",
                        font_size,
                        1.4,
                    ))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_numbers"),
                        "0123456789\n!@#$%^&*()_+-=[]{}|;:'\",.<>?/\\~`",
                        font_size,
                        1.4,
                    ))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_pangram"),
                        "The quick brown fox jumps over the lazy dog.",
                        font_size,
                        1.4,
                    ))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_cjk"),
                        "天地玄黄，宇宙洪荒。日月盈昃，辰宿列张。\nいろはにほへとちりぬるを\n키스의 고유조건은 입술끼리 만나는 것이다",
                        font_size,
                        1.6,
                    ))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_nerd_icons"),
                        "       󰊤  󰇘  󱁤           ",
                        font_size,
                        1.4,
                    ))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_code"),
                        "fn main() {\n    println!(\"Hello, 世界!\");\n    let x = 42;\n}",
                        (font_size * 0.75).max(12.0),
                        1.6,
                    ))
                    .child(sample_section(
                        self.labels.i18n.t("sftp.preview.font_ligatures"),
                        "-> => == != <= >= && || :: ++ -- ** // /* */ <!-- -->",
                        font_size,
                        1.4,
                    )),
            );

        div()
            .debug_selector(|| "ide-font-preview".into())
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(self.ide_editor_content_bg(theme.bg))
            .child(toolbar)
            .child(samples)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ide_archive_preview(
        &self,
        tab_id: EditorTabId,
        info: &Arc<LocalArchiveInfo>,
        has_entry_compressed: bool,
        is_compressed_archive: bool,
        viewport_width: f32,
        scroll: &UniformListScrollHandle,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let hairline = oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false);
        let row_hover = oxideterm_gpui_ui::control_soft_fill_color(&self.tokens);
        let saved = if is_compressed_archive
            && info.total_size > 0
            && info.compressed_size > 0
            && info.compressed_size <= info.total_size
        {
            Some(
                ((1.0 - (info.compressed_size as f64 / info.total_size as f64)) * 100.0).round()
                    as i64,
            )
        } else {
            None
        };
        let show_modified = viewport_width >= 540.0;
        let show_compressed = has_entry_compressed && viewport_width >= 430.0;
        let view = cx.entity();
        let width_probe = gpui::canvas(
            move |bounds, _, cx| {
                let measured = f32::from(bounds.size.width);
                if measured > 0.0 {
                    view.update(cx, |this, cx| {
                        if let Some(IdeFilePreviewState {
                            content:
                                IdeFilePreviewContent::Archive {
                                    viewport_width: width,
                                    ..
                                },
                            ..
                        }) = this.desktop.file_previews.get_mut(&tab_id)
                            && (*width - measured).abs() > 1.0
                        {
                            *width = measured;
                            cx.notify();
                        }
                    });
                }
            },
            |_, _, _, _| {},
        )
        .flex_none()
        .w_full()
        .h(px(0.0));

        let summary = div()
            .flex_none()
            .w_full()
            .min_w_0()
            .px_4()
            .py(px(8.0))
            .bg(rgb(theme.bg_panel))
            .border_b_1()
            .border_color(hairline)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.0))
            .font_features(oxideterm_gpui_ui::typography::tabular_nums_features())
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(theme.text_muted))
            .child(format!(
                "{} {}",
                info.total_dirs,
                self.labels.i18n.t("fileManager.folders")
            ))
            .child(format!(
                "{} {}",
                info.total_files,
                self.labels.i18n.t("fileManager.files")
            ))
            .child(format!(
                "{}: {}",
                self.labels.i18n.t("fileManager.originalSize"),
                format_preview_size(info.total_size)
            ))
            .when(is_compressed_archive, |bar| {
                bar.child(format!(
                    "{}: {}",
                    self.labels.i18n.t("fileManager.compressedSize"),
                    format_preview_size(info.compressed_size)
                ))
            })
            .when_some(saved.filter(|pct| *pct > 0), |bar, pct| {
                bar.child(
                    div()
                        .text_color(rgb(theme.success))
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!(
                            "{pct}% {}",
                            self.labels.i18n.t("fileManager.saved")
                        )),
                )
            });

        let header = div()
            .flex_none()
            .w_full()
            .h(px(30.0))
            .px_4()
            .border_b_1()
            .border_color(hairline)
            .bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
            .flex()
            .items_center()
            .gap(px(10.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(theme.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.labels.i18n.t("fileManager.name")),
            )
            .child(
                div()
                    .w(px(88.0))
                    .flex_none()
                    .text_right()
                    .child(self.labels.i18n.t("fileManager.size")),
            )
            .when(show_compressed, |row| {
                row.child(
                    div()
                        .w(px(88.0))
                        .flex_none()
                        .text_right()
                        .child(self.labels.i18n.t("fileManager.compressed")),
                )
            })
            .when(show_modified, |row| {
                row.child(
                    div()
                        .w(px(136.0))
                        .flex_none()
                        .text_right()
                        .child(self.labels.i18n.t("fileManager.modified")),
                )
            });

        let entries = Arc::clone(info);
        let tokens = self.tokens;
        let row_height = 28.0_f32;
        let mono_font = self.tokens.metrics.markdown_code_font_family;
        let list = oxideterm_gpui_ui::virtual_list::tauri_virtual_uniform_list(
            "ide-archive-preview-list",
            entries.entries.len(),
            scroll.clone(),
            oxideterm_gpui_ui::virtual_list::TauriVirtualListSpec::new(px(row_height), 8),
            move |range, _window, _cx| {
                range
                    .map(|index| {
                        let entry = &entries.entries[index];
                        let icon = if entry.is_dir {
                            file_icons::folder_icon(&entry.name, false).render(14.0, &tokens)
                        } else {
                            file_icons::file_icon(&entry.name).render(14.0, &tokens)
                        };
                        let modified = entry
                            .modified
                            .map(|[y, m, d, hh, mm, _]| {
                                format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
                            })
                            .unwrap_or_else(|| "—".into());
                        div()
                            .h(px(row_height))
                            .w_full()
                            .px_4()
                            .border_b_1()
                            .border_color(hairline)
                            .hover(move |s| s.bg(row_hover))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_none().child(icon))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(mono_font)
                                            .text_color(rgb(if entry.is_dir {
                                                theme.text_heading
                                            } else {
                                                theme.text
                                            }))
                                            .child(entry.path.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(88.0))
                                    .flex_none()
                                    .text_right()
                                    .font_family(mono_font)
                                    .font_features(
                                        oxideterm_gpui_ui::typography::tabular_nums_features(),
                                    )
                                    .text_color(rgb(theme.text_muted))
                                    .child(if entry.is_dir {
                                        "—".into()
                                    } else {
                                        format_preview_size(entry.size)
                                    }),
                            )
                            .when(show_compressed, |row| {
                                row.child(
                                    div()
                                        .w(px(88.0))
                                        .flex_none()
                                        .text_right()
                                        .font_family(mono_font)
                                        .font_features(
                                            oxideterm_gpui_ui::typography::tabular_nums_features(),
                                        )
                                        .text_color(rgb(theme.text_muted))
                                        .child(if entry.is_dir {
                                            "—".into()
                                        } else {
                                            format_preview_size(entry.compressed_size)
                                        }),
                                )
                            })
                            .when(show_modified, |row| {
                                row.child(
                                    div()
                                        .w(px(136.0))
                                        .flex_none()
                                        .text_right()
                                        .font_family(mono_font)
                                        .font_features(
                                            oxideterm_gpui_ui::typography::tabular_nums_features(),
                                        )
                                        .text_color(rgb(theme.text_muted))
                                        .child(modified),
                                )
                            })
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            },
        );

        div()
            .debug_selector(|| "ide-archive-preview".into())
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(self.ide_editor_content_bg(theme.bg))
            .child(width_probe)
            .child(summary)
            .child(header)
            .child(div().flex_1().min_h_0().min_w_0().child(list))
            .into_any_element()
    }

    fn render_ide_text_stream_preview(
        &self,
        tab_id: EditorTabId,
        stream: &IdeTextStreamState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let hairline = oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false);
        let pages = stream.pages.clone();
        let loaded_rows = pages.borrow().rows();
        let eof = pages.borrow().eof();
        let stream_error = stream.error.clone();
        let row_count = loaded_rows + usize::from(!eof || stream_error.is_some());

        let notice = oxideterm_gpui_editor::detect_language(
            Some(std::path::Path::new(&stream.file_name)),
            pages
                .borrow()
                .row(0)
                .map(|(_, line)| line)
                .unwrap_or_default(),
            cx,
        )
        .and_then(|language| {
            oxideterm_gpui_editor::render_language_plugin_notice(language, &self.tokens, cx)
        });

        let header = div()
            .flex_none()
            .w_full()
            .min_w_0()
            .px_4()
            .py(px(6.0))
            .bg(rgb(theme.bg_panel))
            .border_b_1()
            .border_color(hairline)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(oxideterm_gpui_ui::badge::status_pill(
                        &self.tokens,
                        self.labels.i18n.t("fileManager.readonly"),
                        oxideterm_gpui_ui::badge::StatusPillOptions::new(
                            oxideterm_gpui_ui::badge::StatusTone::Warning,
                        ),
                    ))
                    .child(
                        div()
                            .font_family(self.tokens.metrics.markdown_code_font_family)
                            .font_features(oxideterm_gpui_ui::typography::tabular_nums_features())
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(format_preview_size(stream.total_size)),
                    ),
            )
            .when_some(stream_error.clone(), |bar, _| {
                bar.child(
                    div()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(self.tokens.radii.sm))
                        .border_1()
                        .border_color(oxideterm_gpui_ui::control_border_color(&self.tokens))
                        .bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                        .cursor_pointer()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let reload_location =
                                    match this.desktop.file_previews.get_mut(&tab_id) {
                                        Some(IdeFilePreviewState {
                                            content: IdeFilePreviewContent::TextStream(state),
                                            ..
                                        }) => {
                                            if state.needs_reload {
                                                Some(state.location.clone())
                                            } else {
                                                state.cancel_in_flight_page();
                                                state.error = None;
                                                cx.notify();
                                                None
                                            }
                                        }
                                        _ => None,
                                    };
                                if let Some(location) = reload_location {
                                    this.start_remote_file_preview(
                                        tab_id,
                                        location,
                                        false,
                                        None,
                                        Some(FileOrigin::User),
                                        false,
                                        cx,
                                    );
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .child(self.labels.i18n.t("file_preview.retry")),
                )
            });

        if loaded_rows == 0 && eof && stream_error.is_none() {
            return div()
                .debug_selector(|| "ide-text-stream-preview".into())
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .bg(self.ide_editor_content_bg(theme.bg))
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .text_color(rgb(theme.text_muted))
                        .child(self.labels.i18n.t("fileManager.emptyFile")),
                )
                .into_any_element();
        }

        let font_family: SharedString = self.runtime_settings.editor_font_family.clone().into();
        let font_size = self.runtime_settings.editor_font_size.clamp(10.0, 28.0);
        let row_height = (font_size * self.runtime_settings.editor_line_height.max(1.2)).ceil();
        let tokens = self.tokens;
        let opts = oxideterm_gpui_markdown::MarkdownOptions::from_theme(&self.tokens);
        let language = stream.language.clone();
        let loading_label = self.labels.i18n.t("fileManager.loadingMore");
        let view = cx.weak_entity();
        let request_id = stream.request_id;
        let has_in_flight = stream.page_task.is_some();
        let content_width =
            (96.0 + (stream.max_line_chars.min(1024) as f32) * (font_size * 0.65)).max(640.0);
        let list = oxideterm_gpui_ui::virtual_list::tauri_virtual_uniform_list(
            "ide-text-stream-preview-list",
            row_count.max(1),
            stream.scroll.clone(),
            oxideterm_gpui_ui::virtual_list::TauriVirtualListSpec::new(px(row_height), 12),
            move |range, _window, cx| {
                let lines = pages.borrow();
                if stream_error.is_none()
                    && !has_in_flight
                    && let Some(offset) = lines.request(range.clone())
                {
                    let pending_pages = pages.clone();
                    let requested_range = range.clone();
                    let view = view.clone();
                    cx.defer(move |cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(IdeFilePreviewState {
                                content: IdeFilePreviewContent::TextStream(s),
                                ..
                            }) = this.desktop.file_previews.get(&tab_id)
                                && s.request_id == request_id
                                && std::rc::Rc::ptr_eq(&s.pages, &pending_pages)
                                && pending_pages.borrow().request(requested_range.clone())
                                    == Some(offset)
                            {
                                this.load_ide_text_stream_page(tab_id, offset, cx);
                            }
                        });
                    });
                }
                let gutter_color =
                    oxideterm_gpui_ui::surface::color_with_alpha(theme.text_muted, 0xb0);
                range
                    .map(|index| {
                        let Some((line_number, line)) = lines.row(index) else {
                            let msg = stream_error
                                .clone()
                                .unwrap_or_else(|| loading_label.clone());
                            return div()
                                .h(px(row_height))
                                .w_full()
                                .px_4()
                                .flex()
                                .items_center()
                                .font_family(font_family.clone())
                                .text_size(px(font_size))
                                .line_height(px(row_height))
                                .text_color(rgb(theme.text_muted))
                                .child(msg)
                                .into_any_element();
                        };
                        let content: AnyElement = if language != "text"
                            && language != "plain"
                            && let Some((text, runs)) =
                                oxideterm_gpui_markdown::highlight::highlight_code_for_theme(
                                    &language, line, &tokens, &opts,
                                ) {
                            gpui::StyledText::new(text)
                                .with_runs(runs)
                                .into_any_element()
                        } else {
                            SharedString::from(line.to_owned()).into_any_element()
                        };
                        div()
                            .h(px(row_height))
                            .w_full()
                            .pr_4()
                            .flex()
                            .flex_row()
                            .items_center()
                            .font_family(font_family.clone())
                            .text_size(px(font_size))
                            .line_height(px(row_height))
                            .text_color(rgb(theme.text))
                            .child(
                                div()
                                    .w(px(64.0))
                                    .flex_none()
                                    .pr_3()
                                    .text_right()
                                    .font_features(
                                        oxideterm_gpui_ui::typography::tabular_nums_features(),
                                    )
                                    .text_color(gutter_color)
                                    .child(line_number.map(|n| n.to_string()).unwrap_or_default()),
                            )
                            .child(div().min_w_0().whitespace_nowrap().child(content))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            },
        );

        div()
            .debug_selector(|| "ide-text-stream-preview".into())
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(self.ide_editor_content_bg(theme.bg))
            .child(header)
            .children(notice)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_x_scrollbar()
                    .child(div().h_full().w(px(content_width)).min_w_full().child(list)),
            )
            .into_any_element()
    }

    fn render_active_file_preview(
        &self,
        tab_id: EditorTabId,
        cx: &mut Context<Self>,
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
            IdeFilePreviewContent::Font {
                specimen,
                font_size,
                scroll,
            } => self.render_ide_font_preview(
                tab_id,
                specimen,
                *font_size,
                scroll,
                &preview.mime_type,
                preview.size_bytes,
                cx,
            ),
            IdeFilePreviewContent::Archive {
                info,
                has_entry_compressed,
                is_compressed_archive,
                viewport_width,
                scroll,
            } => self.render_ide_archive_preview(
                tab_id,
                info,
                *has_entry_compressed,
                *is_compressed_archive,
                *viewport_width,
                scroll,
                cx,
            ),
            IdeFilePreviewContent::TextStream(stream) => {
                self.render_ide_text_stream_preview(tab_id, stream, cx)
            }
            IdeFilePreviewContent::Plugin { view, .. } => div()
                .debug_selector(|| "ide-plugin-preview".into())
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .bg(self.ide_editor_content_bg(theme.bg))
                .child(div().flex_1().min_h_0().w_full().child(view.clone()))
                .into_any_element(),
        }
    }
}
