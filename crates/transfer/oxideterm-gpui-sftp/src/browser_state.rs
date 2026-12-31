// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl SftpWorkspaceEntity {
    pub(crate) fn cancel_path_edit(&mut self, pane: SftpPane, cx: &mut Context<Self>) {
        // Cancelling a path edit restores the committed path and releases only
        // the SFTP-owned input focus; workspace IME coordination stays at root.
        match pane {
            SftpPane::Local => {
                self.local_path_completion.dismiss();
                self.local_path_input.clone_from(&self.local_path);
                self.editing_local_path = false;
                if self.focused_input == Some(SftpInput::LocalPath) {
                    self.set_input_focus(None, cx);
                }
            }
            SftpPane::Remote => {
                self.remote_path_completion.dismiss();
                self.remote_path_input.clone_from(&self.remote_path);
                self.editing_remote_path = false;
                if self.focused_input == Some(SftpInput::RemotePath) {
                    self.set_input_focus(None, cx);
                }
            }
        }
    }

    pub fn start_path_edit(&mut self, pane: SftpPane, cx: &mut Context<Self>) {
        self.active_pane = pane;
        match pane {
            SftpPane::Local => {
                self.local_path_completion.dismiss();
                self.editing_local_path = true;
                self.local_path_input.clone_from(&self.local_path);
                self.set_input_focus(Some(SftpInput::LocalPath), cx);
            }
            SftpPane::Remote => {
                self.remote_path_completion.dismiss();
                self.editing_remote_path = true;
                self.remote_path_input.clone_from(&self.remote_path);
                self.set_input_focus(Some(SftpInput::RemotePath), cx);
            }
        }
    }

    pub(crate) fn clear_pane_filter(&mut self, pane: SftpPane) {
        let input = match pane {
            SftpPane::Local => SftpInput::LocalFilter,
            SftpPane::Remote => SftpInput::RemoteFilter,
        };
        self.input_value_mut(input).clear();
        self.ime_overrides.remove(&input);
    }

    // Reset at navigation time, not when the listing arrives: the user may
    // already be filtering the destination while it loads.
    pub(crate) fn set_browser_directory(&mut self, pane: SftpPane, path: String) {
        let (current, input) = match pane {
            SftpPane::Local => (&mut self.local_path, &mut self.local_path_input),
            SftpPane::Remote => (&mut self.remote_path, &mut self.remote_path_input),
        };
        let same_directory = if pane == SftpPane::Local && self.pair_primary_remote_id.is_none() {
            Path::new(current.as_str()) == Path::new(&path)
        } else {
            // An unresolved login directory ("") is distinct from the root ("/").
            current.is_empty() == path.is_empty()
                && current.trim_end_matches('/') == path.trim_end_matches('/')
        };
        input.clone_from(&path);
        *current = path;
        if !same_directory {
            self.clear_pane_filter(pane);
        }
    }

    pub(crate) fn apply_local_listing(&mut self, path: String, files: Vec<SftpFileEntry>) {
        self.cancel_local_listing();
        self.local_completion_task = None;
        self.completion_selection.remove(&SftpPane::Local);
        self.local_path_completion.dismiss();
        // Preserve the horizontal breadcrumb position when navigating through a long path.
        self.set_browser_directory(SftpPane::Local, path);
        self.editing_local_path = false;
        self.replace_pane_files(SftpPane::Local, files);
        self.local_selected.clear();
        self.local_last_selected = None;
        self.focused_input = None;
        self.clear_context_menu_immediately();
    }

    pub fn apply_pair_primary_path(&mut self, path: String) {
        self.local_load_pending = false;
        self.completion_selection.remove(&SftpPane::Local);
        self.local_path_completion.dismiss();
        self.set_browser_directory(SftpPane::Local, normalize_remote_path(&path));
        self.editing_local_path = false;
        self.local_selected.clear();
        self.local_last_selected = None;
        self.clear_context_menu_immediately();
        self.pair_primary_loading = true;
    }

    pub fn apply_remote_path(&mut self, path: String) {
        self.remote_path_completion.dismiss();
        self.completion_selection.remove(&SftpPane::Remote);
        // Preserve the horizontal breadcrumb position when navigating through a long path.
        self.set_browser_directory(SftpPane::Remote, path);
        self.editing_remote_path = false;
        self.remote_selected.clear();
        self.remote_last_selected = None;
        self.clear_context_menu_immediately();
    }

    pub fn toggle_sort(&mut self, pane: SftpPane, field: SftpSortField) {
        if pane == SftpPane::Remote {
            self.invalidate_tree_rows(None);
        }
        let (sort_field, sort_direction) = match pane {
            SftpPane::Local => (&mut self.local_sort_field, &mut self.local_sort_direction),
            SftpPane::Remote => (&mut self.remote_sort_field, &mut self.remote_sort_direction),
        };
        if *sort_field == field {
            *sort_direction = match *sort_direction {
                SftpSortDirection::Asc => SftpSortDirection::Desc,
                SftpSortDirection::Desc => SftpSortDirection::Asc,
            };
        } else {
            *sort_field = field;
            *sort_direction = SftpSortDirection::Asc;
        }
    }

    pub fn set_sort(
        &mut self,
        pane: SftpPane,
        field: SftpSortField,
        direction: SftpSortDirection,
    ) -> bool {
        let (sort_field, sort_direction) = match pane {
            SftpPane::Local => (&mut self.local_sort_field, &mut self.local_sort_direction),
            SftpPane::Remote => (&mut self.remote_sort_field, &mut self.remote_sort_direction),
        };
        if *sort_field == field && *sort_direction == direction {
            return false;
        }
        *sort_field = field;
        *sort_direction = direction;
        if pane == SftpPane::Remote {
            self.invalidate_tree_rows(None);
        }
        true
    }

    pub fn set_sort_case_sensitive(&mut self, case_sensitive: bool) -> bool {
        if self.sort_case_sensitive == case_sensitive {
            return false;
        }
        self.sort_case_sensitive = case_sensitive;
        self.invalidate_tree_rows(None);
        true
    }

    pub fn apply_sort_preferences(
        &mut self,
        field: SftpSortField,
        direction: SftpSortDirection,
        case_sensitive: bool,
    ) {
        self.set_sort(SftpPane::Local, field, direction);
        self.set_sort(SftpPane::Remote, field, direction);
        self.set_sort_case_sensitive(case_sensitive);
    }

    // A replacement can have the same path and length but different names or metadata.
    pub fn replace_pane_files(&mut self, pane: SftpPane, files: Vec<SftpFileEntry>) {
        self.replace_shared_files(pane, Arc::new(files));
    }

    pub(crate) fn replace_shared_files(&mut self, pane: SftpPane, files: Arc<Vec<SftpFileEntry>>) {
        if self
            .drag_state
            .as_ref()
            .is_some_and(|drag| !drag.active && drag.source_pane == pane)
        {
            self.cancel_drag_capture();
        }
        self.file_order[pane as usize] = Default::default();
        match pane {
            SftpPane::Local => {
                self.local_selected.invalidate_size();
                self.local_files = files;
            }
            SftpPane::Remote => {
                self.remote_selected.invalidate_size();
                self.remote_files = files;
            }
        }
    }

    fn ordered_files(&self, pane: SftpPane) -> (&[SftpFileEntry], std::rc::Rc<Vec<usize>>) {
        let (files, filter, field, direction) = match pane {
            SftpPane::Local => (
                &self.local_files,
                &self.local_filter,
                self.local_sort_field,
                self.local_sort_direction,
            ),
            SftpPane::Remote => (
                &self.remote_files,
                &self.remote_filter,
                self.remote_sort_field,
                self.remote_sort_direction,
            ),
        };
        (
            files,
            self.file_order[pane as usize].indices(
                files,
                filter,
                field,
                direction,
                self.sort_case_sensitive,
            ),
        )
    }

    fn selection(&self, pane: SftpPane) -> &oxideterm_gpui_file_manager::FileSelection {
        match pane {
            SftpPane::Local => &self.local_selected,
            SftpPane::Remote => &self.remote_selected,
        }
    }

    pub(crate) fn visible_selection_count(&self, pane: SftpPane) -> usize {
        let selected = self.selection(pane);
        if selected.is_empty() {
            return 0;
        }
        let (files, order) = self.ordered_files(pane);
        let index = &self.file_order[pane as usize];
        if selected.len() < order.len() && index.names(files).len() == files.len() {
            return selected
                .iter()
                .filter(|name| index.position(files, &order, name).is_some())
                .count();
        }
        order
            .iter()
            .filter(|&&i| selected.contains(&files[i].name))
            .count()
    }

    pub fn selected_names(&self, pane: SftpPane) -> Vec<String> {
        let selected = self.selection(pane);
        if selected.is_empty() {
            return Vec::new();
        }
        let (files, order) = self.ordered_files(pane);
        let index = &self.file_order[pane as usize];
        if selected.len() == 1 && index.names(files).len() == files.len() {
            return selected
                .iter()
                .filter(|name| index.position(files, &order, name).is_some())
                .cloned()
                .collect();
        }
        order
            .iter()
            .map(|&i| &files[i].name)
            .filter(|name| selected.contains(*name))
            .cloned()
            .collect()
    }

    pub fn single_selected_file(&self, pane: SftpPane) -> Option<SftpFileEntry> {
        let selected = match pane {
            SftpPane::Local => &self.local_selected,
            SftpPane::Remote => &self.remote_selected,
        };
        if selected.is_empty() {
            return None;
        }
        let (files, order) = self.ordered_files(pane);
        let index = &self.file_order[pane as usize];
        if selected.len() == 1 && index.names(files).len() == files.len() {
            let position = index.position(files, &order, selected.iter().next()?)?;
            return Some(files[order[position]].clone());
        }
        let mut matches = order
            .iter()
            .map(|&i| &files[i])
            .filter(|file| selected.contains(&file.name));
        let file = matches.next()?;
        matches.next().is_none().then(|| file.clone())
    }

    pub fn clear_selection(&mut self, pane: SftpPane) -> bool {
        match pane {
            SftpPane::Local => {
                let changed = !self.local_selected.is_empty() || self.local_last_selected.is_some();
                self.local_selected.clear();
                self.local_last_selected = None;
                changed
            }
            SftpPane::Remote => {
                let tree_changed = self.tree_selected.take().is_some();
                let changed = tree_changed
                    || !self.remote_selected.is_empty()
                    || self.remote_last_selected.is_some();
                self.remote_selected.clear();
                self.remote_last_selected = None;
                changed
            }
        }
    }

    pub fn select_all_files(&mut self, pane: SftpPane) {
        let (files, order) = self.ordered_files(pane);
        let last = order.last().map(|&index| files[index].name.clone());
        let names = order
            .iter()
            .map(|&index| files[index].name.clone())
            .collect();
        match pane {
            SftpPane::Local => {
                self.local_selected = names;
                self.local_last_selected = last;
            }
            SftpPane::Remote => {
                self.remote_selected = names;
                self.remote_last_selected = last;
            }
        }
    }

    pub fn select_file(&mut self, pane: SftpPane, name: String, modifiers: gpui::Modifiers) {
        self.active_pane = pane;
        if pane == SftpPane::Remote {
            // A filtered flat selection replaces the previously focused tree row.
            self.tree_selected = None;
        }
        self.clear_context_menu_immediately();
        let order = modifiers.shift.then(|| self.ordered_files(pane).1);
        let files = match pane {
            SftpPane::Local => &self.local_files,
            SftpPane::Remote => &self.remote_files,
        };
        let (selected, last_selected) = match pane {
            SftpPane::Local => (&mut self.local_selected, &mut self.local_last_selected),
            SftpPane::Remote => (&mut self.remote_selected, &mut self.remote_last_selected),
        };
        if let Some(order) = order
            && let Some(last) = last_selected.as_ref()
            && let (Some(start), Some(end)) = (
                self.file_order[pane as usize].position(files, &order, last),
                self.file_order[pane as usize].position(files, &order, &name),
            )
        {
            selected.clear();
            let (min, max) = (start.min(end), start.max(end));
            selected.extend(
                order[min..=max]
                    .iter()
                    .map(|&index| files[index].name.clone()),
            );
            *last_selected = Some(name);
            return;
        }
        if modifiers.platform || modifiers.control {
            if !selected.insert(name.clone()) {
                selected.remove(&name);
            }
        } else {
            selected.clear();
            selected.insert(name.clone());
        }
        *last_selected = Some(name);
    }

    pub(crate) fn navigate_files(&mut self, pane: SftpPane, key: ScrollKey, tree: bool) -> bool {
        if self.pane_loading(pane)
            || self.context_menu.is_some()
            || self.dialog.is_some()
            || self.focused_input.is_some()
        {
            return false;
        }
        let spec = sftp_file_list_virtual_spec(self.file_row_height);
        if tree {
            let tree = self.sftp_tree_data();
            let rows = tree.indices();
            let current = self
                .tree_selected
                .as_deref()
                .and_then(|path| tree.position(&rows, path));
            let Some(next) =
                key.navigate_rows(&self.remote_file_scroll, spec, current, rows.len(), true)
            else {
                return false;
            };
            let Some(file) = tree.entry(&rows[next]) else {
                return false;
            };
            self.select_tree_file(file.path.clone());
            return true;
        }

        let data = self.browser_list_data(pane);
        let indices = data.visible_indices();
        // Match the original arrow behavior: start at the first visible
        // selection, not the anchor of a possibly reversed range.
        let current = if data.selected.is_empty() {
            None
        } else if data.selected.len() < indices.len()
            && data.order.names(data.files).len() == data.files.len()
        {
            data.selected
                .iter()
                .filter_map(|name| data.order.position(data.files, &indices, name))
                .min()
        } else {
            indices
                .iter()
                .position(|&i| data.selected.contains(&data.files[i].name))
        };
        let Some(next) = key.navigate_rows(data.scroll, spec, current, indices.len(), true) else {
            return false;
        };
        self.select_file(
            pane,
            data.files[indices[next]].name.clone(),
            gpui::Modifiers::default(),
        );
        true
    }

    pub(crate) fn finish_file_drag(
        &mut self,
        pane: SftpPane,
        cx: &mut Context<Self>,
    ) -> Option<(SftpPane, SftpTransferDirection, Vec<String>)> {
        let drag = self.drag_state.take();
        let had_target = self.drag_over_pane.take().is_some();
        self.stop_drag_autoscroll();
        if had_target || drag.as_ref().is_some_and(|drag| drag.active) {
            cx.notify();
        }
        let drag = drag?;
        if self.transfer_blocked() || !drag.active || drag.source_pane == pane {
            return None;
        }
        let direction = match drag.source_pane {
            SftpPane::Local => SftpTransferDirection::Upload,
            SftpPane::Remote => SftpTransferDirection::Download,
        };
        Some((drag.source_pane, direction, drag.names))
    }

    pub fn start_drag_candidate(&mut self, pane: SftpPane, x: f32, y: f32) {
        if self.selection(pane).is_empty() {
            self.drag_state = None;
            self.stop_drag_autoscroll();
            return;
        }
        self.drag_state = Some(SftpDragState {
            source_pane: pane,
            names: Vec::new(),
            start_x: x,
            start_y: y,
            active: false,
        });
        self.drag_over_pane = None;
        self.stop_drag_autoscroll();
    }

    pub(crate) fn update_drag_activation(&mut self, x: f32, y: f32) -> bool {
        let Some(drag) = self.drag_state.as_ref() else {
            return false;
        };
        if drag.active {
            return true;
        }
        let dx = x - drag.start_x;
        let dy = y - drag.start_y;
        if (dx * dx + dy * dy).sqrt() < 5.0 {
            return false;
        }
        let names = self.selected_names(drag.source_pane);
        if names.is_empty() {
            self.cancel_drag_capture();
            return false;
        }
        let drag = self.drag_state.as_mut().unwrap();
        drag.names = names;
        drag.active = true;
        true
    }

    pub fn update_drag(&mut self, pane: SftpPane, x: f32, y: f32) -> bool {
        let Some(was_active) = self.drag_state.as_ref().map(|drag| drag.active) else {
            return false;
        };
        if !self.update_drag_activation(x, y) {
            return false;
        }
        let active_changed = !was_active;
        let pane_changed = self.drag_over_pane != Some(pane);
        if pane_changed {
            self.drag_over_pane = Some(pane);
        }
        active_changed || pane_changed
    }

    pub fn update_drag_capture(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if self.update_drag_activation(f32::from(position.x), f32::from(position.y)) {
            self.drag_autoscroll_position = Some(position);
            let changed = self.apply_drag_autoscroll(position);
            self.schedule_drag_autoscroll(cx);
            changed
        } else {
            self.stop_drag_autoscroll();
            false
        }
    }

    pub(crate) fn schedule_drag_autoscroll(&mut self, cx: &mut Context<Self>) {
        if self.drag_autoscroll_scheduled {
            return;
        }
        self.drag_autoscroll_scheduled = true;
        cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let _ = entity.update(cx, |sftp, cx| {
                sftp.drag_autoscroll_scheduled = false;
                let Some(position) = sftp.drag_autoscroll_position else {
                    return;
                };
                if !sftp.drag_state.as_ref().is_some_and(|drag| drag.active) {
                    sftp.stop_drag_autoscroll();
                    return;
                }
                if sftp.apply_drag_autoscroll(position) {
                    cx.notify();
                }
                sftp.schedule_drag_autoscroll(cx);
            });
        })
        .detach();
    }

    pub(crate) fn apply_drag_autoscroll(&self, position: Point<Pixels>) -> bool {
        uniform_list_edge_autoscroll(&self.local_file_scroll, position)
            | uniform_list_edge_autoscroll(&self.remote_file_scroll, position)
    }

    pub fn stop_drag_autoscroll(&mut self) {
        self.drag_autoscroll_position = None;
        self.drag_autoscroll_scheduled = false;
    }

    pub fn cancel_drag_capture(&mut self) -> bool {
        let had_drag = self.drag_state.take().is_some();
        let had_target = self.drag_over_pane.take().is_some();
        self.stop_drag_autoscroll();
        had_drag || had_target
    }
}

