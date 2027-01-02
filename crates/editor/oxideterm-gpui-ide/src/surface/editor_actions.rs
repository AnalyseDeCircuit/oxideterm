impl IdeSurface {
    /// Returns the surface-owned filesystem scope for host-mediated AI actions.
    /// The caller must still validate its own runtime capability before use.
    #[cfg(not(target_family = "wasm"))]
    pub fn ai_owner_file_system(&self) -> NodeAgentIdeFileSystem {
        self.fs.clone()
    }

    pub fn project_root_path(&self) -> Option<String> {
        self.root_path.clone()
    }

    pub fn active_editor_tab_id(&self) -> Option<String> {
        // AI target discovery follows Tauri's IDE store shape, where tabId is
        // the active editor tab id rather than the outer application tab id.
        self.workspace
            .active_tab()
            .map(|tab_id| tab_id.0.to_string())
    }

    pub fn open_file_paths(&self) -> Vec<String> {
        self.workspace
            .tabs()
            .iter()
            .filter_map(|tab| match &tab.location {
                IdeLocation::Remote { path, .. } => Some(path.clone()),
                IdeLocation::Local { .. } => None,
            })
            .collect()
    }

    pub fn ai_context_snapshot(&self) -> Option<IdeAiContextSnapshot> {
        let project_root = self.root_path.clone()?;
        let project_name = Path::new(&project_root)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(project_root.as_str())
            .to_string();
        let active_tab_id = self.workspace.active_tab();
        let active_tab = active_tab_id
            .and_then(|tab_id| self.workspace.tabs().iter().find(|tab| tab.id == tab_id));
        let active_file = active_tab.and_then(|tab| match &tab.location {
            IdeLocation::Remote { path, .. } => Some(path.clone()),
            IdeLocation::Local { .. } => None,
        });
        let open_tab_paths = self.open_file_paths();
        let buffer = active_tab_id.and_then(|tab_id| self.workspace.buffer(tab_id));
        let is_dirty = buffer.is_some_and(|buffer| buffer.is_dirty());
        let active_language = active_tab
            .and_then(|tab| {
                buffer.and_then(|buffer| language_for_location(&tab.location, &buffer.text))
            })
            .map(|language| format!("{language:?}"));
        let (code_snippet, snippet_start_line) = buffer
            .map(|buffer| ai_code_snippet_around_start(&buffer.text))
            .unwrap_or((None, 1));
        Some(IdeAiContextSnapshot {
            project_root,
            project_name,
            git_branch: self.git_branch.clone(),
            active_file,
            active_language,
            is_dirty,
            open_tab_count: self.workspace.tabs().len(),
            open_tab_paths,
            code_snippet,
            snippet_start_line,
        })
    }

    pub fn plugin_snapshot(&self) -> Option<IdePluginSnapshot> {
        let (node_id, root_path) = match self.workspace.project_root()? {
            IdeLocation::Remote { node_id, path } => (node_id.clone(), path.clone()),
            IdeLocation::Local { .. } => return None,
        };
        let open_files = self
            .workspace
            .tabs()
            .iter()
            .map(|tab| {
                // Tauri exposes tab metadata only; native keeps file text inside
                // buffers and projects just language/dirty state into this API.
                let buffer = self.workspace.buffer(tab.id);
                let language = buffer
                    .and_then(|buffer| language_for_location(&tab.location, &buffer.text))
                    .map(|language| format!("{language:?}"))
                    .unwrap_or_default();
                IdePluginFileSnapshot {
                    path: ide_plugin_file_path(&tab.location),
                    name: tab.title.clone(),
                    language,
                    is_dirty: buffer.is_some_and(|buffer| buffer.is_dirty()),
                    is_active: self.workspace.active_tab() == Some(tab.id),
                    is_pinned: tab.is_pinned,
                }
            })
            .collect::<Vec<_>>();
        let active_file = open_files.iter().find(|file| file.is_active).cloned();
        Some(IdePluginSnapshot {
            project: IdePluginProjectSnapshot {
                node_id,
                root_path,
                name: self.workspace.project_title()?.to_owned(),
                is_git_repo: self.git_branch.is_some(),
                git_branch: self.git_branch.clone(),
            },
            open_files,
            active_file,
        })
    }

    pub fn retry_open_project(&mut self, cx: &mut Context<Self>) {
        let Some(node_id) = self.node_id.clone() else {
            return;
        };
        let Some(root_path) = self.root_path.clone() else {
            return;
        };
        self.open_remote_project(node_id, root_path, cx);
    }

    pub fn refresh_project_tree_root(&mut self, cx: &mut Context<Self>) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let Some(node_id) = self.node_id.clone() else {
            return;
        };
        let Some(root_path) = self.root_path.clone() else {
            return;
        };
        self.load_directory(IdeLocation::remote(node_id, root_path), None, cx);
    }

    /// Opens a remote file through the surface's existing NodeRouter-backed project.
    pub fn plugin_open_remote_file(&mut self, path: String, cx: &mut Context<Self>) -> bool {
        let Some(node_id) = self.node_id.clone() else {
            return false;
        };
        self.open_remote_file(
            IdeLocation::remote(node_id, path),
            Some(FileOrigin::Plugin),
            cx,
        );
        true
    }

    /// Replaces the active editor buffer while preserving IDE dirty/save ownership.
    pub fn plugin_replace_active_text(&mut self, text: String, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.replace_text_external(text, cx));
        true
    }

    /// Inserts text at the active editor selection using the normal editor transaction path.
    pub fn plugin_insert_active_text(&mut self, text: String, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.insert_text(text, cx));
        true
    }

    /// Saves the active buffer through the existing remote-file conflict checks.
    pub fn plugin_save_active(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab_id) = self.workspace.active_tab() else {
            return false;
        };
        if !self.editors.contains_key(&tab_id) {
            return false;
        }
        self.save_tab_with_source(tab_id, FileOrigin::Plugin, cx);
        true
    }

    /// Closes a file through the normal dirty-buffer confirmation path.
    pub fn plugin_close_remote_file(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let Some(tab_id) = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| matches!(&tab.location, IdeLocation::Remote { path: tab_path, .. } if tab_path == path))
            .map(|tab| tab.id)
        else {
            return false;
        };
        self.close_tab(tab_id, cx);
        true
    }

    pub fn copy_active_editor_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(picker) = &self.quick_open {
            picker
                .input
                .update(cx, |input, cx| input.copy_selection_to_clipboard(cx));
            return true;
        }
        #[cfg(not(target_family = "wasm"))]
        if self.is_file_preview_active() {
            return true;
        }
        if self.is_markdown_preview() {
            self.copy_markdown_selection(cx);
            return true;
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        // Workspace edit actions are routed at the IDE surface boundary so the
        // outer app does not need to know which editor tab currently owns focus.
        editor.update(cx, |editor, cx| editor.copy_selection_to_clipboard(cx))
    }

    pub fn cut_active_editor_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(picker) = &self.quick_open {
            picker
                .input
                .update(cx, |input, cx| input.cut_selection_to_clipboard(cx));
            return true;
        }
        #[cfg(not(target_family = "wasm"))]
        if self.is_file_preview_active() {
            return true;
        }
        if self.is_markdown_preview() {
            return true;
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.cut_selection_to_clipboard(cx))
    }

    pub fn paste_into_active_editor(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(picker) = &self.quick_open {
            picker
                .input
                .update(cx, |input, cx| input.paste_from_clipboard(cx));
            return true;
        }
        #[cfg(not(target_family = "wasm"))]
        if self.is_file_preview_active() {
            return true;
        }
        if self.is_markdown_preview() {
            return true;
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| {
            editor.paste_from_clipboard(cx);
            true
        })
    }

    pub fn select_all_in_active_editor(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(picker) = &self.quick_open {
            picker.input.update(cx, |input, cx| input.select_all(cx));
            return true;
        }
        #[cfg(not(target_family = "wasm"))]
        if self.is_file_preview_active() {
            return true;
        }
        if self.is_markdown_preview() {
            self.select_all_markdown(cx);
            return true;
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| {
            editor.select_all(cx);
            true
        })
    }

    pub fn open_active_editor_search(&mut self, cx: &mut Context<Self>) -> bool {
        if self.quick_open.is_some() {
            return true;
        }
        if let Some(tab_id) = self.workspace.active_tab() {
            self.show_markdown_source(tab_id, cx);
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.open_search(cx))
    }

    pub fn select_next_active_editor_search_match(&mut self, cx: &mut Context<Self>) -> bool {
        if self.quick_open.is_some() || self.is_markdown_preview() {
            return true;
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.select_next_find_match(cx));
        true
    }

    pub fn select_previous_active_editor_search_match(&mut self, cx: &mut Context<Self>) -> bool {
        if self.quick_open.is_some() || self.is_markdown_preview() {
            return true;
        }
        let Some(editor) = self.active_editor() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.select_previous_find_match(cx));
        true
    }

    pub fn restore_snapshot(&mut self, snapshot: WorkspaceSnapshot, cx: &mut Context<Self>) {
        let node_id = match &snapshot.project.root {
            IdeLocation::Remote { node_id, .. } => node_id.clone(),
            IdeLocation::Local { .. } => return,
        };
        let root_path = match &snapshot.project.root {
            IdeLocation::Remote { path, .. } => path.clone(),
            IdeLocation::Local { .. } => return,
        };
        let buffers = snapshot.buffers.clone();
        let result = self.workspace.restore_snapshot(snapshot);
        if !matches!(
            result,
            oxideterm_ide_core::RestoreSnapshotResult::Restored { .. }
        ) {
            return;
        }

        self.reset_quick_open();
        self.tab_close_batch = None;
        self.node_id = Some(node_id);
        self.root_path = Some(root_path);
        self.load_state = IdeLoadState::Ready;
        self.editors.clear();
        self.markdown_previews.clear();
        #[cfg(not(target_family = "wasm"))]
        self.clear_all_file_previews();
        self.loading_file_tabs.clear();
        self.file_open_errors.clear();
        self.pending_saves.clear();
        for buffer in buffers {
            self.create_editor(buffer.tab_id, &buffer.location, buffer.text.clone(), cx);
        }
        #[cfg(not(target_family = "wasm"))]
        self.resume_agent_sampling(cx);
        cx.notify();
    }

    fn apply_project_open(&mut self, result: ProjectOpenResult, cx: &mut Context<Self>) {
        let root = result.root.clone();
        self.workspace.open_project(root.clone(), result.title);
        let _ = self.workspace.set_tree_expanded(&root, true);
        let _ = self.workspace.set_tree_children(root, result.children);
        self.node_id = Some(result.node_id);
        self.git_branch = result.git_branch;
        self.load_state = IdeLoadState::Ready;
        self.clear_search_cache();
        #[cfg(not(target_family = "wasm"))]
        self.resume_agent_sampling(cx);
        cx.emit(IdeSurfaceEvent::ProjectOpened);
        let node_id = self.node_id.clone();
        let pending_restore_files = std::mem::take(&mut self.pending_restore_files);
        if self.pending_reconnect_restore_node_id.is_some() {
            self.pending_reconnect_restore_files_remaining = pending_restore_files.len();
        }
        for path in pending_restore_files {
            if let Some(node_id) = node_id.clone() {
                let tab = self.open_remote_file(IdeLocation::remote(node_id, path), None, cx);
                if !tab.is_some_and(|id| self.loading_file_tabs.contains(&id)) {
                    self.pending_reconnect_restore_files_remaining = self
                        .pending_reconnect_restore_files_remaining
                        .saturating_sub(1);
                }
            }
        }
        self.finish_pending_reconnect_file_restore_if_needed(cx);
        cx.notify();
    }

    fn load_directory(
        &mut self,
        directory: IdeLocation,
        source: Option<FileOrigin>,
        cx: &mut Context<Self>,
    ) {
        self.request_directory(directory, source, true, cx);
    }

    fn request_directory(
        &mut self,
        directory: IdeLocation,
        source: Option<FileOrigin>,
        expand: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        self.invalidate_quick_index();
        let key = directory.stable_key();
        if expand {
            self.expand_after_load.insert(key.clone());
        }
        if self.loading_paths.contains(&key) {
            // A watch event can postdate the in-flight directory snapshot.
            if !expand {
                self.watch_reload.insert(key);
            }
            return;
        }
        self.loading_paths.insert(key.clone());
        let fs = self.fs.clone();
        let generation = self.generation;
        let jobs = self.file_jobs();
        let audit_request = FileRequest::capture(source);
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let directory_for_task = directory.clone();
            let result = jobs
                .run(async move {
                    let task = fs.list_dir(&directory_for_task);
                    let result = audit_request.run(task).await;
                    result.map(sort_tree_entries)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading_paths.remove(&key);
                let expand = this.expand_after_load.remove(&key);
                let retry = this.watch_reload.remove(&key).then(|| directory.clone());
                match result {
                    Ok(children) => {
                        this.invalidate_quick_index();
                        if expand {
                            let _ = this.workspace.set_tree_expanded(&directory, true);
                        }
                        let _ = this.workspace.set_tree_children(directory, children);
                    }
                    Err(error) => this.last_error = Some(error.message),
                }
                if let Some(directory) = retry
                    && this.mount.is_visible()
                {
                    this.request_directory(directory, None, false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_pending_reconnect_file_restore_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.pending_reconnect_restore_files_remaining > 0 {
            return;
        }
        let Some(reconnect_node_id) = self.pending_reconnect_restore_node_id.take() else {
            return;
        };
        // Tauri's restore-ide phase completes after the project tree is open
        // and every captured tab has either reopened or failed individually.
        cx.emit(IdeSurfaceEvent::ReconnectRestoreProjectOpened { reconnect_node_id });
    }

    fn open_project_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        self.reset_quick_open();
        self.search.open = true;
        self.search.error = None;
        let query_end = self.search.query.encode_utf16().count();
        self.search.selection_range = Some(query_end..query_end);
        self.search.marked_text = None;
        // The toolbar button stops pointer propagation, so explicitly transfer
        // keyboard ownership from the editor to the project-search input.
        window.focus(&self.focus_handle, cx);
        if !self.search.query.trim().is_empty() && self.search.results.is_empty() {
            self.schedule_project_search(cx);
        }
        cx.notify();
    }

    fn close_project_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.open = false;
        self.search_task = None;
        self.search.searching = false;
        self.search.generation = self.search.generation.wrapping_add(1);
        self.search.marked_text = None;
        if let Some(editor) = self.active_editor() {
            window.focus(&editor.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn clear_search_cache(&mut self) {
        self.search_cache.clear();
        self.search_cache_order.clear();
    }

    fn schedule_project_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search.query.clone();
        self.search.generation = self.search.generation.wrapping_add(1);
        let generation = self.search.generation;
        self.search_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(IDE_SEARCH_DEBOUNCE_MS))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.search.generation == generation && this.search.query == query {
                    this.run_project_search(cx);
                }
            });
        }));
    }

    fn run_project_search(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        if !self.ensure_remote_actions_ready(cx) {
            self.search.searching = false;
            cx.notify();
            return;
        }
        let query = self.search.query.trim().to_string();
        if query.is_empty() {
            self.search.results.clear();
            self.search.expanded_paths.clear();
            self.search.error = None;
            self.search.truncated = false;
            self.search.searching = false;
            cx.notify();
            return;
        }
        let Some(node_id) = self.node_id.clone() else {
            return;
        };
        let Some(root_path) = self.root_path.clone() else {
            return;
        };
        let search_query = IdeSearchQuery::tauri_literal_project_search(
            query,
            normalize_remote_path(&root_path),
            IDE_SEARCH_MAX_RESULTS,
            self.search.generation,
        );
        let cache_key = search_query.cache_key();
        if let Some(entry) = self.search_cache.get(&cache_key)
            && entry.timestamp.elapsed() < Duration::from_secs(IDE_SEARCH_CACHE_TTL_SECS)
        {
            self.search.results = entry.results.clone();
            self.search.expanded_paths = self
                .search
                .results
                .iter()
                .map(|group| group.path.clone())
                .collect();
            self.search.truncated = entry.truncated;
            self.search.error = None;
            self.search.searching = false;
            cx.notify();
            return;
        }

        self.search.searching = true;
        self.search.error = None;
        self.search.generation = self.search.generation.wrapping_add(1);
        let generation = self.search.generation;
        let fs = self.fs.clone();
        let jobs = self.file_jobs();
        let audit_request = FileRequest::capture(Some(FileOrigin::User));
        cx.notify();

        self.search_task = Some(cx.spawn(async move |weak, cx| {
            let result = jobs
                .search({
                    let search_query = search_query.clone();
                    async move {
                        let task = fs.search_project(node_id, search_query);
                        let result = audit_request.run(task).await;
                        result.map(group_search_matches)
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.search.generation != generation {
                    return;
                }
                this.search.searching = false;
                match result {
                    Ok(results) => {
                        let truncated = results
                            .iter()
                            .map(|group| group.matches.len())
                            .sum::<usize>()
                            >= IDE_SEARCH_MAX_RESULTS as usize;
                        this.search.expanded_paths =
                            results.iter().map(|group| group.path.clone()).collect();
                        this.search.results = results.clone();
                        this.search.truncated = truncated;
                        this.search.error = None;
                        this.put_search_cache(cache_key, results, truncated);
                    }
                    Err(error) => {
                        this.search.error = Some(error.message);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn put_search_cache(&mut self, key: String, results: Vec<SearchResultGroup>, truncated: bool) {
        self.search_cache_order.retain(|existing| existing != &key);
        self.search_cache_order.push(key.clone());
        self.search_cache.insert(
            key,
            SearchCacheEntry {
                results,
                timestamp: Instant::now(),
                truncated,
            },
        );
        while self.search_cache_order.len() > IDE_SEARCH_CACHE_MAX_ENTRIES {
            if let Some(oldest) = self.search_cache_order.first().cloned() {
                self.search_cache_order.remove(0);
                self.search_cache.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn handle_project_search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.search.open {
            return;
        }
        let key = event.keystroke.key.as_str();
        let composing = self.search.marked_text.is_some();
        if (composing && matches!(key, "enter" | "space" | " "))
            || key_uses_platform_text_input(event)
        {
            // Printable and composing text is committed by EntityInputHandler.
            return;
        }
        let uses_text_modifier =
            event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
        let mut query_changed = false;
        match key {
            "escape" => self.close_project_search(window, cx),
            "enter" => self.run_project_search(cx),
            "a" if uses_text_modifier => {
                self.search.selection_range = Some(0..self.search.query.encode_utf16().count());
                cx.notify();
            }
            "c" if uses_text_modifier => {
                if let Some(selected) = project_search_selected_text(&self.search) {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                }
            }
            "x" if uses_text_modifier => {
                if let Some(selected) = project_search_selected_text(&self.search) {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    replace_project_search_selection(&mut self.search, "");
                    query_changed = true;
                }
            }
            "v" if uses_text_modifier => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    replace_project_search_selection(&mut self.search, &text);
                    query_changed = true;
                }
            }
            "backspace" => {
                query_changed = delete_project_search_backward(&mut self.search);
            }
            "delete" => {
                query_changed = delete_project_search_forward(&mut self.search);
            }
            "left" | "arrowleft" => {
                move_project_search_caret(&mut self.search, false);
                cx.notify();
            }
            "right" | "arrowright" => {
                move_project_search_caret(&mut self.search, true);
                cx.notify();
            }
            "home" => {
                self.search.marked_text = None;
                self.search.selection_range = Some(0..0);
                cx.notify();
            }
            "end" => {
                self.search.marked_text = None;
                let end = self.search.query.encode_utf16().count();
                self.search.selection_range = Some(end..end);
                cx.notify();
            }
            _ => {}
        }
        if query_changed {
            self.schedule_project_search(cx);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn handle_editor_find_shortcut(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let matches = if let Some(bindings) =
            cx.try_global::<oxideterm_gpui_editor::EditorKeybindings>()
        {
            bindings.resolve(&event.keystroke) == Some(oxideterm_gpui_editor::EditorShortcut::Find)
        } else {
            modifiers.secondary(cx)
                && !modifiers.alt
                && !modifiers.shift
                && event.keystroke.key.eq_ignore_ascii_case("f")
        };
        if matches {
            self.open_active_editor_search(cx);
            cx.stop_propagation();
        }
    }

    fn open_search_match(&mut self, hit: IdeSearchMatch, cx: &mut Context<Self>) {
        let Some(node_id) = self.node_id.clone() else {
            return;
        };
        let Some(root_path) = self.root_path.clone() else {
            return;
        };
        let path = resolve_search_match_path(&root_path, &hit.path);
        let Some(tab_id) = self.open_remote_file(
            IdeLocation::remote(node_id, path),
            Some(FileOrigin::User),
            cx,
        ) else {
            return;
        };
        if !self.file_open_errors.contains_key(&tab_id) {
            let target = PendingEditorReveal {
                line: hit.line,
                column: hit.column,
            };
            self.pending_search_queries
                .insert(tab_id, (self.search.query.trim().to_owned(), target));
            self.apply_pending_search_query(tab_id, cx);
        }
    }

    fn apply_pending_search_query(&mut self, tab_id: EditorTabId, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.get(&tab_id).cloned() else {
            return;
        };
        let Some((query, hit)) = self.pending_search_queries.remove(&tab_id) else {
            return;
        };
        self.show_markdown_source(tab_id, cx);
        editor.update(cx, |editor, cx| {
            editor.show_project_match(query, hit.line, hit.column, cx)
        });
    }

    fn apply_pending_editor_reveal_for_location(
        &mut self,
        location: &IdeLocation,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = remote_path(location).map(ToOwned::to_owned) else {
            return;
        };
        let Some(reveal) = self.pending_editor_reveals.remove(&path) else {
            return;
        };
        let Some(tab_id) = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.location == *location)
            .map(|tab| tab.id)
        else {
            return;
        };
        self.show_markdown_source(tab_id, cx);
        if let Some(editor) = self.editors.get(&tab_id) {
            editor.update(cx, |editor, cx| {
                editor.reveal_line_column(reveal.line, reveal.column, cx)
            });
        }
    }

    fn select_tree_row(
        &mut self,
        entry: FileTreeEntry,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if modifiers.platform || modifiers.control || modifiers.shift {
            let rows = if modifiers.shift {
                let Some(root) = self.workspace.project_root().cloned() else {
                    return;
                };
                Some(self.flatten_tree_rows(root))
            } else {
                None
            };
            let visible = rows
                .iter()
                .flat_map(|rows| rows.iter())
                .map(|row| &row.entry.location);
            let _ = self.workspace.select_tree_entries(
                entry.location,
                visible,
                modifiers.platform || modifiers.control,
                modifiers.shift,
            );
            cx.notify();
        } else {
            self.open_tree_entry(entry, cx);
        }
    }

    fn open_tree_entry(&mut self, entry: FileTreeEntry, cx: &mut Context<Self>) {
        let _ = self
            .workspace
            .select_tree_entry(Some(entry.location.clone()));
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        match entry.kind {
            FileKind::Directory => {
                if self.workspace.file_tree().is_expanded(&entry.location) {
                    self.expand_after_load.remove(&entry.location.stable_key());
                    let _ = self.workspace.set_tree_expanded(&entry.location, false);
                    cx.notify();
                } else {
                    self.load_directory(entry.location, Some(FileOrigin::User), cx);
                }
            }
            FileKind::File | FileKind::Symlink | FileKind::Other => {
                self.open_remote_file(entry.location, Some(FileOrigin::User), cx);
            }
        }
    }

    fn open_remote_file(
        &mut self,
        location: IdeLocation,
        source: Option<FileOrigin>,
        cx: &mut Context<Self>,
    ) -> Option<EditorTabId> {
        if !self.ensure_remote_actions_ready(cx) {
            return None;
        }
        let existing = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.location == location)
            .map(|tab| tab.id);
        if matches!(source, Some(FileOrigin::User)) {
            self.autosave_before_switch(existing, cx);
        }
        if let Some(tab_id) = existing {
            let _ = self.workspace.set_active_tab(tab_id);
            self.sync_tab_render_caches(cx);
            self.apply_pending_reconnect_dirty_for_tab(tab_id, cx);
            self.apply_pending_editor_reveal_for_location(&location, cx);
            cx.notify();
            return Some(tab_id);
        }
        let key = location.stable_key();
        if self.loading_paths.contains(&key) {
            return None;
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
                return None;
            }
        };
        self.sync_tab_render_caches(cx);
        let restore = source.is_none()
            && self.pending_reconnect_restore_node_id.is_some()
            && self.pending_reconnect_restore_files_remaining > 0;
        #[cfg(not(target_family = "wasm"))]
        if let Some(path) = remote_path(&location) {
            let extra_plugin_mime = self.extra_plugin_preview_mime(path, cx);
            if path_prefers_auto_preview(path, extra_plugin_mime.as_deref()) {
                self.start_remote_file_preview(tab_id, location, false, None, source, restore, cx);
                return Some(tab_id);
            }
        }
        self.start_remote_text_open(tab_id, location, source, restore, cx);
        Some(tab_id)
    }

    fn start_remote_text_open(
        &mut self,
        tab_id: EditorTabId,
        location: IdeLocation,
        source: Option<FileOrigin>,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        let key = location.stable_key();
        self.loading_file_tabs.insert(tab_id);
        self.loading_paths.insert(key.clone());
        let fs = self.fs.clone();
        let generation = self.generation;
        let jobs = self.file_jobs();
        let audit_request = FileRequest::capture(source);
        cx.notify();

        let encoding = remote_path(&location)
            .and_then(|path| self.pending_restore_file_formats.get(path))
            .map(|format| format.encoding.clone());
        cx.spawn(async move |weak, cx| {
            let result = jobs
                .run({
                    let location = location.clone();
                    async move {
                        let task = open_text_file(fs, location, encoding);
                        audit_request.run(task).await
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading_paths.remove(&key);
                this.loading_file_tabs.remove(&tab_id);
                #[cfg(not(target_family = "wasm"))]
                if let Err(ref error) = result
                    && matches!(
                        error.kind,
                        IdeFileErrorKind::Binary | IdeFileErrorKind::TooLarge
                    )
                    && this
                        .workspace
                        .buffer(tab_id)
                        .is_some_and(|current| current.location == location)
                {
                    // Sniff magic headers for binaries/images/PDFs/archives/fonts and fall back to
                    // chunked read-only streaming for oversized text/log files.
                    this.start_remote_file_preview(
                        tab_id,
                        location,
                        false,
                        Some(error.clone()),
                        source,
                        restore,
                        cx,
                    );
                    return;
                }
                this.complete_file_open(tab_id, location, result, cx);
                if restore {
                    this.pending_reconnect_restore_files_remaining = this
                        .pending_reconnect_restore_files_remaining
                        .saturating_sub(1);
                    this.finish_pending_reconnect_file_restore_if_needed(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn complete_file_open(
        &mut self,
        tab_id: EditorTabId,
        location: IdeLocation,
        result: Result<FileOpenResult, IdeFileError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(result) => {
                if self
                    .workspace
                    .buffer(tab_id)
                    .is_none_or(|current| current.location != result.location)
                {
                    cx.notify();
                    return;
                }
                let dirty_text = remote_path(&result.location)
                    .and_then(|path| self.pending_restore_dirty_contents.remove(path));
                let text = if let Some(editor) = self.editors.get(&tab_id) {
                    // A background upload can refresh an already focused editor.
                    editor.update(cx, |editor, cx| {
                        editor.replace_text_external(result.text, cx);
                        editor.mark_saved_external(cx);
                        editor.buffer().shared_text()
                    })
                } else {
                    let text: SharedText = result.text.into();
                    self.create_editor(tab_id, &result.location, text.clone(), cx);
                    text
                };
                let _ = self.workspace.replace_buffer_text(tab_id, text);
                let _ = self.workspace.set_file_format(tab_id, result.format);
                let _ = self.workspace.mark_saved(tab_id, result.version);
                if let Some(dirty_text) = dirty_text {
                    self.apply_reconnect_dirty_text(tab_id, dirty_text, cx);
                }
                self.apply_pending_search_query(tab_id, cx);
                self.apply_pending_editor_reveal_for_location(&result.location, cx);
            }
            Err(error) => {
                if self
                    .workspace
                    .buffer(tab_id)
                    .is_some_and(|current| current.location == location)
                {
                    self.editors.remove(&tab_id);
                    self.pending_search_queries.remove(&tab_id);
                    self.file_open_errors.insert(tab_id, error);
                }
            }
        }
        cx.notify();
    }

    fn create_editor(
        &mut self,
        tab_id: EditorTabId,
        location: &IdeLocation,
        text: SharedText,
        cx: &mut Context<Self>,
    ) {
        self.file_open_errors.remove(&tab_id);
        let tokens = self.tokens;
        let runtime_settings = self.runtime_settings.clone();
        let language_path = match location {
            IdeLocation::Local { path } => path.clone(),
            IdeLocation::Remote { path, .. } => std::path::PathBuf::from(path),
        };
        // The IDE owns this editor; callbacks must not retain the IDE in return.
        let save_surface = cx.weak_entity();
        #[cfg(not(target_family = "wasm"))]
        let symbol_surface = save_surface.clone();
        let cache_active = self.mount.is_visible()
            && self.workspace.active_tab() == Some(tab_id)
            && !self.is_markdown_preview();
        let editor = cx.new(|cx| {
            let mut editor = TextEditorView::from_shared_text(text, &tokens, cx);
            editor.set_render_cache_active(cache_active, cx);
            editor.set_search_labels(self.labels.editor_search.clone());
            editor.set_context_menu_labels(EditorContextMenuLabels {
                copy: self.labels.editor_copy.clone(),
                cut: self.labels.editor_cut.clone(),
                paste: self.labels.editor_paste.clone(),
                select_all: self.labels.editor_select_all.clone(),
            });
            editor.apply_ide_runtime_settings(
                &tokens,
                runtime_settings.editor_font_family.clone(),
                runtime_settings.editor_font_weight,
                runtime_settings.editor_font_fallback.clone(),
                runtime_settings.editor_font_size,
                runtime_settings.editor_line_height,
                runtime_settings.word_wrap,
                runtime_settings.background_active,
                cx,
            );
            editor.set_language_from_path(language_path, None, cx);
            editor.set_on_save_shared(Box::new(move |text, _window, cx| {
                let _ = save_surface.update(cx, |surface, cx| {
                    surface.save_tab_with_text(tab_id, text, cx);
                });
                Ok(())
            }));
            #[cfg(not(target_family = "wasm"))]
            editor.set_on_modified_word_click(Box::new(move |word, _window, cx| {
                let _ = symbol_surface.update(cx, |surface, cx| {
                    surface.go_to_symbol_definition(word, cx);
                });
                Ok(())
            }));
            editor
        });
        if self.editors.insert(tab_id, editor).is_some()
            && let Some(state) = self.markdown_previews.get_mut(&tab_id)
        {
            state.release_cache();
            state.source_version = None;
            state.suspended_selection = None;
        }
        self.sync_tab_render_caches(cx);
    }

    fn apply_pending_reconnect_dirty_for_tab(
        &mut self,
        tab_id: EditorTabId,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .workspace
            .buffer(tab_id)
            .and_then(|buffer| remote_path(&buffer.location).map(ToOwned::to_owned))
        else {
            return;
        };
        let Some(dirty_text) = self.pending_restore_dirty_contents.remove(&path) else {
            return;
        };
        self.apply_reconnect_dirty_text(tab_id, dirty_text, cx);
    }

    fn apply_reconnect_dirty_text(
        &mut self,
        tab_id: EditorTabId,
        dirty_text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(buffer) = self.workspace.buffer(tab_id).cloned() else {
            return;
        };
        if buffer.is_dirty() {
            return;
        }
        if let Some(format) = remote_path(&buffer.location)
            .and_then(|path| self.pending_restore_file_formats.remove(path))
        {
            let _ = self.workspace.set_file_format(tab_id, format);
        }
        if dirty_text.len() == buffer.saved_text.len()
            && dirty_text.bytes().eq(buffer.saved_text.bytes())
        {
            return;
        }

        // Tauri only writes snapshot dirtyContents back into clean tabs. Native
        // keeps the same user-intent rule so edits made after the snapshot win.
        let _ = self
            .workspace
            .replace_buffer_text(tab_id, dirty_text.as_str());
        if let Some(editor) = self.editors.get(&tab_id) {
            editor.update(cx, |editor, cx| {
                editor.replace_text_external(dirty_text, cx);
            });
        }
    }

    fn activate_tab(&mut self, tab_id: EditorTabId, cx: &mut Context<Self>) {
        self.finish_markdown_selection();
        if self.workspace.active_tab() == Some(tab_id) {
            return;
        }
        self.autosave_before_switch(Some(tab_id), cx);
        let _ = self.workspace.set_active_tab(tab_id);
        self.sync_tab_render_caches(cx);
        cx.notify();
    }

    fn autosave_before_switch(&mut self, next: Option<EditorTabId>, cx: &mut Context<Self>) {
        if self.runtime_settings.auto_save
            && let Some(previous_tab_id) = self.workspace.active_tab()
            && Some(previous_tab_id) != next
            && self.is_tab_dirty(previous_tab_id, cx)
        {
            self.save_tab_with_source(previous_tab_id, FileOrigin::System, cx);
        }
    }

    fn close_tab(&mut self, tab_id: EditorTabId, cx: &mut Context<Self>) -> bool {
        self.sync_editor_to_workspace(tab_id, cx);
        let closed = match self.workspace.request_close_tab(tab_id) {
            Ok(None) => {
                self.remove_editor(tab_id);
                self.sync_tab_render_caches(cx);
                self.loading_file_tabs.remove(&tab_id);
                self.file_open_errors.remove(&tab_id);
                self.pending_saves.remove(&tab_id);
                if self
                    .conflict_state
                    .as_ref()
                    .is_some_and(|conflict| conflict.tab_id == tab_id)
                {
                    self.conflict_state = None;
                }
                true
            }
            Ok(Some(_)) => false,
            Err(error) => {
                self.last_error = Some(error.to_string());
                self.tab_close_batch = None;
                false
            }
        };
        cx.notify();
        closed
    }

    fn request_delete_tree_item(
        &mut self,
        location: IdeLocation,
        name: String,
        is_directory: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let entries = self.tree_operation_entries(location, name, is_directory);
        let affected = entries
            .iter()
            .flat_map(|entry| self.workspace.affected_tabs_under(&entry.location))
            .collect::<HashSet<_>>();
        let unsaved_tab_count = affected
            .iter()
            .filter(|tab_id| self.is_tab_dirty(**tab_id, cx))
            .count();
        self.delete_confirm = Some(DeleteConfirmState {
            name: entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            is_directory: entries
                .iter()
                .any(|entry| entry.kind == FileKind::Directory),
            entries,
            affected_tab_count: affected.len(),
            unsaved_tab_count,
            deleting: false,
        });
        cx.notify();
    }

    fn request_copy_tree_item(
        &mut self,
        location: IdeLocation,
        name: String,
        is_directory: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let entries = self.tree_operation_entries(location, name, is_directory);
        self.tree_clipboard = Some(TreeClipboardState {
            operation: TreeClipboardOperation::Copy,
            entries,
        });
        cx.notify();
    }

    fn request_cut_tree_item(
        &mut self,
        location: IdeLocation,
        name: String,
        is_directory: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let entries = self.tree_operation_entries(location, name, is_directory);
        self.tree_clipboard = Some(TreeClipboardState {
            operation: TreeClipboardOperation::Cut,
            entries,
        });
        cx.notify();
    }

    fn tree_operation_entries(
        &self,
        location: IdeLocation,
        name: String,
        is_directory: bool,
    ) -> Vec<FileTreeEntry> {
        let tree = self.workspace.file_tree();
        let mut entries = if tree.selection().contains(&location) {
            tree.selected_entries()
        } else {
            Vec::new()
        };
        if entries.is_empty() {
            entries.push(FileTreeEntry {
                location,
                name,
                is_symlink: false,
                kind: if is_directory {
                    FileKind::Directory
                } else {
                    FileKind::File
                },
                version: SavedFileVersion::unknown(),
            });
        }
        // A selected directory already owns its descendants during copy, move and delete.
        let mut remote = HashMap::<String, HashSet<String>>::new();
        let mut local = HashSet::new();
        for entry in entries
            .iter()
            .filter(|entry| entry.kind == FileKind::Directory)
        {
            match &entry.location {
                IdeLocation::Remote { node_id, path } => {
                    remote
                        .entry(node_id.clone())
                        .or_default()
                        .insert(normalize_remote_path(path));
                }
                IdeLocation::Local { path } => {
                    local.insert(path.clone());
                }
            }
        }
        // Only strict component ancestors on the same node can own an operation.
        entries.retain(|entry| match &entry.location {
            IdeLocation::Remote { node_id, path } => {
                let Some(parents) = remote.get(node_id) else {
                    return true;
                };
                let path = normalize_remote_path(path);
                !path.match_indices('/').any(|(end, _)| {
                    let prefix = &path[..end.max(1)];
                    prefix != path && parents.contains(prefix)
                })
            }
            IdeLocation::Local { path } => !path
                .ancestors()
                .skip(1)
                .any(|parent| local.contains(parent)),
        });
        entries
    }

    fn paste_tree_clipboard(
        &mut self,
        target_location: IdeLocation,
        target_is_directory: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let Some(clipboard) = self.tree_clipboard.clone() else {
            return;
        };
        let Some((node_id, target_dir)) =
            paste_target_directory(&target_location, target_is_directory)
        else {
            return;
        };
        let mut jobs = Vec::new();
        for entry in &clipboard.entries {
            let IdeLocation::Remote {
                node_id: source_node_id,
                path: source_path,
            } = &entry.location
            else {
                return;
            };
            if source_node_id != &node_id {
                self.last_error =
                    Some("Cannot paste between different remote connections".to_string());
                cx.notify();
                return;
            }
            let target_path = join_remote_child(&target_dir, &entry.name);
            if normalize_remote_path(source_path) == normalize_remote_path(&target_path) {
                continue;
            }
            if entry.kind == FileKind::Directory
                && remote_path_contains_path(source_path, &target_path)
            {
                self.last_error = Some("Cannot paste a directory into itself".to_string());
                cx.notify();
                return;
            }
            jobs.push((entry.location.clone(), source_path.clone(), target_path));
        }
        if jobs.is_empty() {
            return;
        }

        let fs = self.fs.clone();
        let file_jobs = self.file_jobs();
        let generation = self.generation;
        let operation = clipboard.operation;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let delivery = file_jobs
                .run({
                    let node_id = node_id.clone();
                    async move {
                        let mut completed = Vec::new();
                        for (location, source_path, target_path) in jobs {
                            let result = match operation {
                                TreeClipboardOperation::Copy => {
                                    fs.copy_item(
                                        node_id.clone(),
                                        source_path.clone(),
                                        target_path.clone(),
                                    )
                                    .await
                                }
                                TreeClipboardOperation::Cut => {
                                    fs.rename_item(
                                        node_id.clone(),
                                        source_path.clone(),
                                        target_path.clone(),
                                    )
                                    .await
                                }
                            };
                            if let Err(error) = result {
                                return Ok((completed, Some(error)));
                            }
                            completed.push((location, source_path, target_path));
                        }
                        Ok((completed, None))
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match delivery {
                    Ok((completed, error)) => {
                        let mut refresh = HashSet::from([target_dir]);
                        for (location, source_path, target_path) in &completed {
                            if operation == TreeClipboardOperation::Cut {
                                let new_location =
                                    IdeLocation::remote(node_id.clone(), target_path.clone());
                                if let Err(error) =
                                    this.workspace.rename_tabs_under(location, &new_location)
                                {
                                    this.last_error = Some(error.to_string());
                                }
                                #[cfg(not(target_family = "wasm"))]
                                this.reconcile_renamed_file_previews();
                                refresh.insert(parent_remote_path(source_path));
                            }
                        }
                        if operation == TreeClipboardOperation::Cut
                            && this.tree_clipboard.as_ref() == Some(&clipboard)
                        {
                            let mut remaining = clipboard;
                            remaining.entries.retain(|entry| {
                                !completed
                                    .iter()
                                    .any(|(location, _, _)| location == &entry.location)
                            });
                            this.tree_clipboard =
                                (!remaining.entries.is_empty()).then_some(remaining);
                            let _ = this.workspace.select_tree_entry(None);
                        }
                        if let Some(error) = error {
                            this.last_error = Some(this.file_error_message(&error));
                        }
                        this.clear_search_cache();
                        for path in refresh {
                            this.load_directory(
                                IdeLocation::remote(node_id.clone(), path),
                                None,
                                cx,
                            );
                        }
                        #[cfg(not(target_family = "wasm"))]
                        this.start_agent_watch_if_ready(cx);
                    }
                    Err(error) => {
                        this.last_error = Some(this.file_error_message(&error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request_tree_name_input(
        &mut self,
        kind: TreeNameInputKind,
        location: IdeLocation,
        name: String,
        is_directory: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let parent_path = match &location {
            IdeLocation::Remote { path, .. } => match kind {
                TreeNameInputKind::NewFile | TreeNameInputKind::NewFolder if is_directory => {
                    path.clone()
                }
                TreeNameInputKind::NewFile | TreeNameInputKind::NewFolder => {
                    parent_remote_path(path)
                }
                TreeNameInputKind::Rename => parent_remote_path(path),
            },
            IdeLocation::Local { .. } => return,
        };
        let value = if kind == TreeNameInputKind::Rename {
            name.clone()
        } else {
            String::new()
        };
        let selection_range = (kind == TreeNameInputKind::Rename)
            .then(|| tree_name_initial_selection(&name, is_directory));
        self.tree_name_input = Some(TreeNameInputState {
            kind,
            target: location,
            parent_path,
            original_name: (kind == TreeNameInputKind::Rename).then_some(name),
            value,
            // Files select the base name while directories select the full
            // name, matching the established Tauri IDE rename behavior.
            selection_range,
            marked_text: None,
            error: None,
            submitting: false,
        });
        cx.notify();
    }

    fn cancel_tree_name_input(&mut self, cx: &mut Context<Self>) {
        self.tree_name_input = None;
        cx.notify();
    }

    fn submit_tree_name_input(&mut self, cx: &mut Context<Self>) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let Some(mut input) = self.tree_name_input.clone() else {
            return;
        };
        if input.submitting {
            return;
        }
        let name = input.value.trim().to_string();
        if let Some(error) = validate_file_name(&name) {
            input.error = Some(error);
            self.tree_name_input = Some(input);
            cx.notify();
            return;
        }
        if !tree_name_input_has_effect(&input, &name) {
            // An unchanged rename is a UI no-op and must not acquire an Agent
            // or SFTP consumer just to rename a path onto itself.
            self.tree_name_input = None;
            cx.notify();
            return;
        }
        let node_id = match &input.target {
            IdeLocation::Remote { node_id, .. } => node_id.clone(),
            IdeLocation::Local { .. } => return,
        };
        let new_path = join_remote_child(&input.parent_path, &name);
        let old_location = input.target.clone();
        let parent_path = input.parent_path.clone();
        let fs = self.fs.clone();
        let generation = self.generation;
        let jobs = self.file_jobs();
        input.submitting = true;
        input.error = None;
        self.tree_name_input = Some(input.clone());
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let node_id_for_task = node_id.clone();
            let new_path_for_task = new_path.clone();
            let old_location_for_task = old_location.clone();
            let result = jobs
                .run({
                    async move {
                        match input.kind {
                            TreeNameInputKind::NewFile => fs
                                .create_file(node_id_for_task, new_path_for_task.clone())
                                .await
                                .map(|_| ()),
                            TreeNameInputKind::NewFolder => {
                                fs.create_folder(node_id_for_task, new_path_for_task).await
                            }
                            TreeNameInputKind::Rename => {
                                if let IdeLocation::Remote { path: old_path, .. } =
                                    &old_location_for_task
                                {
                                    if normalize_remote_path(old_path)
                                        == normalize_remote_path(&new_path_for_task)
                                    {
                                        return Ok(());
                                    }
                                    fs.rename_item(
                                        node_id_for_task,
                                        old_path.clone(),
                                        new_path_for_task.clone(),
                                    )
                                    .await
                                } else {
                                    Ok(())
                                }
                            }
                        }
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match result {
                    Ok(()) => {
                        if input.kind == TreeNameInputKind::Rename {
                            let new_location =
                                IdeLocation::remote(node_id.clone(), new_path.clone());
                            if let Err(error) = this
                                .workspace
                                .rename_tabs_under(&old_location, &new_location)
                            {
                                this.last_error = Some(error.to_string());
                            }
                            #[cfg(not(target_family = "wasm"))]
                            this.reconcile_renamed_file_previews();
                        }
                        this.clear_search_cache();
                        this.tree_name_input = None;
                        this.load_directory(
                            IdeLocation::remote(node_id.clone(), parent_path),
                            None,
                            cx,
                        );
                        if input.kind == TreeNameInputKind::NewFile {
                            this.open_remote_file(IdeLocation::remote(node_id, new_path), None, cx);
                        }
                        #[cfg(not(target_family = "wasm"))]
                        this.start_agent_watch_if_ready(cx);
                    }
                    Err(error) => {
                        let mut next = input.clone();
                        next.submitting = false;
                        next.error = Some(error.message);
                        this.tree_name_input = Some(next);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_tree_name_input_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.tree_name_input.is_none() {
            return;
        }
        let composing = self
            .tree_name_input
            .as_ref()
            .is_some_and(|input| input.marked_text.is_some());
        let key = event.keystroke.key.as_str();
        if (composing && matches!(key, "enter" | "space" | " "))
            || key_uses_platform_text_input(event)
        {
            // Let GPUI deliver printable and composition text to the input
            // handler. Stopping propagation here can suppress platform input.
            return;
        }
        let uses_text_modifier =
            event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
        match key {
            "escape" => self.cancel_tree_name_input(cx),
            "enter" => self.submit_tree_name_input(cx),
            "a" if uses_text_modifier => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    input.selection_range = Some(0..input.value.encode_utf16().count());
                    cx.notify();
                }
            }
            "c" if uses_text_modifier => {
                if let Some(selected) = self
                    .tree_name_input
                    .as_ref()
                    .and_then(tree_name_selected_text)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                }
            }
            "x" if uses_text_modifier => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                    && let Some(selected) = tree_name_selected_text(input)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    replace_tree_name_selection(input, "");
                    input.error = validate_file_name(input.value.trim());
                    cx.notify();
                }
            }
            "v" if uses_text_modifier => {
                let clipboard_text = cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                    && let Some(text) = clipboard_text
                {
                    apply_tree_name_text(input, &text);
                    cx.notify();
                }
            }
            "backspace" => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    delete_tree_name_backward(input);
                    input.error = validate_file_name(input.value.trim());
                    cx.notify();
                }
            }
            "delete" => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    delete_tree_name_forward(input);
                    input.error = validate_file_name(input.value.trim());
                    cx.notify();
                }
            }
            "left" | "arrowleft" => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    move_tree_name_caret(input, false);
                    cx.notify();
                }
            }
            "right" | "arrowright" => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    move_tree_name_caret(input, true);
                    cx.notify();
                }
            }
            "home" => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    input.marked_text = None;
                    input.selection_range = Some(0..0);
                    cx.notify();
                }
            }
            "end" => {
                if let Some(input) = self.tree_name_input.as_mut()
                    && !input.submitting
                {
                    input.marked_text = None;
                    let end = input.value.encode_utf16().count();
                    input.selection_range = Some(end..end);
                    cx.notify();
                }
            }
            _ => {}
        }
        cx.stop_propagation();
    }

    fn cancel_delete_tree_item(&mut self, cx: &mut Context<Self>) {
        self.delete_confirm = None;
        cx.notify();
    }

    fn confirm_delete_tree_item(&mut self, cx: &mut Context<Self>) {
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let Some(mut confirm) = self.delete_confirm.clone() else {
            return;
        };
        if confirm.deleting || confirm.unsaved_tab_count > 0 {
            return;
        }
        self.sync_all_editors(cx);
        confirm.unsaved_tab_count = confirm
            .entries
            .iter()
            .flat_map(|entry| self.workspace.affected_tabs_under(&entry.location))
            .collect::<HashSet<_>>()
            .iter()
            .filter(|tab| self.is_tab_dirty(**tab, cx))
            .count();
        if confirm.unsaved_tab_count > 0 {
            self.delete_confirm = Some(confirm);
            cx.notify();
            return;
        }
        for entry in &confirm.entries {
            match self.workspace.close_clean_tabs_under(&entry.location) {
                Ok(closed_tabs) => {
                    for tab_id in closed_tabs {
                        self.remove_editor(tab_id);
                        self.file_open_errors.remove(&tab_id);
                        self.pending_saves.remove(&tab_id);
                    }
                }
                Err(error) => {
                    self.last_error = Some(error.to_string());
                    self.delete_confirm = None;
                    cx.notify();
                    return;
                }
            }
        }
        confirm.deleting = true;
        self.delete_confirm = Some(confirm.clone());
        let fs = self.fs.clone();
        let jobs = self.file_jobs();
        let parents = confirm
            .entries
            .iter()
            .filter_map(|entry| match &entry.location {
                IdeLocation::Remote { node_id, path } => {
                    Some((node_id.clone(), parent_remote_path(path)))
                }
                IdeLocation::Local { .. } => None,
            })
            .collect::<HashSet<_>>();
        let root_path = self.root_path.clone();
        let generation = self.generation;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let result = jobs
                .run(async move {
                    for entry in confirm.entries {
                        if let IdeLocation::Remote { node_id, path } = entry.location {
                            fs.delete_item(node_id, path, entry.kind == FileKind::Directory)
                                .await?;
                        }
                    }
                    Ok(())
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                // Earlier items may have succeeded before a later deletion failed.
                this.clear_search_cache();
                this.delete_confirm = None;
                let _ = this.workspace.select_tree_entry(None);
                for (node_id, path) in parents {
                    this.load_directory(IdeLocation::remote(node_id, path), None, cx);
                }
                match result {
                    Ok(()) => {
                        if root_path.as_deref() == this.root_path.as_deref() {
                            #[cfg(not(target_family = "wasm"))]
                            this.start_agent_watch_if_ready(cx);
                        }
                    }
                    Err(error) => {
                        this.last_error = Some(this.file_error_message(&error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_tab_pin(&mut self, tab_id: EditorTabId, cx: &mut Context<Self>) {
        if let Err(error) = self.workspace.toggle_tab_pin(tab_id) {
            self.last_error = Some(error.to_string());
        }
        cx.notify();
    }

    fn start_tab_drag(&mut self, tab_id: EditorTabId, position: Point<Pixels>) {
        self.tab_drag = Some(TabDrag {
            tab_id,
            start_position: position,
            over_tab_id: tab_id,
            activated: false,
        });
    }

    fn update_tab_drag(
        &mut self,
        target_tab_id: EditorTabId,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.tab_drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let distance = f32::from(event.position.x - drag.start_position.x).abs();
        if !drag.activated && distance < IDE_TAB_REORDER_ACTIVATION_PX {
            return;
        }
        let changed = !drag.activated || drag.over_tab_id != target_tab_id;
        drag.activated = true;
        drag.over_tab_id = target_tab_id;
        self.tab_drag = Some(drag);
        if changed {
            // Drag move events can repeat over the same target tab; only the
            // activation boundary or a new drop target changes visible chrome.
            cx.notify();
        }
    }

    fn finish_tab_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.tab_drag.take() {
            if drag.activated
                && drag.tab_id != drag.over_tab_id
                && let Some(target_index) = self
                    .workspace
                    .tabs()
                    .iter()
                    .position(|tab| tab.id == drag.over_tab_id)
            {
                let _ = self.workspace.move_tab_to_index(drag.tab_id, target_index);
            }
            cx.notify();
        }
    }

    fn resolve_dirty_close(&mut self, decision: DirtyCloseDecision, cx: &mut Context<Self>) {
        if decision == DirtyCloseDecision::Cancel {
            self.tab_close_batch = None;
        }
        let Some(request) = self.workspace.pending_close().cloned() else {
            return;
        };
        match decision {
            DirtyCloseDecision::Save => {
                self.save_after_close = Some(request.id);
                self.save_tab(request.tab_id, cx);
            }
            DirtyCloseDecision::Discard | DirtyCloseDecision::Cancel => {
                let closing_tab = request.tab_id;
                let resolved = self.workspace.resolve_dirty_close(request.id, decision);
                if matches!(resolved, Ok(None)) && decision == DirtyCloseDecision::Discard {
                    self.remove_editor(closing_tab);
                    self.file_open_errors.remove(&closing_tab);
                    self.pending_saves.remove(&closing_tab);
                    if self
                        .conflict_state
                        .as_ref()
                        .is_some_and(|conflict| conflict.tab_id == closing_tab)
                    {
                        self.conflict_state = None;
                    }
                }
                cx.notify();
            }
        }
        self.advance_tab_close_batch(cx);
    }

    fn save_tab(&mut self, tab_id: EditorTabId, cx: &mut Context<Self>) {
        self.save_tab_with_source(tab_id, FileOrigin::User, cx);
    }

    fn save_tab_with_source(
        &mut self,
        tab_id: EditorTabId,
        source: FileOrigin,
        cx: &mut Context<Self>,
    ) {
        self.sync_editor_to_workspace(tab_id, cx);
        self.save_tab_current(tab_id, source, cx);
    }

    fn save_tab_with_text(
        &mut self,
        tab_id: EditorTabId,
        text: SharedText,
        cx: &mut Context<Self>,
    ) {
        let _ = self.workspace.replace_buffer_text(tab_id, text);
        self.save_tab_current(tab_id, FileOrigin::User, cx);
    }

    fn save_tab_current(
        &mut self,
        tab_id: EditorTabId,
        source: FileOrigin,
        cx: &mut Context<Self>,
    ) {
        if let Some(request) = self.prepare_file_save(tab_id, source, cx) {
            self.dispatch_file_save(request, cx);
        }
    }

    fn prepare_file_save(
        &mut self,
        tab_id: EditorTabId,
        source: FileOrigin,
        cx: &mut Context<Self>,
    ) -> Option<FileSaveRequest> {
        let close_request = self.save_after_close.take();
        if !self.ensure_remote_actions_ready(cx)
            || self.loading_file_tabs.contains(&tab_id)
            || self.file_open_errors.contains_key(&tab_id)
            || !self.editors.contains_key(&tab_id)
        {
            return None;
        }
        #[cfg(not(target_family = "wasm"))]
        if self.is_preview_only_tab(tab_id) {
            return None;
        }
        let buffer = self.workspace.buffer(tab_id)?.clone();
        let audit_request = FileRequest::capture(Some(source));
        if self.saving_tabs.contains(&tab_id) {
            self.pending_saves
                .entry(tab_id)
                .and_modify(|pending| {
                    pending.source = source;
                    pending.audit_request = audit_request.clone();
                    pending.close_request = close_request.or(pending.close_request);
                })
                .or_insert(PendingFileSave {
                    audit_request: audit_request.clone(),
                    source,
                    close_request,
                });
            return None;
        }
        self.saving_tabs.insert(tab_id);
        cx.notify();
        Some(FileSaveRequest {
            audit_request,
            tab_id,
            buffer,
            close_request,
        })
    }

    fn dispatch_file_save(&mut self, request: FileSaveRequest, cx: &mut Context<Self>) {
        let fs = self.fs.clone();
        let jobs = self.file_jobs();
        let generation = self.generation;
        let buffer = request.buffer.clone();
        let audit_request = request.audit_request.clone();
        cx.spawn(async move |weak, cx| {
            let mode = if fs.capabilities().atomic_write {
                WriteMode::AtomicReplace
            } else {
                WriteMode::CreateOrReplace
            };
            let result = jobs
                .run(async move {
                    let task = async {
                        match fs
                            .write_file(
                                &buffer.location,
                                &buffer.text,
                                &buffer.format,
                                Some(&buffer.version),
                                mode,
                            )
                            .await
                        {
                            Ok(version) => Ok(version),
                            Err(error) if error.kind == IdeFileErrorKind::Conflict => {
                                let remote_version = fs
                                    .stat(&buffer.location)
                                    .await
                                    .ok()
                                    .map(|stat| stat.version);
                                Err((error, remote_version))
                            }
                            Err(error) => Err((error, None)),
                        }
                    };
                    Ok(audit_request.run(task).await)
                })
                .await
                .unwrap_or_else(|error| Err((error, None)));
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Some(next) = this.complete_file_save(request, result, cx) {
                    this.dispatch_file_save(next, cx);
                }
                this.advance_tab_close_batch(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn complete_file_save(
        &mut self,
        request: FileSaveRequest,
        result: Result<SavedFileVersion, (IdeFileError, Option<SavedFileVersion>)>,
        cx: &mut Context<Self>,
    ) -> Option<FileSaveRequest> {
        let FileSaveRequest {
            tab_id,
            buffer,
            close_request,
            ..
        } = request;
        self.saving_tabs.remove(&tab_id);
        if self
            .workspace
            .buffer(tab_id)
            .is_none_or(|current| current.location != buffer.location)
        {
            self.pending_saves.remove(&tab_id);
            return None;
        }
        // Edits made during upload must be compared with the submitted snapshot, not marked saved.
        self.sync_editor_to_workspace(tab_id, cx);
        let title = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.id == tab_id)
            .map(|tab| tab.title.clone())
            .unwrap_or_else(|| buffer.location.display_name());
        let local_mtime = buffer.version.modified_millis.map(|millis| millis / 1000);
        let close_request = close_request.filter(|id| {
            self.workspace
                .pending_close()
                .is_some_and(|request| request.id == *id)
        });
        let saved_text = buffer.text;
        let saved_revision = buffer.revision;
        let saved_format = buffer.format;
        let mut next = None;
        match result {
            Ok(version) => {
                let pending = self.pending_saves.remove(&tab_id);
                self.clear_search_cache();
                let clean_after_save = if let Some(request_id) = close_request {
                    self.workspace
                        .complete_dirty_close_after_save_at_revision(
                            request_id,
                            saved_text,
                            saved_revision,
                            saved_format,
                            version,
                        )
                        .unwrap_or(false)
                } else {
                    self.workspace
                        .complete_save_at_revision(
                            tab_id,
                            saved_text,
                            saved_revision,
                            saved_format,
                            version,
                        )
                        .unwrap_or(false)
                };
                if close_request.is_some() && clean_after_save {
                    self.remove_editor(tab_id);
                    self.file_open_errors.remove(&tab_id);
                } else if clean_after_save && let Some(editor) = self.editors.get(&tab_id) {
                    editor.update(cx, |editor, cx| editor.mark_saved_external(cx));
                }
                next = self.prepare_pending_save(tab_id, pending, cx);
            }
            Err((error, remote_version)) if error.kind == IdeFileErrorKind::Conflict => {
                self.conflict_state = Some(ConflictState {
                    tab_id,
                    title,
                    local_mtime,
                    remote_mtime: remote_version
                        .and_then(|version| version.modified_millis)
                        .map(|millis| millis / 1000),
                    close_request,
                    error_message: None,
                });
                if let Some(editor) = self.editors.get(&tab_id) {
                    editor.update(cx, |editor, cx| {
                        editor.mark_save_failed_external(self.labels.conflict_title.clone(), cx)
                    });
                }
            }
            Err((error, _)) => {
                let message = format!(
                    "{}: {}",
                    self.labels.save_failed,
                    self.file_error_message(&error)
                );
                self.last_error = Some(message.clone());
                if let Some(editor) = self.editors.get(&tab_id) {
                    editor.update(cx, |editor, cx| {
                        editor.mark_save_failed_external(message, cx)
                    });
                }
            }
        }

        self.pending_saves.remove(&tab_id);
        next
    }

    fn prepare_pending_save(
        &mut self,
        tab_id: EditorTabId,
        pending: Option<PendingFileSave>,
        cx: &mut Context<Self>,
    ) -> Option<FileSaveRequest> {
        let mut pending = pending?;
        pending.close_request = pending.close_request.filter(|id| {
            self.workspace
                .pending_close()
                .is_some_and(|request| request.id == *id)
        });
        let buffer = self.workspace.buffer(tab_id)?;
        if !buffer.is_dirty() {
            if let Some(request) = pending.close_request {
                let version = buffer.version.clone();
                if self
                    .workspace
                    .complete_dirty_close_after_save(request, version)
                    .is_ok()
                {
                    self.remove_editor(tab_id);
                    self.file_open_errors.remove(&tab_id);
                }
            }
            return None;
        }
        // Only an explicit save request schedules another upload; intermediate edits coalesce.
        self.save_after_close = pending.close_request;
        let mut request = self.prepare_file_save(tab_id, pending.source, cx)?;
        request.audit_request = pending.audit_request;
        Some(request)
    }

    fn clear_conflict(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(conflict) = &self.conflict_state
            && let Some(buffer) = self.workspace.buffer(conflict.tab_id)
            && let Some(mut context) = oxideterm_audit::AuditContext::current()
        {
            context.source = FileOrigin::User;
            context
                .operation(
                    oxideterm_audit::AuditCategory::File,
                    "file_conflict_cancel",
                    Some(&buffer.location.stable_key()),
                )
                .finish(
                    oxideterm_audit::AuditOutcome::Cancelled,
                    oxideterm_audit::AuditEvidence::Request,
                    None,
                    None,
                );
        }
        self.conflict_state = None;
        cx.notify();
    }

    fn overwrite_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(conflict) = self.conflict_state.clone() else {
            return;
        };
        if !self.ensure_remote_actions_ready(cx) {
            if let Some(current) = self
                .conflict_state
                .as_mut()
                .filter(|current| current.tab_id == conflict.tab_id)
            {
                current.error_message = self.last_error.clone();
            }
            return;
        }
        let Some(buffer) = self.workspace.buffer(conflict.tab_id).cloned() else {
            self.conflict_state = None;
            cx.notify();
            return;
        };
        if self.saving_tabs.contains(&conflict.tab_id) {
            return;
        }
        if let Some(current) = self
            .conflict_state
            .as_mut()
            .filter(|current| current.tab_id == conflict.tab_id)
        {
            current.error_message = None;
        }
        self.saving_tabs.insert(conflict.tab_id);
        let fs = self.fs.clone();
        let jobs = self.file_jobs();
        let generation = self.generation;
        let conflict_location = buffer.location.clone();
        let saved_text = buffer.text.clone();
        let saved_revision = buffer.revision;
        let saved_format = buffer.format.clone();
        let audit = ConflictRequest::new("file_conflict_overwrite", &buffer.location);
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let mode = if fs.capabilities().atomic_write {
                WriteMode::AtomicReplace
            } else {
                WriteMode::CreateOrReplace
            };
            let result = jobs
                .run(async move {
                    let task = force_write_conflict(
                        &fs,
                        &buffer.location,
                        &buffer.text,
                        &buffer.format,
                        mode,
                    );
                    audit.run(task, |version| version.size_bytes).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.saving_tabs.remove(&conflict.tab_id);
                if this
                    .workspace
                    .buffer(conflict.tab_id)
                    .is_none_or(|current| current.location != conflict_location)
                {
                    return;
                }
                this.sync_editor_to_workspace(conflict.tab_id, cx);
                let pending = this.pending_saves.remove(&conflict.tab_id);
                match result {
                    Ok(version) => {
                        this.clear_search_cache();
                        this.conflict_state = None;
                        let clean_after_save = if let Some(request_id) = conflict.close_request {
                            this.workspace
                                .complete_dirty_close_after_save_at_revision(
                                    request_id,
                                    saved_text,
                                    saved_revision,
                                    saved_format,
                                    version,
                                )
                                .unwrap_or(false)
                        } else {
                            this.workspace
                                .complete_save_at_revision(
                                    conflict.tab_id,
                                    saved_text,
                                    saved_revision,
                                    saved_format,
                                    version,
                                )
                                .unwrap_or(false)
                        };
                        if conflict.close_request.is_some() && clean_after_save {
                            this.remove_editor(conflict.tab_id);
                        } else if clean_after_save
                            && let Some(editor) = this.editors.get(&conflict.tab_id)
                        {
                            editor.update(cx, |editor, cx| editor.mark_saved_external(cx));
                        }
                        if let Some(next) = this.prepare_pending_save(conflict.tab_id, pending, cx)
                        {
                            this.dispatch_file_save(next, cx);
                        }
                    }
                    Err(error) => {
                        let message = format!(
                            "{}: {}",
                            this.labels.save_failed,
                            this.file_error_message(&error)
                        );
                        this.last_error = Some(message.clone());
                        if let Some(current) = this
                            .conflict_state
                            .as_mut()
                            .filter(|current| current.tab_id == conflict.tab_id)
                        {
                            current.error_message = Some(message.clone());
                        }
                        if let Some(editor) = this.editors.get(&conflict.tab_id) {
                            editor.update(cx, |editor, cx| {
                                editor.mark_save_failed_external(message, cx)
                            });
                        }
                    }
                }
                this.advance_tab_close_batch(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(conflict) = self.conflict_state.clone() else {
            return;
        };
        if !self.ensure_remote_actions_ready(cx) {
            return;
        }
        let Some(buffer) = self.workspace.buffer(conflict.tab_id).cloned() else {
            self.conflict_state = None;
            cx.notify();
            return;
        };
        let fs = self.fs.clone();
        let jobs = self.file_jobs();
        let generation = self.generation;
        let conflict_location = buffer.location.clone();
        let audit = ConflictRequest::new("file_conflict_reload", &buffer.location);
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let result = jobs
                .run(async move {
                    let task = fs.read_file(&buffer.location, Some(&buffer.format.encoding));
                    audit.run(task, |file| file.version.size_bytes).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.generation != generation
                    || this
                        .workspace
                        .buffer(conflict.tab_id)
                        .is_none_or(|current| current.location != conflict_location)
                {
                    return;
                }
                match result {
                    Ok(data) => {
                        this.conflict_state = None;
                        let _ = this
                            .workspace
                            .replace_buffer_text(conflict.tab_id, data.text.as_str());
                        let _ = this.workspace.set_file_format(conflict.tab_id, data.format);
                        let _ = this.workspace.mark_saved(conflict.tab_id, data.version);
                        if let Some(editor) = this.editors.get(&conflict.tab_id) {
                            editor.update(cx, |editor, cx| {
                                editor.replace_text_external(data.text, cx);
                                editor.mark_saved_external(cx);
                            });
                        }
                    }
                    Err(error) => {
                        this.last_error =
                            Some(format!("{}: {}", this.labels.open_failed, error.message));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_editor_to_workspace(&mut self, tab_id: EditorTabId, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.get(&tab_id) else {
            return;
        };
        let text = editor.read(cx).buffer().shared_text();
        let _ = self.workspace.replace_buffer_text(tab_id, text);
    }

    pub fn has_unsaved_changes(&mut self, cx: &mut Context<Self>) -> bool {
        self.sync_all_editors(cx);
        self.workspace.has_dirty_buffers()
    }

    fn sync_all_editors(&mut self, cx: &mut Context<Self>) {
        let tab_ids = self.editors.keys().copied().collect::<Vec<_>>();
        for tab_id in tab_ids {
            self.sync_editor_to_workspace(tab_id, cx);
        }
    }

    fn active_editor(&self) -> Option<Entity<TextEditorView>> {
        if self
            .workspace
            .active_tab()
            .is_some_and(|tab_id| self.loading_file_tabs.contains(&tab_id))
        {
            return None;
        }
        self.workspace
            .active_tab()
            .and_then(|tab_id| self.editors.get(&tab_id).cloned())
    }

    fn is_tab_dirty(&self, tab_id: EditorTabId, cx: &mut Context<Self>) -> bool {
        self.editors
            .get(&tab_id)
            .map(|editor| {
                editor.read(cx).buffer().is_dirty()
                    || self
                        .workspace
                        .buffer(tab_id)
                        .is_some_and(|buffer| buffer.format != buffer.saved_format)
            })
            .or_else(|| {
                self.workspace
                    .buffer(tab_id)
                    .map(|buffer| buffer.is_dirty())
            })
            .unwrap_or(false)
    }

    fn remote_actions_ready(&self) -> bool {
        matches!(self.load_state, IdeLoadState::Ready)
    }

    fn remote_action_unavailable_message(&self) -> String {
        match &self.load_state {
            IdeLoadState::Empty => self.labels.no_project.clone(),
            IdeLoadState::Loading => self.labels.loading_project.clone(),
            IdeLoadState::Ready => String::new(),
            IdeLoadState::Error(message) => {
                format!("{}: {message}", self.labels.open_failed)
            }
            IdeLoadState::Disconnected => self.labels.disconnected_overlay.clone(),
        }
    }

    fn ensure_remote_actions_ready(&mut self, cx: &mut Context<Self>) -> bool {
        if self.remote_actions_ready() {
            return true;
        }
        self.last_error = Some(self.remote_action_unavailable_message());
        cx.notify();
        false
    }
}

async fn force_write_conflict(
    #[cfg(not(target_family = "wasm"))] fs: &impl AsyncIdeFileSystem,
    #[cfg(target_family = "wasm")] fs: &FileHost,
    location: &IdeLocation,
    text: &SharedText,
    format: &oxideterm_ide_core::TextFileFormat,
    mode: WriteMode,
) -> Result<SavedFileVersion, IdeFileError> {
    // The user explicitly accepted replacing the changed remote file, so the
    // force write must omit the stale version precondition.
    fs.write_file(location, text, format, None, mode).await
}

fn tree_name_input_has_effect(input: &TreeNameInputState, normalized_name: &str) -> bool {
    input.kind != TreeNameInputKind::Rename
        || input.original_name.as_deref() != Some(normalized_name)
}

fn key_uses_platform_text_input(event: &KeyDownEvent) -> bool {
    !event.keystroke.modifiers.platform
        && !event.keystroke.modifiers.control
        && event
            .keystroke
            .key_char
            .as_deref()
            .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

fn replace_project_search_selection(search: &mut ProjectSearchState, replacement: &str) {
    let end = search.query.encode_utf16().count();
    let selection = search.selection_range.clone().unwrap_or(end..end);
    replace_project_search_range(search, selection, replacement);
}

fn replace_project_search_range(
    search: &mut ProjectSearchState,
    range: Range<usize>,
    replacement: &str,
) {
    let start = utf16_offset_to_byte(&search.query, range.start);
    let end = utf16_offset_to_byte(&search.query, range.end);
    search.query.replace_range(start..end, replacement);
    search.marked_text = None;
    let caret = range.start + replacement.encode_utf16().count();
    search.selection_range = Some(caret..caret);
}

fn project_search_selected_text(search: &ProjectSearchState) -> Option<String> {
    let selection = search.selection_range.clone()?;
    (selection.start < selection.end).then(|| {
        let start = utf16_offset_to_byte(&search.query, selection.start);
        let end = utf16_offset_to_byte(&search.query, selection.end);
        search.query[start..end].to_string()
    })
}

fn delete_project_search_backward(search: &mut ProjectSearchState) -> bool {
    let end = search.query.encode_utf16().count();
    let selection = search.selection_range.clone().unwrap_or(end..end);
    if selection.start < selection.end {
        replace_project_search_range(search, selection, "");
        return true;
    }
    let byte = utf16_offset_to_byte(&search.query, selection.start);
    let previous = search.query[..byte]
        .chars()
        .next_back()
        .map_or(selection.start, |character| {
            selection.start.saturating_sub(character.len_utf16())
        });
    if previous == selection.start {
        return false;
    }
    replace_project_search_range(search, previous..selection.start, "");
    true
}

fn delete_project_search_forward(search: &mut ProjectSearchState) -> bool {
    let end = search.query.encode_utf16().count();
    let selection = search.selection_range.clone().unwrap_or(end..end);
    if selection.start < selection.end {
        replace_project_search_range(search, selection, "");
        return true;
    }
    let byte = utf16_offset_to_byte(&search.query, selection.end);
    let next = search.query[byte..]
        .chars()
        .next()
        .map_or(selection.end, |character| {
            selection.end + character.len_utf16()
        });
    if next == selection.end {
        return false;
    }
    replace_project_search_range(search, selection.end..next, "");
    true
}

fn move_project_search_caret(search: &mut ProjectSearchState, forward: bool) {
    let end = search.query.encode_utf16().count();
    let selection = search.selection_range.clone().unwrap_or(end..end);
    search.marked_text = None;
    let caret = if selection.start < selection.end {
        if forward {
            selection.end
        } else {
            selection.start
        }
    } else if forward {
        let byte = utf16_offset_to_byte(&search.query, selection.end);
        search.query[byte..]
            .chars()
            .next()
            .map_or(selection.end, |character| {
                selection.end + character.len_utf16()
            })
    } else {
        let byte = utf16_offset_to_byte(&search.query, selection.start);
        search.query[..byte]
            .chars()
            .next_back()
            .map_or(selection.start, |character| {
                selection.start.saturating_sub(character.len_utf16())
            })
    };
    search.selection_range = Some(caret..caret);
}

fn apply_tree_name_text(input: &mut TreeNameInputState, text: &str) {
    let end = input.value.encode_utf16().count();
    let range = input.selection_range.clone().unwrap_or(end..end);
    replace_tree_name_range(input, range, text);
    input.error = validate_file_name(input.value.trim());
}

fn tree_name_initial_selection(name: &str, is_directory: bool) -> Range<usize> {
    let selection_end = if is_directory {
        name.len()
    } else {
        name.rfind('.')
            .filter(|index| *index > 0)
            .unwrap_or(name.len())
    };
    0..name[..selection_end].encode_utf16().count()
}

fn replace_tree_name_selection(input: &mut TreeNameInputState, replacement: &str) {
    let end = input.value.encode_utf16().count();
    let selection = input.selection_range.clone().unwrap_or(end..end);
    replace_tree_name_range(input, selection, replacement);
}

fn replace_tree_name_range(input: &mut TreeNameInputState, range: Range<usize>, replacement: &str) {
    let start = utf16_offset_to_byte(&input.value, range.start);
    let end = utf16_offset_to_byte(&input.value, range.end);
    input.value.replace_range(start..end, replacement);
    input.marked_text = None;
    let caret = range.start + replacement.encode_utf16().count();
    input.selection_range = Some(caret..caret);
}

fn tree_name_selected_text(input: &TreeNameInputState) -> Option<String> {
    let selection = input.selection_range.clone()?;
    (selection.start < selection.end).then(|| {
        let start = utf16_offset_to_byte(&input.value, selection.start);
        let end = utf16_offset_to_byte(&input.value, selection.end);
        input.value[start..end].to_string()
    })
}

fn delete_tree_name_backward(input: &mut TreeNameInputState) {
    let end = input.value.encode_utf16().count();
    let selection = input.selection_range.clone().unwrap_or(end..end);
    if selection.start < selection.end {
        replace_tree_name_range(input, selection, "");
        return;
    }
    let byte = utf16_offset_to_byte(&input.value, selection.start);
    let previous = input.value[..byte]
        .chars()
        .next_back()
        .map_or(selection.start, |character| {
            selection.start.saturating_sub(character.len_utf16())
        });
    replace_tree_name_range(input, previous..selection.start, "");
}

fn delete_tree_name_forward(input: &mut TreeNameInputState) {
    let value_end = input.value.encode_utf16().count();
    let selection = input
        .selection_range
        .clone()
        .unwrap_or(value_end..value_end);
    if selection.start < selection.end {
        replace_tree_name_range(input, selection, "");
        return;
    }
    let byte = utf16_offset_to_byte(&input.value, selection.end);
    let next = input.value[byte..]
        .chars()
        .next()
        .map_or(selection.end, |character| {
            selection.end + character.len_utf16()
        });
    replace_tree_name_range(input, selection.end..next, "");
}

fn move_tree_name_caret(input: &mut TreeNameInputState, forward: bool) {
    let value_end = input.value.encode_utf16().count();
    let selection = input
        .selection_range
        .clone()
        .unwrap_or(value_end..value_end);
    input.marked_text = None;
    let caret = if selection.start < selection.end {
        if forward {
            selection.end
        } else {
            selection.start
        }
    } else if forward {
        let byte = utf16_offset_to_byte(&input.value, selection.end);
        input.value[byte..]
            .chars()
            .next()
            .map_or(selection.end, |character| {
                selection.end + character.len_utf16()
            })
    } else {
        let byte = utf16_offset_to_byte(&input.value, selection.start);
        input.value[..byte]
            .chars()
            .next_back()
            .map_or(selection.start, |character| {
                selection.start.saturating_sub(character.len_utf16())
            })
    };
    input.selection_range = Some(caret..caret);
}

fn utf16_offset_to_byte(value: &str, utf16_offset: usize) -> usize {
    let mut consumed_utf16 = 0;
    for (byte_offset, character) in value.char_indices() {
        if consumed_utf16 >= utf16_offset {
            return byte_offset;
        }
        consumed_utf16 += character.len_utf16();
    }
    value.len()
}

#[cfg(test)]
mod text_input_tests {
    use super::*;

    fn rename_input(value: &str) -> TreeNameInputState {
        TreeNameInputState {
            kind: TreeNameInputKind::Rename,
            target: IdeLocation::remote("node-a", "/repo/settings.json"),
            parent_path: "/repo".into(),
            original_name: Some("settings.json".into()),
            value: value.into(),
            selection_range: Some(tree_name_initial_selection("settings.json", false)),
            marked_text: None,
            error: None,
            submitting: false,
        }
    }

    #[test]
    fn basename_selection_handles_multibyte_filenames() {
        let mut input = rename_input("配置.json");
        input.original_name = Some("配置.json".into());
        input.selection_range = Some(tree_name_initial_selection("配置.json", false));

        apply_tree_name_text(&mut input, "settings");

        assert_eq!(input.value, "settings.json");
        assert_eq!(input.selection_range, Some(8..8));
    }

    #[test]
    fn typing_after_replacing_basename_stays_before_extension() {
        let mut input = rename_input("settings.json");

        apply_tree_name_text(&mut input, "config");
        apply_tree_name_text(&mut input, "2");

        assert_eq!(input.value, "config2.json");
        assert_eq!(input.selection_range, Some(7..7));
    }

    #[test]
    fn backward_delete_respects_utf16_caret_boundaries() {
        let mut input = rename_input("配置.json");
        input.selection_range = Some(2..2);

        delete_tree_name_backward(&mut input);

        assert_eq!(input.value, "配.json");
        assert_eq!(input.selection_range, Some(1..1));
    }

    #[test]
    fn unchanged_rename_is_not_an_effectful_backend_operation() {
        let input = rename_input("settings.json");

        assert!(!tree_name_input_has_effect(&input, "settings.json"));
        assert!(tree_name_input_has_effect(&input, "renamed.json"));
    }

    #[test]
    fn project_search_replaces_utf16_selection_with_unicode_text() {
        let mut search = ProjectSearchState {
            query: "file🚀name".into(),
            selection_range: Some(4..6),
            ..ProjectSearchState::default()
        };

        replace_project_search_selection(&mut search, "中文");

        assert_eq!(search.query, "file中文name");
        assert_eq!(search.selection_range, Some(6..6));
    }

    #[test]
    fn project_search_backward_delete_respects_utf16_boundaries() {
        let mut search = ProjectSearchState {
            query: "配置🚀".into(),
            selection_range: Some(4..4),
            ..ProjectSearchState::default()
        };

        assert!(delete_project_search_backward(&mut search));

        assert_eq!(search.query, "配置");
        assert_eq!(search.selection_range, Some(2..2));
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod conflict_overwrite_tests {
    use std::sync::Mutex;

    use oxideterm_ide_core::{FileStat, FileSystemCapabilities, IdeFileData, IdeFsFuture};

    use super::*;

    #[derive(Default)]
    struct RecordingFileSystem {
        write: Mutex<Option<(IdeLocation, String, bool, WriteMode)>>,
    }

    impl AsyncIdeFileSystem for RecordingFileSystem {
        fn capabilities(&self) -> FileSystemCapabilities {
            FileSystemCapabilities::default()
        }

        fn read_file<'a>(
            &'a self,
            _location: &'a IdeLocation,
            _encoding: Option<&'a str>,
        ) -> IdeFsFuture<'a, IdeFileData> {
            Box::pin(async { panic!("read_file is not used by this test") })
        }

        fn stat<'a>(&'a self, _location: &'a IdeLocation) -> IdeFsFuture<'a, FileStat> {
            Box::pin(async { panic!("stat is not used by this test") })
        }

        fn list_dir<'a>(
            &'a self,
            _location: &'a IdeLocation,
        ) -> IdeFsFuture<'a, Vec<FileTreeEntry>> {
            Box::pin(async { panic!("list_dir is not used by this test") })
        }

        fn write_file<'a>(
            &'a self,
            location: &'a IdeLocation,
            text: &'a SharedText,
            _format: &'a oxideterm_ide_core::TextFileFormat,
            expected_version: Option<&'a SavedFileVersion>,
            mode: WriteMode,
        ) -> IdeFsFuture<'a, SavedFileVersion> {
            let write = (
                location.clone(),
                text.to_string(),
                expected_version.is_none(),
                mode,
            );
            *self.write.lock().expect("record write") = Some(write);
            Box::pin(async { Ok(SavedFileVersion::unknown()) })
        }
    }

    #[tokio::test]
    async fn conflict_overwrite_omits_stale_version_precondition() {
        let fs = RecordingFileSystem::default();
        let location = IdeLocation::remote("node-a", "/repo/settings.json");

        force_write_conflict(
            &fs,
            &location,
            &"local contents".into(),
            &TextFileFormat::default(),
            WriteMode::AtomicReplace,
        )
        .await
        .expect("force write should succeed");

        assert_eq!(
            fs.write.lock().expect("read write").as_ref(),
            Some(&(
                location,
                "local contents".to_string(),
                true,
                WriteMode::AtomicReplace,
            ))
        );
    }
}

fn ai_code_snippet_around_start(text: &SharedText) -> (Option<String>, usize) {
    const MAX_LINES: usize = 21;
    const MAX_CHARS: usize = 4000;
    let mut snippet = String::new();
    let mut lines = 0;
    let mut stopped = false;
    for ch in text.chunks().flat_map(str::chars) {
        if ch == '\n' {
            if snippet.ends_with('\r') {
                snippet.pop();
            }
            lines += 1;
            if lines == MAX_LINES {
                stopped = true;
                break;
            }
        }
        snippet.push(ch);
        if snippet.len() > MAX_CHARS {
            stopped = true;
            break;
        }
    }
    if !stopped && snippet.ends_with('\n') {
        snippet.pop();
    }
    if snippet.trim().is_empty() {
        return (None, 1);
    }
    if snippet.len() <= MAX_CHARS {
        return (Some(snippet), 1);
    }
    let end = snippet
        .char_indices()
        .map(|(index, _)| index)
        .take_while(|index| *index <= MAX_CHARS)
        .last()
        .unwrap_or(0);
    (Some(format!("{}\n... (truncated)", &snippet[..end])), 1)
}

fn ide_plugin_file_path(location: &IdeLocation) -> String {
    match location {
        IdeLocation::Remote { path, .. } => path.clone(),
        IdeLocation::Local { path } => path.to_string_lossy().into_owned(),
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod shared_text_tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn context_snippets_keep_line_and_utf8_limits() {
        let source = SharedText::from("line\r\n".repeat(25));
        assert_eq!(
            ai_code_snippet_around_start(&source),
            (Some(vec!["line"; 21].join("\n")), 1)
        );
        let source = SharedText::from(format!("{}🙂tail", "a".repeat(3999)));
        assert_eq!(
            ai_code_snippet_around_start(&source),
            (Some(format!("{}\n... (truncated)", "a".repeat(3999))), 1)
        );
        assert_eq!(ai_code_snippet_around_start(&" \t\n".into()), (None, 1));
    }

    fn ready_surface(cx: &mut TestAppContext) -> Entity<IdeSurface> {
        cx.new(|cx| {
            let router =
                oxideterm_ssh::NodeRouter::new(oxideterm_ssh::SshConnectionRegistry::default());
            let backend = Arc::new(
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap(),
            );
            let mut surface = IdeSurface::new(
                NodeAgentIdeFileSystem::new(router, NodeAgentMode::Disabled),
                oxideterm_theme::default_tokens(),
                IdeLabels::default(),
                IdeRuntimeSettings::default(),
                backend,
                cx,
            );
            surface.node_id = Some("save-test".into());
            surface.root_path = Some("/repo".into());
            surface.load_state = IdeLoadState::Ready;
            let location = IdeLocation::remote("save-test", "/repo/text.txt");
            surface
                .workspace
                .open_project(IdeLocation::remote("save-test", "/repo"), "repo");
            surface
                .workspace
                .open_file(location.clone(), "original", SavedFileVersion::unknown())
                .unwrap();
            let tab = surface.workspace.active_tab().unwrap();
            surface.create_editor(tab, &location, "original".into(), cx);
            surface
        })
    }

    fn edit_and_prepare(
        surface: &mut IdeSurface,
        text: &str,
        cx: &mut Context<IdeSurface>,
    ) -> Option<FileSaveRequest> {
        let tab = surface.workspace.active_tab().unwrap();
        surface.editors[&tab].update(cx, |editor, cx| editor.replace_text_external(text, cx));
        surface.sync_editor_to_workspace(tab, cx);
        surface.prepare_file_save(tab, oxideterm_audit::AuditSource::User, cx)
    }

    #[gpui::test]
    fn save_completion_coalesces_requests_and_preserves_unrequested_edits(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        surface.update(cx, |surface, cx| {
            let tab = surface.workspace.active_tab().unwrap();
            let first = edit_and_prepare(surface, "A", cx).unwrap();
            assert!(edit_and_prepare(surface, "A", cx).is_none());
            assert!(
                surface
                    .complete_file_save(first, Ok(SavedFileVersion::unknown()), cx)
                    .is_none()
            );
            assert_eq!(
                surface
                    .workspace
                    .buffer(tab)
                    .unwrap()
                    .saved_text
                    .to_string(),
                "A"
            );
            let first = edit_and_prepare(surface, "B", cx).unwrap();
            for text in ["C", "D"] {
                assert!(edit_and_prepare(surface, text, cx).is_none());
            }
            surface.editors[&tab].update(cx, |editor, cx| {
                editor.replace_text_external("latest E", cx)
            });
            let version = SavedFileVersion {
                etag: Some("saved-B".into()),
                ..SavedFileVersion::unknown()
            };
            let next = surface
                .complete_file_save(first, Ok(version.clone()), cx)
                .unwrap();
            assert_eq!(next.buffer.text.to_string(), "latest E");
            assert_eq!(next.buffer.version, version);
            assert_eq!(
                surface
                    .workspace
                    .buffer(tab)
                    .unwrap()
                    .saved_text
                    .to_string(),
                "B"
            );
            assert!(
                surface
                    .complete_file_save(next, Ok(SavedFileVersion::unknown()), cx)
                    .is_none()
            );
            assert_eq!(
                surface
                    .workspace
                    .buffer(tab)
                    .unwrap()
                    .saved_text
                    .to_string(),
                "latest E"
            );
            assert!(!surface.is_tab_dirty(tab, cx));

            let request = edit_and_prepare(surface, "F", cx).unwrap();
            surface.editors[&tab].update(cx, |editor, cx| {
                editor.replace_text_external("unsaved G", cx)
            });
            assert!(
                surface
                    .complete_file_save(request, Ok(SavedFileVersion::unknown()), cx)
                    .is_none()
            );
            let buffer = surface.workspace.buffer(tab).unwrap();
            assert_eq!(buffer.saved_text.to_string(), "F");
            assert_eq!(buffer.text.to_string(), "unsaved G");
            assert!(surface.is_tab_dirty(tab, cx));
        });
    }

    #[gpui::test]
    fn save_failure_stops_pending_uploads_and_keeps_latest_text_dirty(cx: &mut TestAppContext) {
        for kind in [IdeFileErrorKind::Other, IdeFileErrorKind::Conflict] {
            let surface = ready_surface(cx);
            surface.update(cx, |surface, cx| {
                let tab = surface.workspace.active_tab().unwrap();
                let request = edit_and_prepare(surface, "first", cx).unwrap();
                assert!(edit_and_prepare(surface, "latest", cx).is_none());
                assert!(
                    surface
                        .complete_file_save(
                            request,
                            Err((IdeFileError::new(kind, "fixture failure"), None)),
                            cx
                        )
                        .is_none()
                );
                let buffer = surface.workspace.buffer(tab).unwrap();
                assert_eq!(buffer.text.to_string(), "latest");
                assert_eq!(buffer.saved_text.to_string(), "original");
                assert!(surface.is_tab_dirty(tab, cx));
                assert_eq!(
                    surface.conflict_state.is_some(),
                    kind == IdeFileErrorKind::Conflict
                );
                assert!(surface.pending_saves.is_empty());
            });
        }
    }

    #[gpui::test]
    fn queued_save_and_close_waits_for_latest_requested_content(cx: &mut TestAppContext) {
        for (edit_during_save, cancel_close) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let surface = ready_surface(cx);
            surface.update(cx, |surface, cx| {
                let tab = surface.workspace.active_tab().unwrap();
                let first = edit_and_prepare(surface, "first", cx).unwrap();
                if edit_during_save {
                    surface.editors[&tab]
                        .update(cx, |editor, cx| editor.replace_text_external("latest", cx));
                    surface.sync_editor_to_workspace(tab, cx);
                }
                let close = surface.workspace.request_close_tab(tab).unwrap().unwrap();
                surface.save_after_close = Some(close.id);
                assert!(
                    surface
                        .prepare_file_save(tab, oxideterm_audit::AuditSource::User, cx)
                        .is_none()
                );
                if cancel_close {
                    surface
                        .workspace
                        .resolve_dirty_close(close.id, DirtyCloseDecision::Cancel)
                        .unwrap();
                }
                let next = surface.complete_file_save(first, Ok(SavedFileVersion::unknown()), cx);
                if edit_during_save {
                    let next = next.unwrap();
                    assert_eq!(next.buffer.text.to_string(), "latest");
                    assert!(
                        surface
                            .complete_file_save(next, Ok(SavedFileVersion::unknown()), cx)
                            .is_none()
                    );
                } else {
                    assert!(next.is_none());
                }
                if cancel_close {
                    assert_eq!(surface.workspace.tabs()[0].id, tab);
                    assert_eq!(
                        surface
                            .workspace
                            .buffer(tab)
                            .unwrap()
                            .saved_text
                            .to_string(),
                        if edit_during_save { "latest" } else { "first" }
                    );
                    assert!(!surface.is_tab_dirty(tab, cx));
                } else {
                    assert!(surface.workspace.tabs().is_empty());
                    assert!(surface.editors.is_empty());
                }
            });
        }
    }

    struct IdeSurfaceFixture(Entity<IdeSurface>, Entity<IdeModalLayer>);
    impl IdeSurfaceFixture {
        fn new(surface: Entity<IdeSurface>, cx: &mut Context<Self>) -> Self {
            let modal = cx.new(|cx| IdeModalLayer::new(surface.clone(), cx));
            Self(surface, modal)
        }
    }
    impl Render for IdeSurfaceFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .size_full()
                .child(self.0.clone())
                .child(self.1.clone())
        }
    }

    #[gpui::test]
    fn project_search_collapses_one_file_and_reopens_its_match(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        let original = surface.update(cx, |surface, cx| {
            let original = surface.workspace.active_tab().unwrap();
            surface.editors.remove(&original);
            surface.loading_file_tabs.insert(original);
            let other = IdeLocation::remote("save-test", "/repo/src/text.txt");
            surface
                .workspace
                .open_file(other.clone(), "original", SavedFileVersion::unknown())
                .unwrap();
            let tab = surface.workspace.active_tab().unwrap();
            surface.create_editor(tab, &other, "original".into(), cx);

            let query = IdeSearchQuery::tauri_literal_project_search(
                "original",
                "/repo",
                IDE_SEARCH_MAX_RESULTS,
                0,
            );
            let hits = [
                ("/repo/text.txt", 1),
                ("/repo/text.txt", 3),
                ("/repo/src/text.txt", 1),
            ]
            .map(|(path, line)| IdeSearchMatch {
                path: path.into(),
                line,
                column: 1,
                preview: "original".into(),
                match_start: 0,
                match_end: 8,
            });
            surface.put_search_cache(query.cache_key(), group_search_matches(hits.into()), false);
            surface.search.open = true;
            surface.search.query = format!("  {}  ", query.pattern);
            surface.run_project_search(cx);
            original
        });
        let (_, cx) = cx.add_window_view(|_, cx| IdeSurfaceFixture::new(surface.clone(), cx));
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let header = "ide-search-file-/repo/text.txt";
        let first_hit = "ide-search-match-/repo/text.txt-1-1";
        let other_hit = "ide-search-match-/repo/src/text.txt-1-1";
        assert!(cx.debug_bounds(first_hit).is_some());
        for expanded in [false, true] {
            let point = cx.debug_bounds(header).unwrap().center();
            cx.simulate_click(point, gpui::Modifiers::default());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(cx.debug_bounds(first_hit).is_some(), expanded);
            assert!(cx.debug_bounds(other_hit).is_some());
        }
        let hit = cx
            .debug_bounds("ide-search-match-/repo/text.txt-3-1")
            .unwrap()
            .center();
        cx.simulate_click(hit, gpui::Modifiers::default());
        surface.update(cx, |surface, cx| {
            let location = surface.workspace.buffer(original).unwrap().location.clone();
            surface.loading_file_tabs.remove(&original);
            surface.complete_file_open(
                original,
                location.clone(),
                Ok(FileOpenResult {
                    format: Default::default(),
                    location,
                    text: "original\nother\noriginal".into(),
                    version: SavedFileVersion::unknown(),
                }),
                cx,
            );
        });
        cx.run_until_parked();
        surface.read_with(cx, |surface, cx| {
            assert_eq!(surface.workspace.active_tab(), Some(original));
            let editor = surface.editors[&original].read(cx);
            assert_eq!(editor.find_query(), "original");
            assert_eq!(editor.active_find_position(), Some((2, 2)));
            let selection = editor.cursor().selection().range();
            assert_eq!(selection.start.0, "original\nother\n".len());
            assert_eq!(editor.buffer().slice(selection).unwrap(), "original");
        });
    }

    #[gpui::test]
    fn quick_open_filters_files_and_reuses_the_selected_editor(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        let (original, draft_tab, draft_editor) = surface.update(cx, |surface, cx| {
            let original = surface.workspace.active_tab().unwrap();
            surface.runtime_settings.auto_save = true;
            surface.editors[&original].update(cx, |editor, cx| {
                editor.replace_text_external("edited original", cx);
                editor.select_all(cx);
            });
            // The backend resolved the user's relative project path to /repo.
            surface.root_path = Some(".".into());
            let entries: Vec<_> = ["包_分.py", "工具_分.py", "text.txt"]
                .into_iter()
                .map(|name| FileTreeEntry {
                    location: IdeLocation::remote("save-test", format!("/repo/{name}")),
                    name: name.to_string(),
                    kind: FileKind::File,
                    is_symlink: false,
                    version: SavedFileVersion::unknown(),
                })
                .collect();
            let target = entries[1].location.clone();
            surface
                .workspace
                .set_tree_children(IdeLocation::remote("save-test", "/repo"), entries)
                .unwrap();
            surface
                .workspace
                .open_file(target.clone(), "saved", SavedFileVersion::unknown())
                .unwrap();
            let tab = surface.workspace.active_tab().unwrap();
            surface.create_editor(tab, &target, "saved".into(), cx);
            let editor = surface.editors[&tab].clone();
            editor.update(cx, |editor, cx| editor.replace_text_external("draft", cx));
            surface.workspace.set_active_tab(original).unwrap();
            (original, tab, editor)
        });
        let (_, cx) = cx.add_window_view(|_, cx| IdeSurfaceFixture::new(surface.clone(), cx));
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        let shortcut = cx.update(|window, cx| {
            let editor = surface.read(cx).active_editor().unwrap();
            window.focus(&editor.focus_handle(cx), cx);
            window.draw(cx).clear(cx);
            if cx.platform_info().is_mac() {
                "cmd-p"
            } else {
                "ctrl-p"
            }
        });
        cx.simulate_keystrokes(shortcut);
        cx.simulate_input("_分");
        surface.update(cx, |surface, cx| {
            let input = surface.quick_open.as_ref().unwrap().input.clone();
            assert!(surface.select_all_in_active_editor(cx));
            assert!(surface.copy_active_editor_selection(cx));
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some("_分")
            );
            assert!(surface.cut_active_editor_selection(cx));
            assert_eq!(input.read(cx).buffer().text(), "");
            assert!(surface.paste_into_active_editor(cx));
            assert_eq!(input.read(cx).buffer().text(), "_分");
            assert_eq!(
                surface.editors[&original].read(cx).buffer().text(),
                "edited original"
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("ide-quick-open-result-1").is_some());
        assert!(cx.debug_bounds("ide-quick-open-result-2").is_none());
        cx.simulate_keystrokes("down enter");
        surface.read_with(cx, |surface, _| {
            assert_eq!(surface.workspace.active_tab(), Some(draft_tab));
            assert_eq!(surface.workspace.tabs().len(), 2);
            assert!(surface.saving_tabs.contains(&original));
            assert_eq!(
                surface.workspace.buffer(original).unwrap().text.to_string(),
                "edited original"
            );
        });
        cx.simulate_input("!");
        draft_editor.read_with(cx, |editor, _| assert_eq!(editor.buffer().text(), "!draft"));

        let button = cx.debug_bounds("ide-tree-quick-open").unwrap().center();
        cx.simulate_click(button, gpui::Modifiers::default());
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| assert!(draft_editor.focus_handle(cx).is_focused(window)));

        cx.simulate_keystrokes(shortcut);
        cx.simulate_input("包");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        surface.read_with(cx, |surface, _| {
            let active = surface.workspace.active_tab().unwrap();
            assert_eq!(
                remote_path(&surface.workspace.buffer(active).unwrap().location),
                Some("/repo/包_分.py")
            );
            assert!(surface.saving_tabs.contains(&draft_tab));
            assert_eq!(
                surface
                    .workspace
                    .buffer(draft_tab)
                    .unwrap()
                    .text
                    .to_string(),
                "!draft"
            );
        });
    }

    #[gpui::test]
    fn clicking_document_whitespace_focuses_editor_and_inserts_at_end(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        let (_, cx) = cx.add_window_view(|_, cx| IdeSurfaceFixture::new(surface.clone(), cx));
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let blank = gpui::point(px(800.0), px(500.0));
        cx.simulate_click(blank, gpui::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_input("tail");
        surface.read_with(cx, |surface, cx| {
            assert_eq!(
                surface.active_editor().unwrap().read(cx).buffer().text(),
                "originaltail"
            );
        });
        cx.simulate_mouse_move(blank, None, gpui::Modifiers::default());
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(window.cursor_style_for_test(), gpui::CursorStyle::IBeam);
        });
    }

    #[gpui::test]
    fn modals_take_focus_isolate_background_and_restore_editor(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        let (_, cx) = cx.add_window_view(|_, cx| IdeSurfaceFixture::new(surface.clone(), cx));
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        let editor = surface.read_with(cx, |surface, _| surface.active_editor().unwrap());
        cx.update(|window, cx| {
            window.focus(&editor.read(cx).focus_handle(cx), cx);
            window.draw(cx).clear(cx);
        });
        surface.update(cx, |surface, cx| {
            surface.request_tree_name_input(
                TreeNameInputKind::NewFile,
                IdeLocation::remote("save-test", "/repo/text.txt"),
                "text.txt".into(),
                false,
                cx,
            );
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_input("新文件");
        cx.simulate_keystrokes("tab");
        cx.simulate_click(gpui::point(px(20.0), px(20.0)), gpui::Modifiers::default());
        cx.simulate_input("名");
        surface.read_with(cx, |surface, cx| {
            assert_eq!(surface.tree_name_input.as_ref().unwrap().value, "新文件名");
            assert_eq!(editor.read(cx).buffer().text(), "original");
        });
        surface.update(cx, |surface, cx| {
            surface.desktop.agent_remove_confirm_open = true;
            cx.notify();
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            surface.update(cx, |surface, cx| {
                gpui::EntityInputHandler::replace_text_in_range(
                    surface, None, "queued", window, cx,
                );
                assert_eq!(surface.tree_name_input.as_ref().unwrap().value, "新文件名");
            });
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_input("x");
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer().text(), "xoriginal")
        });

        // Non-text confirmations must not inherit the editor's platform input handler.
        for kind in [
            modal::IdeModal::FolderSwitch,
            modal::IdeModal::AgentRemove,
            modal::IdeModal::Delete,
            modal::IdeModal::Conflict,
            modal::IdeModal::DirtyClose,
        ] {
            surface.update(cx, |surface, cx| {
                let tab = surface.workspace.active_tab().unwrap();
                match kind {
                    modal::IdeModal::FolderSwitch => surface.folder_switch_confirm_open = true,
                    modal::IdeModal::AgentRemove => {
                        surface.desktop.agent_remove_confirm_open = true
                    }
                    modal::IdeModal::Delete => surface.request_delete_tree_item(
                        IdeLocation::remote("save-test", "/repo/text.txt"),
                        "text.txt".into(),
                        false,
                        cx,
                    ),
                    modal::IdeModal::Conflict => {
                        surface.conflict_state = Some(ConflictState {
                            tab_id: tab,
                            title: "text.txt".into(),
                            local_mtime: None,
                            remote_mtime: None,
                            close_request: None,
                            error_message: None,
                        })
                    }
                    modal::IdeModal::DirtyClose => {
                        surface.sync_editor_to_workspace(tab, cx);
                        surface.workspace.request_close_tab(tab).unwrap();
                    }
                    _ => unreachable!(),
                }
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.simulate_input("blocked");
            cx.simulate_keystrokes("backspace tab");
            editor.read_with(cx, |editor, _| {
                assert_eq!(editor.buffer().text(), "xoriginal", "modal leaked input")
            });
            cx.simulate_keystrokes("escape");
            cx.update(|window, cx| window.draw(cx).clear(cx));
            surface.read_with(cx, |surface, _| assert!(!surface.has_modal()));
            cx.update(|window, cx| assert!(editor.read(cx).focus_handle(cx).is_focused(window)));
        }
    }

    #[gpui::test]
    fn platform_text_reaches_editor_and_tree_name_dialogs(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        let (_, cx) = cx.add_window_view(|_, cx| IdeSurfaceFixture::new(surface.clone(), cx));
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        let editor = surface.read_with(cx, |surface, _| surface.active_editor().unwrap());
        cx.update(|window, app| {
            window.focus(&editor.read(app).focus_handle(app), app);
            window.draw(app).clear(app);
        });
        cx.simulate_input("abc中");
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer().text(), "abc中original")
        });
        cx.simulate_keystrokes("backspace");
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer().text(), "abcoriginal")
        });
        for kind in [
            TreeNameInputKind::NewFile,
            TreeNameInputKind::NewFolder,
            TreeNameInputKind::Rename,
        ] {
            cx.update(|window, app| {
                surface.update(app, |surface, cx| {
                    surface.request_tree_name_input(
                        kind,
                        IdeLocation::remote("save-test", "/repo/text.txt"),
                        "text.txt".into(),
                        false,
                        cx,
                    );
                });
                window.draw(app).clear(app);
            });
            cx.simulate_input("abc中");
            surface.read_with(cx, |surface, _| {
                assert_eq!(
                    surface.tree_name_input.as_ref().unwrap().value,
                    if kind == TreeNameInputKind::Rename {
                        "abc中.txt"
                    } else {
                        "abc中"
                    }
                );
            });
            cx.simulate_keystrokes("backspace");
            surface.read_with(cx, |surface, _| {
                assert_eq!(
                    surface.tree_name_input.as_ref().unwrap().value,
                    if kind == TreeNameInputKind::Rename {
                        "abc.txt"
                    } else {
                        "abc"
                    }
                );
            });
        }
    }

    #[gpui::test]
    fn uploaded_file_refreshes_its_clean_tab_and_preserves_edits_during_the_read(
        cx: &mut TestAppContext,
    ) {
        let surface = ready_surface(cx);
        surface.update(cx, |surface, cx| {
            let first = surface.workspace.active_tab().unwrap();
            let target = surface.workspace.buffer(first).unwrap().location.clone();
            let editor = surface.editors[&first].clone();
            let other = IdeLocation::remote("save-test", "/repo/other/text.txt");
            surface
                .workspace
                .open_file(other.clone(), "other file", SavedFileVersion::unknown())
                .unwrap();
            let active = surface.workspace.active_tab().unwrap();
            surface.create_editor(active, &other, "other file".into(), cx);
            let uploaded = || FileOpenResult {
                format: TextFileFormat::default(),
                location: target.clone(),
                text: "uploaded contents".into(),
                version: SavedFileVersion {
                    etag: Some("uploaded".into()),
                    ..SavedFileVersion::unknown()
                },
            };
            let tab = surface.clean_upload_tab(&target, cx).unwrap();
            surface.apply_upload_tab_refresh(&target, tab, Ok(uploaded()), cx);
            assert_eq!(editor.read(cx).buffer().text(), "uploaded contents");
            assert_eq!(
                surface
                    .workspace
                    .buffer(first)
                    .unwrap()
                    .version
                    .etag
                    .as_deref(),
                Some("uploaded")
            );
            assert!(!surface.is_tab_dirty(first, cx));
            assert_eq!(surface.workspace.active_tab(), Some(active));
            assert_eq!(
                surface.editors[&active].read(cx).buffer().text(),
                "other file"
            );

            let tab = surface.clean_upload_tab(&target, cx).unwrap();
            surface.apply_upload_tab_refresh(
                &target,
                tab,
                Err(IdeFileError::new(
                    IdeFileErrorKind::Timeout,
                    "read timed out",
                )),
                cx,
            );
            assert_eq!(surface.editors[&first], editor);
            assert_eq!(editor.read(cx).buffer().text(), "uploaded contents");

            let tab = surface.clean_upload_tab(&target, cx).unwrap();
            editor.update(cx, |editor, cx| {
                editor.replace_text_external("draft typed during read", cx)
            });
            surface.apply_upload_tab_refresh(&target, tab, Ok(uploaded()), cx);
            assert_eq!(editor.read(cx).buffer().text(), "draft typed during read");
            assert!(surface.is_tab_dirty(first, cx));
            assert!(surface.clean_upload_tab(&target, cx).is_none());
        });
    }

    #[gpui::test]
    fn failed_file_open_keeps_its_tab_and_renders_in_the_content_area(cx: &mut TestAppContext) {
        let surface = ready_surface(cx);
        let binary_tab = surface.update(cx, |surface, cx| {
            let location = IdeLocation::remote("save-test", "/repo/program.bin");
            surface
                .workspace
                .open_file(location.clone(), "", SavedFileVersion::unknown())
                .unwrap();
            let tab = surface.workspace.active_tab().unwrap();
            surface.complete_file_open(
                tab,
                location,
                Err(IdeFileError::new(
                    IdeFileErrorKind::Binary,
                    "File is binary",
                )),
                cx,
            );
            assert_eq!(
                surface.workspace.tabs().last().unwrap().title,
                "program.bin"
            );
            assert!(
                surface
                    .prepare_file_save(tab, oxideterm_audit::AuditSource::User, cx)
                    .is_none()
            );
            tab
        });
        let (_, cx) = cx.add_window_view(|_, cx| IdeSurfaceFixture::new(surface.clone(), cx));
        cx.simulate_resize(gpui::size(px(1000.0), px(650.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("ide-file-open-error").is_some());
        assert!(cx.debug_bounds("ide-workspace-error").is_none());
        surface.update(cx, |surface, cx| {
            let text_tab = surface.workspace.tabs()[0].id;
            surface.activate_tab(text_tab, cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("ide-file-open-error").is_none());
        surface.update(cx, |surface, cx| surface.activate_tab(binary_tab, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("ide-file-open-error").is_some());
        surface.update(cx, |surface, cx| {
            surface.close_tab(binary_tab, cx);
            assert_eq!(surface.workspace.tabs()[0].title, "text.txt");
            assert!(!surface.file_open_errors.contains_key(&binary_tab));
        });
    }

    #[gpui::test]
    fn editor_and_workspace_share_versions_without_overwriting_saved_text(cx: &mut TestAppContext) {
        let router =
            oxideterm_ssh::NodeRouter::new(oxideterm_ssh::SshConnectionRegistry::default());
        let backend = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        );
        let surface = cx.new(|cx| {
            IdeSurface::new(
                NodeAgentIdeFileSystem::new(router, NodeAgentMode::Disabled),
                oxideterm_theme::default_tokens(),
                IdeLabels::default(),
                IdeRuntimeSettings::default(),
                backend,
                cx,
            )
        });
        let editor = surface.update(cx, |surface, cx| {
            let location = IdeLocation::remote("sharing-test", "/repo/file.txt");
            surface
                .workspace
                .open_project(IdeLocation::remote("sharing-test", "/repo"), "repo");
            surface
                .workspace
                .open_file(location.clone(), "saved\n中文", SavedFileVersion::unknown())
                .unwrap();
            let tab = surface.workspace.active_tab().unwrap();
            let saved = surface.workspace.buffer(tab).unwrap().text.clone();
            surface.create_editor(tab, &location, saved.clone(), cx);
            let editor = surface.editors[&tab].clone();
            assert_eq!(
                saved.chunks().map(str::as_ptr).collect::<Vec<_>>(),
                editor
                    .read(cx)
                    .buffer()
                    .shared_text()
                    .chunks()
                    .map(str::as_ptr)
                    .collect::<Vec<_>>()
            );
            editor.update(cx, |editor, cx| editor.insert_text("new\n", cx));
            surface.sync_editor_to_workspace(tab, cx);
            let buffer = surface.workspace.buffer(tab).unwrap();
            assert_eq!(buffer.text.to_string(), "new\nsaved\n中文");
            assert_eq!(buffer.saved_text.to_string(), "saved\n中文");
            assert!(buffer.is_dirty());
            assert_eq!(
                buffer.text.chunks().map(str::as_ptr).collect::<Vec<_>>(),
                editor
                    .read(cx)
                    .buffer()
                    .shared_text()
                    .chunks()
                    .map(str::as_ptr)
                    .collect::<Vec<_>>()
            );
            let snapshot = surface.workspace.snapshot().unwrap();
            assert_eq!(
                snapshot.buffers[0]
                    .text
                    .chunks()
                    .map(str::as_ptr)
                    .collect::<Vec<_>>(),
                buffer.text.chunks().map(str::as_ptr).collect::<Vec<_>>()
            );
            editor.update(cx, |editor, cx| editor.insert_text("later", cx));
            surface.sync_editor_to_workspace(tab, cx);
            assert_eq!(snapshot.buffers[0].text.to_string(), "new\nsaved\n中文");
            assert_eq!(
                surface.workspace.buffer(tab).unwrap().text.to_string(),
                "new\nlatersaved\n中文"
            );
            editor.downgrade()
        });
        let weak = surface.downgrade();
        drop(surface);
        cx.update(|_| {});
        cx.run_until_parked();
        assert!(
            weak.upgrade().is_none(),
            "editor callbacks retained the IDE"
        );
        assert!(editor.upgrade().is_none(), "closed IDE retained the editor");
    }
}
