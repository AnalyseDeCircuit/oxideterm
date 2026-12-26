//! Each mount retains its own virtual list. Selection and hover are not layout inputs.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    List,
    Grid(usize, usize, oxideterm_i18n::Locale),
    Tree { sidebar: bool },
}

type Targets = Arc<[SessionManagerSelectionTarget]>;

pub(super) struct Layout {
    mode: Mode,
    items: SharedRows,
    groups: Arc<GroupTree>,
    expanded: HashSet<String>,
    collapsed: HashSet<String>,
    default_open: bool,
    searching: bool,
    discovery: Vec<DiscoveryCatalogGroup>,
    open_sources: HashSet<Vec<String>>,
    visible: Targets,
    all: Targets,
    pub(super) tree: Arc<[SessionManagerTreeRow]>,
    pub(super) grid: Arc<[SessionManagerGridRow]>,
    pub(super) rails: Arc<[(Vec<bool>, bool)]>,
    pub(super) members: std::cell::OnceCell<HashMap<String, Targets>>,
}

impl Layout {
    fn matches(
        &self,
        mode: Mode,
        items: &SharedRows,
        groups: &Arc<GroupTree>,
        manager: &SessionManagerState,
    ) -> bool {
        self.mode == mode
            && Arc::ptr_eq(items, &self.items)
            && Arc::ptr_eq(groups, &self.groups)
            && (!matches!(mode, Mode::Tree { .. })
                || (self.default_open == manager.expand_groups_by_default
                    && self.expanded == manager.expanded_groups
                    && self.collapsed == manager.collapsed_groups
                    && self.searching == manager.search_active()
                    && self.discovery == manager.discovery_groups
                    && self.open_sources == manager.expanded_discovery))
    }
}

impl CatalogView {
    pub(super) fn prepare_layout(
        &mut self,
        mode: Mode,
        items: &SharedRows,
        cx: &mut Context<Self>,
    ) {
        let manager = self.session_manager.read(cx);
        let groups = &self.environment.groups;
        if !self
            .layout
            .as_ref()
            .is_some_and(|layout| layout.matches(mode, items, groups, manager))
        {
            let mut layout = Layout {
                mode,
                items: items.clone(),
                groups: groups.clone(),
                expanded: manager.expanded_groups.clone(),
                collapsed: manager.collapsed_groups.clone(),
                default_open: manager.expand_groups_by_default,
                searching: manager.search_active(),
                discovery: manager.discovery_groups.clone(),
                open_sources: manager.expanded_discovery.clone(),
                visible: Arc::default(),
                all: Arc::default(),
                tree: Arc::default(),
                grid: Arc::default(),
                rails: Arc::default(),
                members: Default::default(),
            };
            let mut seen = HashSet::new();
            layout.all = items
                .iter()
                .filter_map(|row| row.selection_target())
                .filter(|target| seen.insert(target.clone()))
                .collect();
            layout.visible = match mode {
                Mode::List => {
                    self.sync_session_manager_main_list_state(items, cx);
                    layout.all.clone()
                }
                Mode::Grid(columns, recent, _) => {
                    layout.grid = session_manager_grid_rows(
                        items,
                        &groups.0,
                        self.i18n.t("sessionManager.views.recent"),
                        self.i18n.t("sessionManager.views.hosts"),
                        columns,
                        recent,
                    )
                    .into();
                    self.sync_session_manager_grid_list_state(&layout.grid, items, cx);
                    session_manager_grid_visible_targets(&layout.grid, items).into()
                }
                Mode::Tree { sidebar } => {
                    layout.tree = session_manager_tree_with_sources(
                        items,
                        &groups.0,
                        &groups.1,
                        layout.default_open,
                        &layout.expanded,
                        &layout.collapsed,
                        &layout.discovery,
                        &layout.open_sources,
                        layout.searching,
                    )
                    .into();
                    if sidebar {
                        layout.rails = super::super::catalog::tree_rails(&layout.tree).into();
                        self.sync_session_manager_sidebar_tree_list_state(&layout.tree, items, cx);
                    } else {
                        self.sync_session_manager_tree_list_state(&layout.tree, items, cx);
                    }
                    session_manager_tree_visible_targets(&layout.tree, items).into()
                }
            };
            self.layout = Some(layout);
        }
        let layout = self.layout.as_ref().expect("prepared layout");
        if !Arc::ptr_eq(&manager.visible_selection_targets, &layout.visible)
            || !Arc::ptr_eq(&manager.all_selection_targets, &layout.all)
        {
            self.session_manager.update(cx, |manager, _| {
                manager.visible_selection_targets = layout.visible.clone();
                manager.all_selection_targets = layout.all.clone();
            });
        }
    }
}