impl SftpWorkspaceEntity {
    pub fn sftp_tree_data(&self) -> SftpTreeData<'_> {
        SftpTreeData {
            order: &self.file_order[SftpPane::Remote as usize],
            root: &self.remote_files,
            tree_expanded: &self.tree_expanded,
            tree_loading: &self.tree_loading,
            tree_pending: &self.tree_pending,
            tree_children: &self.tree_children,
            remote_sort_field: self.remote_sort_field,
            remote_sort_direction: self.remote_sort_direction,
            remote_sort_case_sensitive: self.sort_case_sensitive,
        }
    }

    pub fn flatten_sftp_tree_rows(&self) -> Vec<SftpTreeRow> {
        self.sftp_tree_data().rows()
    }

    pub fn selected_tree_file(&self) -> Option<SftpFileEntry> {
        let selected = self.tree_selected.as_deref()?;
        let tree = self.sftp_tree_data();
        let rows = tree.indices();
        tree.entry(&rows[tree.position(&rows, selected)?]).cloned()
    }

    pub fn select_tree_file(&mut self, path: String) {
        self.active_pane = SftpPane::Remote;
        self.focused_input = None;
        self.clear_context_menu_immediately();
        self.remote_selected.clear();
        self.remote_last_selected = None;
        self.tree_selected = Some(path);
    }

    /// The directory represented by the visible tree focus. A selected file
    /// resolves to its containing directory; stale selections are ignored so
    /// navigation and collapse cannot leave the sync target outside the tree.
    pub fn terminal_sync_path(&self, tree_enabled: bool) -> String {
        if self.tree_mode(tree_enabled)
            && let Some(path) = self.tree_sync_directory_path()
        {
            return path;
        }
        self.remote_path.trim().to_owned()
    }

    fn tree_sync_directory_path(&self) -> Option<String> {
        let file = self.selected_tree_file()?;
        if file.file_type == SftpFileType::Directory {
            Some(file.path)
        } else {
            Some(parent_path(&file.path, true))
        }
    }
}

