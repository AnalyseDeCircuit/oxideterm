//! Mount the Session Manager with a display snapshot. The host applies emitted actions
//! and returns updated rows; the view retains its selection, search and scroll position.
use super::{
    catalog_view::{
        CatalogDispatch, CatalogIme, CatalogMount, CatalogRequest, CatalogSource, CatalogView,
        DisplayFrame,
    },
    *,
};
use crate::views::{ConnectionsEnvironment, ConnectionsEnvironmentSource};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, Render, Window, div, prelude::*,
};
use oxideterm_gpui_editor::line_edit::LineEdit;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

mod input;
mod sidebar;
pub use sidebar::CatalogLayout;

#[derive(Clone, Default)]
pub struct PortableCatalogData {
    pub items: Vec<CatalogRow>,
    /// Include explicit group paths even when a folder has no sessions.
    pub groups: Vec<String>,
    pub tunnel_status: HashMap<String, TunnelDisplayStatus>,
}

impl PortableCatalogData {
    pub fn group_paths(&self) -> HashSet<String> {
        let mut paths = HashSet::new();
        for group in self
            .groups
            .iter()
            .chain(self.items.iter().filter_map(|r| r.group.as_ref()))
        {
            add_group_path_segments(group, &mut paths);
        }
        paths
    }

    pub fn ensure_group(&mut self, group: &str) {
        if !self.groups.iter().any(|g| g == group) {
            self.groups.push(group.to_owned());
        }
    }

    pub fn upsert_row(&mut self, mut row: CatalogRow) {
        if let Some(group) = &row.group {
            self.ensure_group(group);
        }
        if let Some(existing) = self.items.iter_mut().find(|r| r.target == row.target) {
            row.last_used = existing.last_used.take();
            *existing = row;
        } else {
            self.items.push(row);
        }
    }

    pub fn rename_group(&mut self, old: &str, new: &str) -> bool {
        let paths = self.group_paths();
        if !paths.contains(old) || paths.contains(new) || session_group_path_is_within(new, old) {
            return false;
        }
        for group in self
            .groups
            .iter_mut()
            .chain(self.items.iter_mut().filter_map(|r| r.group.as_mut()))
        {
            if let Some(path) = renamed_session_group_path(group, old, new) {
                *group = path;
            }
        }
        true
    }

    pub fn delete_group(&mut self, group: &str) {
        self.groups
            .retain(|path| !session_group_path_is_within(path, group));
        for row in &mut self.items {
            if row.in_group(Some(group)) {
                row.group = None;
            }
        }
    }

    pub fn move_to_group(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        group: Option<&str>,
    ) {
        let selected: HashSet<_> = targets.iter().collect();
        for row in &mut self.items {
            if row
                .selection_target()
                .is_some_and(|target| selected.contains(&target))
            {
                row.group = group.map(str::to_owned);
            }
        }
    }
}

impl From<PortableCatalogData> for DisplayFrame {
    fn from(data: PortableCatalogData) -> Self {
        let paths = data.group_paths();
        let mut counts = HashMap::new();
        for group in data.items.iter().filter_map(|item| item.group.as_deref()) {
            let mut ancestor = Some(group);
            while let Some(path) = ancestor {
                *counts.entry(path.to_owned()).or_default() += 1;
                ancestor = path.rsplit_once('/').map(|(parent, _)| parent);
            }
        }
        let mut stored_groups: Vec<_> = paths.iter().cloned().collect();
        stored_groups.sort();
        let connectable_groups = catalog::connectable_group_paths(&data.items);
        let items = data.items;
        #[cfg(not(target_family = "wasm"))]
        let mut items = items;
        #[cfg(not(target_family = "wasm"))]
        for row in &mut items {
            row.pinyin = oxideterm_connections::PinyinSearchIndex::from_fields(
                [row.name.as_str(), row.subtitle.as_str()]
                    .into_iter()
                    .chain(row.group.as_deref())
                    .chain(row.tags.iter().map(String::as_str)),
            );
        }
        Self {
            items: items.into_iter().map(Arc::new).collect(),
            tunnel_status: Arc::new(data.tunnel_status),
            groups: Arc::new(catalog::group_tree_from_paths(paths)),
            group_counts: Arc::new(counts),
            connectable_groups: Arc::new(connectable_groups),
            stored_groups: Arc::new(stored_groups),
            ..Default::default()
        }
    }
}