impl SftpWorkspaceEntity {
    pub(crate) fn pane_loading(&self, pane: SftpPane) -> bool {
        match pane {
            SftpPane::Remote => self.remote_loading,
            SftpPane::Local => self.pair_primary_loading,
        }
    }

    pub(crate) fn transfer_blocked(&self) -> bool {
        self.remote_loading || self.pair_primary_loading
    }

    fn show_loading(&self, pane: SftpPane) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.pane_loading(pane) && self.browse[pane as usize].delayed
        }
        #[cfg(target_family = "wasm")]
        self.pane_loading(pane)
    }

    // Only the renderer may borrow a cached listing. Selection, transfers
    // and mutation targets always use the authoritative file vectors.
    fn displayed_files(&self, pane: SftpPane) -> &[SftpFileEntry] {
        #[cfg(not(target_family = "wasm"))]
        if let Some(files) = &self.browse[pane as usize].preview {
            return files;
        }
        match pane {
            SftpPane::Local => &self.local_files,
            SftpPane::Remote => &self.remote_files,
        }
    }

    pub(crate) fn browser_list_data(&self, pane: SftpPane) -> SftpFileListData<'_> {
        let (filter, sort_field, sort_direction, selected, scroll, loading) = match pane {
            SftpPane::Local => (
                &self.local_filter,
                self.local_sort_field,
                self.local_sort_direction,
                &self.local_selected,
                &self.local_file_scroll,
                self.pair_primary_loading,
            ),
            SftpPane::Remote => (
                &self.remote_filter,
                self.remote_sort_field,
                self.remote_sort_direction,
                &self.remote_selected,
                &self.remote_file_scroll,
                self.remote_loading,
            ),
        };
        let mut tree = self.sftp_tree_data();
        let files = self.displayed_files(pane);
        if pane == SftpPane::Remote {
            tree.root = files;
        }
        let order = &self.file_order[pane as usize];
        #[cfg(not(target_family = "wasm"))]
        let order = if self.browse[pane as usize].preview.is_some() {
            &self.browse[pane as usize].preview_order
        } else {
            order
        };
        if pane == SftpPane::Remote {
            tree.order = order;
        }
        SftpFileListData {
            order,
            files,
            filter,
            sort_field,
            sort_direction,
            sort_case_sensitive: self.sort_case_sensitive,
            selected,
            scroll,
            loading,
            compact: self.current_surface_id == Some(SftpSurfaceId::Sidebar),
            drag_over: self.drag_over_pane == Some(pane),
            tree,
            tree_selected: self.tree_selected.as_deref(),
        }
    }
}

pub struct SftpPaneRenderSnapshot {
    pub path: String,
    pub filter: String,
    pub sort_field: SftpSortField,
    pub sort_direction: SftpSortDirection,
    pub total_count: usize,
    pub visible_count: usize,
    pub selected_count: usize,
    pub selected_size_bytes: Option<u64>,
    pub loading: bool,
    pub path_editing: bool,
    pub path_input: String,
    pub elevation: Option<oxideterm_sftp::SftpElevationInfo>,
}

fn pane_counts_and_selected_size(data: SftpFileListData<'_>) -> (usize, usize, Option<u64>) {
    let files = data.files;
    let selected = data.selected;
    let total_count = files.len();
    let visible_count = if data.filter.trim().is_empty() {
        total_count
    } else {
        data.visible_indices().len()
    };
    let size = |file: &SftpFileEntry| {
        (file.file_type != SftpFileType::Directory && file.size_known).then_some(file.size)
    };
    let selected_bytes = if selected.is_empty() {
        None
    } else if selected.len() < files.len() && data.order.names(files).len() == files.len() {
        let index = data.order.names(files);
        selected.selected_bytes(
            selected
                .iter()
                .map(|name| index.get(name.as_str()).and_then(|&i| size(&files[i]))),
        )
    } else {
        selected.selected_bytes(
            files
                .iter()
                .filter(|file| selected.contains(&file.name))
                .map(size),
        )
    };
    (total_count, visible_count, selected_bytes)
}