struct PortableRows {
    group: Option<String>,
    group_order: Vec<String>,
    manual: Vec<String>,
    sort: (
        SessionSortField,
        SortDirection,
        SessionSortField,
        SortDirection,
    ),
    privacy: Option<bool>,
    query: String,
    frame: DisplayFrame,
}

impl PortableCatalogView {
    fn filtered_frame(&self, manager: &SessionManagerState) -> DisplayFrame {
        let sort = (
            manager.sort_field,
            manager.sort_direction,
            manager.fallback_sort_field,
            manager.fallback_sort_direction,
        );
        let privacy = self.layout.as_ref().map(|layout| layout.privacy_mode);
        if let Some(cache) = self.filtered.borrow().as_ref()
            && cache.group == manager.selected_group
            && cache.group_order == manager.group_manual_order
            && cache.sort == sort
            && cache.manual == manager.manual_order
            && cache.privacy == privacy
            && cache.query == manager.search_query
        {
            return cache.frame.clone();
        }
        let groups = if let Some(filter) = manager.selected_group.as_deref() {
            catalog::group_tree_from_paths_with_order(
                self.data
                    .stored_groups
                    .iter()
                    .filter(|p| {
                        session_group_path_is_within(p, filter)
                            || session_group_path_is_within(filter, p)
                    })
                    .cloned()
                    .collect(),
                &manager.group_manual_order,
            )
            .into()
        } else if !manager.group_manual_order.is_empty() {
            catalog::group_tree_from_paths_with_order(
                self.data.stored_groups.iter().cloned().collect(),
                &manager.group_manual_order,
            )
            .into()
        } else {
            self.data.groups.clone()
        };
        let items = {
            let items = self
                .data
                .items
                .iter()
                .filter(|row| row.in_group(manager.selected_group.as_deref()))
                .cloned();
            let mut rows = catalog::filtered_catalog(items, manager);
            if self.layout.is_some() {
                for row in &mut rows {
                    let active = self.connected.contains(row.id());
                    if !privacy.unwrap_or_default()
                        && active == row.active
                        && row.protocol_badge.is_some()
                    {
                        continue;
                    }
                    let row = Arc::make_mut(row);
                    row.active = active;
                    if self.layout.as_ref().is_some_and(|l| l.privacy_mode) {
                        row.name = oxideterm_gpui_ui::mask_display_name(&row.name, Some(&row.host));
                        row.subtitle = oxideterm_gpui_ui::mask_endpoint(&row.subtitle);
                    }
                    if row.protocol_badge.is_none() {
                        row.protocol_badge = match &row.target {
                            SessionManagerOpenTarget::Connection(_) => Some("SSH".into()),
                            SessionManagerOpenTarget::StandaloneSftp(_) => Some("SFTP".into()),
                            SessionManagerOpenTarget::Ble(_) => Some("BLE".into()),
                            _ => None,
                        };
                    }
                }
            }
            rows.into()
        };
        let frame = DisplayFrame {
            items,
            groups,
            ..self.data.clone()
        };
        self.filtered.replace(Some(PortableRows {
            group: manager.selected_group.clone(),
            group_order: manager.group_manual_order.clone(),
            manual: manager.manual_order.clone(),
            sort,
            privacy,
            query: manager.search_query.clone(),
            frame: frame.clone(),
        }));
        frame
    }