pub struct SftpSurfaceRenderSnapshot {
    pub init_error: Option<SftpViewError>,
    pub pane_split_ratio: f32,
    pub active_pane: SftpPane,
    pub drag_over_pane: Option<SftpPane>,
    pub focused_input: Option<SftpInput>,
    pub dialog_open: bool,
    pub context_menu: Option<SftpContextMenu>,
    pub bookmark_menu: Option<SftpBookmarkMenu>,
    pub action_menu: Option<SftpActionMenu>,
    pub local: SftpPaneRenderSnapshot,
    pub remote: SftpPaneRenderSnapshot,
}

impl SftpWorkspaceEntity {
    pub fn surface_render_snapshot(&self) -> SftpSurfaceRenderSnapshot {
        let (local_total, local_visible, local_selected_bytes) =
            pane_counts_and_selected_size(self.browser_list_data(SftpPane::Local));
        let (remote_total, remote_visible, remote_selected_bytes) =
            pane_counts_and_selected_size(self.browser_list_data(SftpPane::Remote));
        SftpSurfaceRenderSnapshot {
            init_error: self.init_error.clone(),
            pane_split_ratio: self.pane_split_ratio,
            active_pane: self.active_pane,
            drag_over_pane: self.drag_over_pane,
            focused_input: self.focused_input,
            dialog_open: self.dialog.is_some(),
            context_menu: self.context_menu.clone(),
            bookmark_menu: self.bookmark_menu,
            action_menu: self.action_menu,
            local: SftpPaneRenderSnapshot {
                path: self.local_path.clone(),
                filter: self.local_filter.clone(),
                sort_field: self.local_sort_field,
                sort_direction: self.local_sort_direction,
                total_count: local_total,
                visible_count: local_visible,
                selected_count: self.local_selected.len(),
                selected_size_bytes: local_selected_bytes,
                loading: self.show_loading(SftpPane::Local),
                path_editing: self.editing_local_path,
                path_input: self.local_path_input.clone(),
                elevation: self.pair_primary_elevation.clone(),
            },
            remote: SftpPaneRenderSnapshot {
                path: self.remote_path.clone(),
                filter: self.remote_filter.clone(),
                sort_field: self.remote_sort_field,
                sort_direction: self.remote_sort_direction,
                total_count: remote_total,
                visible_count: remote_visible,
                selected_count: self.remote_selected.len(),
                selected_size_bytes: remote_selected_bytes,
                loading: self.show_loading(SftpPane::Remote),
                path_editing: self.editing_remote_path,
                path_input: self.remote_path_input.clone(),
                elevation: self.remote_elevation.clone(),
            },
        }
    }