    fn frame(&self, include_items: bool, cx: &App) -> DisplayFrame {
        let mut frame = self.filtered_frame(self.manager.read(cx));
        if !include_items {
            frame.items = Arc::default();
        }
        DisplayFrame {
            items: frame.items,
            groups: frame.groups,
            group_counts: self.data.group_counts.clone(),
            connectable_groups: self.data.connectable_groups.clone(),
            stored_groups: self.data.stored_groups.clone(),
            tunnel_status: self.data.tunnel_status.clone(),
            ui_font: self
                .layout
                .as_ref()
                .map(|l| l.font.clone())
                .unwrap_or_else(|| self.environment.tokens.metrics.font_family.into()),
            chrome_divider: self.layout.as_ref().map_or_else(
                || gpui::rgb(self.environment.tokens.ui.border),
                |l| l.divider,
            ),
            sidebar_background: self.layout.as_ref().map_or_else(
                || gpui::rgb(self.environment.tokens.ui.shell_bg()),
                |l| l.background,
            ),
            privacy_mode: self.layout.as_ref().is_some_and(|l| l.privacy_mode),
            sidebar_sort_anchor: self.sidebar_sort_anchor,
            show_protocol_badges: self.layout.as_ref().is_none_or(|l| l.show_badges),
            horizontal_chrome_width: self.layout.as_ref().map_or(0., |l| l.chrome_width),
            has_background: self.layout.as_ref().is_some_and(|l| l.wallpaper),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub enum PortableCatalogEvent {
    OpenInTab,
    TogglePrivacyMode,
    OpenFiles(String),
    Connect {
        target: SessionManagerOpenTarget,
        open_sftp: bool,
    },
    /// One event for a whole Connect Group click. The host applies its batch
    /// policy instead of racing per-row `Connect` events (for example the web
    /// host pairs BLE only with already paired devices, because a second
    /// `requestDevice` call would dismiss the first browser chooser).
    ConnectGroup(Vec<SessionManagerOpenTarget>),
    Edit(SessionManagerOpenTarget),
    Delete(Vec<SessionManagerSelectionTarget>),
    Duplicate(String),
    Test(String),
    StartTunnel(String),
    StopTunnel(String),
    CreateConnection {
        group: Option<String>,
    },
    CreateGroup(String),
    RenameGroup {
        old: String,
        new: String,
    },
    DeleteGroup(String),
    MoveToGroup {
        targets: Vec<SessionManagerSelectionTarget>,
        group: Option<String>,
    },
    BatchAdd,
    ImportSshConfig(String),
    OpenSshConfigImporter,
    LoadDiscovery(String),
    RefreshDiscovery(String),
    EditDiscoverySource(String),
    OpenImporters,
}

/// Mount with `cx.new` and subscribe to [`PortableCatalogEvent`] on the returned entity.
/// Replacing a snapshot keeps this mount's search, sort, and surviving selections.
pub struct PortableCatalogView {
    // Runtime presence is not part of the persisted catalog or its last-used ordering.
    connected: HashSet<String>,
    layout: Option<CatalogLayout>,
    sidebar_sort_anchor: Option<oxideterm_gpui_ui::select::OverlayAnchor>,
    sidebar: Option<sidebar::SidebarViews>,
    manager: Entity<SessionManagerState>,
    body: Entity<CatalogView>,
    dialogs: Entity<CatalogView>,
    data: DisplayFrame,
    filtered: std::cell::RefCell<Option<PortableRows>>,
    environment: ConnectionsEnvironment,
    focus: FocusHandle,
    search: LineEdit,
    group_name: LineEdit,
    tooltip: Option<(String, String, f32, f32)>,
}

impl EventEmitter<PortableCatalogEvent> for PortableCatalogView {}
impl Focusable for PortableCatalogView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PortableCatalogView {
    pub fn new(
        data: PortableCatalogData,
        env: ConnectionsEnvironment,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::mount(data, env, true, cx)
    }

    pub fn browser_workspace(
        data: PortableCatalogData,
        env: ConnectionsEnvironment,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::mount(data, env, false, cx)
    }

    fn mount(
        data: PortableCatalogData,
        env: ConnectionsEnvironment,
        host_tools: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        // Default only creates interaction state; the desktop constructor also starts delivery.
        let manager = cx.new(|_| SessionManagerState::default());
        let owner = cx.weak_entity();
        let theme: ConnectionsEnvironmentSource =
            Rc::new(move |cx| Some(owner.upgrade()?.read(cx).environment.clone()));
        let owner = cx.weak_entity();
        let query: CatalogSource = Rc::new(move |include_items, cx| {
            Some(owner.upgrade()?.read(cx).frame(include_items, cx))
        });
        let owner = cx.weak_entity();
        let dispatch: CatalogDispatch = Rc::new(move |request, window, cx| {
            let _ = owner.update(cx, |view, cx| view.dispatch(request, window, cx));
        });
        let owner = cx.weak_entity();
        let ime: CatalogIme =
            Rc::new(move |field, cx| owner.upgrade()?.read(cx).ime_frame(field, cx));
        let mut mount = |kind| {
            cx.new(|cx| {
                let mut view = CatalogView::mount(
                    kind,
                    manager.clone(),
                    theme.clone(),
                    query.clone(),
                    ime.clone(),
                    dispatch.clone(),
                    cx,
                );
                view.host_tools = host_tools;
                view
            })
        };
        let body = mount(CatalogMount::Main);
        let dialogs = mount(CatalogMount::Dialogs);
        cx.observe(&manager, |view, manager, cx| {
            view.sync_fields(manager.read(cx));
            cx.notify();
        })
        .detach();
        Self {
            connected: HashSet::new(),
            layout: None,
            sidebar_sort_anchor: None,
            sidebar: None,
            manager,
            body,
            dialogs,
            data: data.into(),
            filtered: Default::default(),
            environment: env,
            focus: cx.focus_handle(),
            search: Default::default(),
            group_name: Default::default(),
            tooltip: None,
        }
    }
    pub fn with_file_action(
        self,
        allowed: impl Fn(&str, &App) -> bool + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let owner = cx.weak_entity();
        self.body.update(cx, |body, _| {
            body.open_files = Some(Box::new(super::catalog_view::FileAction {
                allowed: Box::new(allowed),
                open: Box::new(move |id, cx| {
                    let _ = owner.update(cx, |_, cx| cx.emit(PortableCatalogEvent::OpenFiles(id)));
                }),
            }));
        });
        self
    }

    pub fn set_node_connected(&mut self, id: &str, connected: bool, cx: &mut Context<Self>) {
        let changed = if connected {
            self.connected.insert(id.to_owned())
        } else {
            self.connected.remove(id)
        };
        if changed {
            self.filtered.get_mut().take();
            App::notify(cx, self.body.entity_id());
        }
    }

    pub fn set_catalog_data(&mut self, data: PortableCatalogData, cx: &mut Context<Self>) {
        self.filtered.get_mut().take();
        self.data = data.into();
        self.manager.update(cx, |s, cx| {
            let has_group = |path: &String| self.data.stored_groups.binary_search(path).is_ok();
            s.expanded_groups.retain(has_group);
            s.collapsed_groups.retain(has_group);
            if s.selected_group
                .as_ref()
                .is_some_and(|group| !has_group(group))
            {
                s.selected_group = None;
            }
            if s.row_action_menu
                .as_ref()
                .is_some_and(|menu| match &menu.target {
                    SessionManagerRowActionTarget::GroupRoot => false,
                    SessionManagerRowActionTarget::Group(group) => !has_group(group),
                    row => row
                        .open_target()
                        .is_some_and(|target| !self.data.items.iter().any(|r| r.target == target)),
                })
            {
                s.row_action_menu = None;
            }
            cx.notify();
        });
        self.prune_selection(cx);
        self.refresh(cx);
    }
    pub fn set_environment(&mut self, env: ConnectionsEnvironment, cx: &mut Context<Self>) {
        self.environment = env;
        self.refresh(cx);
    }
    pub fn set_renamed_catalog_data(
        &mut self,
        data: PortableCatalogData,
        old: &str,
        new: &str,
        cx: &mut Context<Self>,
    ) {
        self.manager.update(cx, |state, _| {
            if let Some(group) = &mut state.selected_group
                && let Some(path) = renamed_session_group_path(group, old, new)
            {
                *group = path;
            }
            state.expanded_groups = state
                .expanded_groups
                .drain()
                .map(|g| renamed_session_group_path(&g, old, new).unwrap_or(g))
                .collect();
            state.collapsed_groups = state
                .collapsed_groups
                .drain()
                .map(|g| renamed_session_group_path(&g, old, new).unwrap_or(g))
                .collect();
            state.expand_group_path_in_state(new);
        });
        self.set_catalog_data(data, cx);
    }
    /// Restrict the catalog to a group and its descendants, or show all groups with None.
    pub fn set_group_filter(&mut self, group: Option<String>, cx: &mut Context<Self>) {
        self.manager.update(cx, |state, cx| {
            if let Some(path) = &group {
                state.expand_group_path_in_state(path);
            }
            state.selected_group = group;
            cx.notify();
        });
        self.prune_selection(cx);
    }
    fn prune_selection(&self, cx: &mut App) {
        let state = self.manager.read(cx);
        if state.selected_items.is_empty() && state.selection_anchor.is_none() {
            return;
        }
        let visible = self
            .filtered_frame(state)
            .items
            .iter()
            .filter_map(CatalogEntry::selection_target)
            .collect();
        self.manager
            .update(cx, |s, cx| s.retain_selection_targets(visible, cx));
    }
    fn refresh(&self, cx: &mut Context<Self>) {
        App::notify(cx, self.body.entity_id());
        App::notify(cx, self.dialogs.entity_id());
        if let Some(sidebar) = &self.sidebar {
            App::notify(cx, sidebar.search.entity_id());
            App::notify(cx, sidebar.button.entity_id());
        }
        cx.notify();
    }

    fn dispatch(
        &mut self,
        request: CatalogRequest,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        use CatalogRequest::*;
        match request {
            Catalog(action) => self.action(action, cx),
            FocusSessionInput(field, event) => {
                if let Some(window) = window {
                    window.focus(&self.focus, cx);
                }
                self.manager.update(cx, |s, cx| {
                    s.focused_input = Some(field);
                    s.focused_basic_dialog_footer_action = None;
                    cx.notify();
                });
                if let Some(edit) = self.edit_mut(field) {
                    edit.marked = None;
                    edit.select_at(&event, true);
                }
            }
            DragInputSelection(event) => {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(edit) = self.active_edit_mut(cx)
                    && let Some(caret) = edit.offset(event.position, true)
                {
                    edit.caret = caret;
                } else {
                    return;
                }
            }
            ClearComposition => {
                self.search.marked = None;
                self.group_name.marked = None;
            }
            ToggleCatalogSidebarSearch => {
                self.toggle_sidebar_search(window, cx);
            }
            QueueTooltip { id, label, x, y } => {
                self.tooltip = Some((id, label, x, y));
                cx.notify();
                return;
            }
            ClearTooltip(id) => {
                if !self.tooltip.as_ref().is_some_and(|t| t.0 == id) {
                    return;
                }
                self.tooltip = None;
                cx.notify();
                return;
            }
        }
        self.refresh(cx);
    }

    fn action(&mut self, action: CatalogAction, cx: &mut Context<Self>) {
        use CatalogAction as A;
        use PortableCatalogEvent as E;
        let event = match action {
            A::Open {
                target: SessionManagerOpenTarget::Tunnel(id),
                ..
            } => {
                if self
                    .data
                    .tunnel_status
                    .get(&id)
                    .is_some_and(|s| s.can_stop())
                {
                    return;
                }
                E::StartTunnel(id)
            }
            A::Open { target, open_sftp } => E::Connect { target, open_sftp },
            A::OpenSftpConsole(target) => E::Connect {
                target,
                open_sftp: true,
            },
            A::Edit(target) => E::Edit(target),
            A::EditSelected(_) => return,
            A::Duplicate(id) => E::Duplicate(id),
            A::Test(id) => E::Test(id),
            A::NewConnectionInGroup(group) => E::CreateConnection {
                group: (!group.is_empty()).then_some(group),
            },
            A::OpenSshConfigImporter => E::OpenSshConfigImporter,
            A::ImportSshConfig(alias) => E::ImportSshConfig(alias),
            A::LoadDiscovery(source) => E::LoadDiscovery(source),
            A::RefreshDiscovery(source) => E::RefreshDiscovery(source),
            A::EditDiscoverySource(source) => E::EditDiscoverySource(source),
            A::OpenImporters => E::OpenImporters,
            A::ShowBatchAdd => E::BatchAdd,
            A::TogglePrivacyMode => E::TogglePrivacyMode,
            A::StopTunnel(id) => E::StopTunnel(id),
            A::StartTunnels(ids) => {
                for id in ids {
                    if !self
                        .data
                        .tunnel_status
                        .get(&id)
                        .is_some_and(|s| s.can_stop())
                    {
                        cx.emit(E::StartTunnel(id));
                    }
                }
                return;
            }
            A::ConnectGroup(group) => {
                let targets: Vec<SessionManagerOpenTarget> = self
                    .data
                    .items
                    .iter()
                    .filter(|row| row.is_group_connect_member(&group))
                    .map(|row| row.target.clone())
                    .collect();
                if targets.is_empty() {
                    return;
                }
                E::ConnectGroup(targets)
            }
            A::Move { targets, group } => E::MoveToGroup { targets, group },
            A::SetSort { .. } => return,
            A::Reorder {
                targets,
                target,
                group,
                placement,
                visible_siblings,
            } => {
                let moved_keys = targets.iter().map(|t| t.order_key()).collect::<Vec<_>>();
                let target_key = target.order_key();
                let moving: HashSet<_> = targets.iter().collect();
                let needs_move = self.data.items.iter().any(|row| {
                    row.group() != group.as_deref()
                        && row
                            .selection_target()
                            .is_some_and(|id| moving.contains(&id))
                });
                self.manager.update(cx, |manager, cx| {
                    catalog::reorder_manual_keys(
                        &mut manager.manual_order,
                        &visible_siblings,
                        &moved_keys,
                        &target_key,
                        placement,
                    );
                    manager.sort_field = SessionSortField::Custom;
                    cx.notify();
                });
                if needs_move {
                    E::MoveToGroup { targets, group }
                } else {
                    return;
                }
            }
            A::ReorderGroup {
                source,
                target,
                placement,
                visible_siblings,
            } => {
                self.manager.update(cx, |manager, cx| {
                    catalog::reorder_manual_keys(
                        &mut manager.group_manual_order,
                        &visible_siblings,
                        &[source],
                        &target,
                        placement,
                    );
                    cx.notify();
                });
                return;
            }
            A::MoveSelected(group) => {
                let targets = self
                    .manager
                    .read(cx)
                    .selected_items
                    .iter()
                    .cloned()
                    .collect();
                self.manager.update(cx, |s, cx| {
                    s.show_batch_move = false;
                    cx.notify();
                });
                E::MoveToGroup { targets, group }
            }
            A::SaveGroup => {
                let state = self.manager.read(cx);
                if !state.can_save_group() {
                    return;
                }
                let Some(editor) = &state.group_editor else {
                    return;
                };
                let (parent, old) = match editor {
                    SessionManagerGroupEditor::Create { parent_path } => (parent_path, None),
                    SessionManagerGroupEditor::Rename {
                        old_path,
                        parent_path,
                    } => (parent_path, Some(old_path.clone())),
                };
                let Some(new) =
                    session_group_path_from_leaf(parent.as_deref(), &state.group_name_draft)
                else {
                    return;
                };
                self.manager
                    .update(cx, SessionManagerState::cancel_group_editor);
                match old {
                    Some(old) => E::RenameGroup { old, new },
                    None => E::CreateGroup(new),
                }
            }
            A::Delete(row) => {
                let name = row
                    .open_target()
                    .and_then(|target| self.data.items.iter().find(|item| item.target == target))
                    .map(|item| item.name.clone());
                self.manager
                    .update(cx, |s, cx| s.request_display_delete(row, name, cx));
                return;
            }
            A::ConfirmDelete => {
                let deletion = self
                    .manager
                    .update(cx, SessionManagerState::take_catalog_deletion);
                match deletion {
                    Some(CatalogDeletion::Group(name)) => {
                        self.manager.update(cx, |state, cx| {
                            state.show_group_manager =
                                std::mem::take(&mut state.reopen_group_manager_after_delete);
                            cx.notify();
                        });
                        E::DeleteGroup(name)
                    }
                    Some(CatalogDeletion::Single(target)) => E::Delete(vec![target]),
                    Some(CatalogDeletion::Batch(targets)) => E::Delete(targets),
                    None => return,
                }
            }
            A::CloseSidebarSort => {
                self.manager
                    .update(cx, |s, cx| s.set_sidebar_sort_open(false, cx));
                return;
            }
            A::NewGroup
            | A::NewSubgroup(_)
            | A::RenameGroup(_)
            | A::CloseGroupManager
            | A::CancelGroupEditor
            | A::DeleteSelected
            | A::CancelDelete => return,
        };
        cx.emit(event);
    }
}

impl Render for PortableCatalogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self
            .layout
            .as_ref()
            .filter(|layout| layout.sidebar)
            .cloned();
        let content = if let Some(layout) = &sidebar {
            self.render_sidebar(layout, cx)
        } else {
            self.body.clone().into_any_element()
        };
        let state = self.manager.read(cx);
        let dialogs =
            if sidebar.is_some() && (state.show_group_manager || state.delete_confirm.is_some()) {
                let size = window.viewport_size();
                gpui::deferred(
                    gpui::anchored()
                        .position_mode(gpui::AnchoredPositionMode::Window)
                        .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                        .child(
                            div()
                                .relative()
                                .w(size.width)
                                .h(size.height)
                                .child(self.dialogs.clone()),
                        ),
                )
                .into_any_element()
            } else {
                self.dialogs.clone().into_any_element()
            };
        let focus = self.focus.clone();
        let owner = cx.entity();
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(|view, _, window, cx| {
                window.focus(&view.focus, cx);
                view.manager
                    .update(cx, SessionManagerState::clear_input_focus);
            }))
            .on_key_down(cx.listener(Self::key))
            .child(content)
            .child(dialogs)
            .children(self.tooltip.as_ref().map(|(_, label, x, y)| {
                gpui::deferred(
                    gpui::anchored()
                        .position(gpui::point(gpui::px(*x), gpui::px(*y)))
                        .position_mode(gpui::AnchoredPositionMode::Window)
                        .child(oxideterm_gpui_ui::tooltip::tooltip_view(
                            self.environment.tokens,
                            label.clone(),
                            None,
                            cx,
                        )),
                )
            }))
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            gpui::ElementInputHandler::new(bounds, owner),
                            cx,
                        )
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