    pub fn schedule_context_menu_exit(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(generation) = self.context_menu_exit_generation.take() else {
            return;
        };
        // The browser state owns the exit timer; a generation prevents an old
        // timer from clearing a menu that was opened again.
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(delay).await;
            let _ = entity.update(cx, |sftp, cx| {
                if sftp.context_menu_presence.finish_exit(generation) {
                    sftp.context_menu = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, file_type: SftpFileType, size: u64, size_known: bool) -> SftpFileEntry {
        SftpFileEntry {
            name: name.to_string(),
            path: format!("/{name}"),
            file_type,
            size,
            size_known,
            modified: None,
            permissions: None,
            owner: None,
            group: None,
            is_symlink: false,
            symlink_target: None,
        }
    }

    #[test]
    fn pane_counts_and_selected_size_excludes_directories_and_tracks_filtered_rows() {
        let files = vec![
            entry("docs", SftpFileType::Directory, 4096, true),
            entry("report.log", SftpFileType::File, 1_500, true),
            entry("archive.log", SftpFileType::File, 2_500, true),
            entry("stream.log", SftpFileType::File, 999, false),
        ];
        let mut state = SftpWorkspaceEntity::default();
        state.replace_pane_files(SftpPane::Remote, files);
        *state.remote_selected = HashSet::from(["docs".to_string()]);
        assert_eq!(
            pane_counts_and_selected_size(state.browser_list_data(SftpPane::Remote)),
            (4, 4, None)
        );

        state.remote_filter = "LOG".into();
        *state.remote_selected = HashSet::from([
            "docs".to_string(),
            "report.log".to_string(),
            "archive.log".to_string(),
            "stream.log".to_string(),
        ]);
        assert_eq!(
            pane_counts_and_selected_size(state.browser_list_data(SftpPane::Remote)),
            (4, 3, Some(4_000))
        );
        assert_eq!(
            state.selected_names(SftpPane::Remote),
            ["archive.log", "report.log", "stream.log"]
        );
        // Equal-length replacement must not reuse the preceding filtered indices.
        state.replace_pane_files(
            SftpPane::Remote,
            (0..4)
                .map(|i| entry(&format!("{i}.txt"), SftpFileType::File, 1, true))
                .collect(),
        );
        assert_eq!(
            pane_counts_and_selected_size(state.browser_list_data(SftpPane::Remote)),
            (4, 0, None)
        );
        state.replace_pane_files(
            SftpPane::Remote,
            ["\0ff.log", "\0fe.log"]
                .map(|name| entry(name, SftpFileType::File, 1, true))
                .into(),
        );
        state.select_all_files(SftpPane::Remote);
        assert_eq!(
            state.selected_names(SftpPane::Remote),
            ["\0fe.log", "\0ff.log"]
        );
        state.remote_sort_direction = SftpSortDirection::Desc;
        assert_eq!(
            state.selected_names(SftpPane::Remote),
            ["\0ff.log", "\0fe.log"]
        );

        // Toggling case sensitivity must invalidate both flat order and flattened tree caches.
        state.remote_filter.clear();
        state.replace_pane_files(
            SftpPane::Remote,
            vec![
                entry("beta", SftpFileType::Directory, 0, true),
                entry("Alpha", SftpFileType::Directory, 0, true),
                entry("Zeta", SftpFileType::Directory, 0, true),
            ],
        );
        state.tree_expanded.insert("/Alpha".into());
        state.tree_children.insert(
            "/Alpha".into(),
            vec![
                entry("b.txt", SftpFileType::File, 1, true),
                entry("A.txt", SftpFileType::File, 1, true),
                entry("Z.txt", SftpFileType::File, 1, true),
            ],
        );
        state.set_sort(
            SftpPane::Remote,
            SftpSortField::Name,
            SftpSortDirection::Asc,
        );
        let row_names = |entity: &SftpWorkspaceEntity| {
            entity
                .flatten_sftp_tree_rows()
                .into_iter()
                .map(|row| row.entry.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            row_names(&state),
            ["Alpha", "A.txt", "b.txt", "Z.txt", "beta", "Zeta"]
        );
        assert!(state.set_sort_case_sensitive(true));
        assert_eq!(
            row_names(&state),
            ["Alpha", "A.txt", "Z.txt", "b.txt", "Zeta", "beta"]
        );
        assert!(state.set_sort(
            SftpPane::Remote,
            SftpSortField::Name,
            SftpSortDirection::Desc
        ));
        assert_eq!(
            row_names(&state),
            ["beta", "Zeta", "Alpha", "b.txt", "Z.txt", "A.txt"]
        );
    }
}
