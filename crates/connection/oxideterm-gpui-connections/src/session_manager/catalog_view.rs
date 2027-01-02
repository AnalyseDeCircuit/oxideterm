// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use gpui::{
    AnchoredPositionMode, AnyElement, App, Context, Corner, Div, Entity, MouseButton,
    MouseDownEvent, MouseMoveEvent, Point, Render, Rgba, ScrollHandle, SharedString, Subscription,
    Window, anchored, deferred, div, prelude::*, px, rgb, rgba,
};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions,
    },
    checkbox,
    context_menu::{
        ContextMenuActionableStyle, context_menu_action, context_menu_actionable_row,
        context_menu_event_boundary,
    },
    dropdown_menu::{dropdown_menu_content, dropdown_menu_separator},
    icons::LucideIcon,
    modal::overlay_content_boundary,
    select::{OverlayAnchor, SelectAnchorId},
    text_input::{TextInputView, text_input_anchor_probe, text_input_with_viewport},
    virtual_list::{
        TauriVirtualListSpec, sync_tauri_variable_list_state_by_signatures, tauri_virtual_list,
    },
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

use super::catalog::{
    session_manager_display_item_signature, session_manager_grid_row_signature,
    session_manager_grid_rows, session_manager_grid_visible_targets,
    session_manager_tree_row_signature, session_manager_tree_visible_targets,
};
use super::*;
use crate::views::{ConnectionImeFrame, ConnectionsEnvironmentSource};
#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
pub(super) use desktop::NativeDirectory;
type SharedRows = Arc<[Arc<CatalogRow>]>;
type GroupTree = (Vec<String>, HashMap<String, Vec<String>>);

mod group_dialogs;
pub mod header;
mod layout;
mod rows;
mod surface;

#[derive(Clone)]
pub struct CatalogEnvironment {
    pub edit_targets: Option<Arc<Vec<SessionManagerOpenTarget>>>,
    pub items: SharedRows,
    pub groups: Arc<GroupTree>,
    pub group_counts: Arc<HashMap<String, usize>>,
    /// Group paths with at least one openable (non-tunnel) member, including
    /// ancestors. Connect Group menus read this instead of `items`, which the
    /// content render takes before menus draw.
    pub connectable_groups: Arc<HashSet<String>>,
    pub has_tunnels: bool,
    pub tunnel_status: Arc<HashMap<String, TunnelDisplayStatus>>,
    pub disabled_tunnels: Arc<HashSet<String>>,
    pub horizontal_chrome_width: f32,
    pub chrome_divider: Rgba,
    pub has_background: bool,
    pub ui_font: SharedString,
    pub sidebar_background: Rgba,
    pub sidebar_sort_anchor: Option<OverlayAnchor>,
    pub stored_groups: Arc<Vec<String>>,
    pub show_protocol_badges: bool,
    pub sftp_console_enabled: bool,
    pub privacy_mode: bool,
}

impl Default for CatalogEnvironment {
    fn default() -> Self {
        Self {
            edit_targets: None,
            items: Default::default(),
            groups: Default::default(),
            group_counts: Default::default(),
            connectable_groups: Default::default(),
            has_tunnels: false,
            tunnel_status: Default::default(),
            disabled_tunnels: Default::default(),
            horizontal_chrome_width: 0.,
            chrome_divider: Default::default(),
            has_background: false,
            ui_font: Default::default(),
            sidebar_background: Default::default(),
            sidebar_sort_anchor: None,
            stored_groups: Default::default(),
            show_protocol_badges: true,
            sftp_console_enabled: false,
            privacy_mode: false,
        }
    }
}

pub(super) enum CatalogRequest {
    Catalog(CatalogAction),
    FocusSessionInput(SessionManagerInput, MouseDownEvent),
    DragInputSelection(MouseMoveEvent),
    ClearComposition,
    ToggleCatalogSidebarSearch,
    QueueTooltip {
        id: String,
        label: String,
        x: f32,
        y: f32,
    },
    ClearTooltip(String),
}
use CatalogRequest as Request;

pub(super) type CatalogDispatch = Rc<dyn Fn(CatalogRequest, Option<&mut Window>, &mut App)>;
pub(super) type DisplayFrame = CatalogEnvironment;
pub(super) type CatalogSource = Rc<dyn Fn(bool, &App) -> Option<DisplayFrame>>;
pub(super) type CatalogIme = Rc<dyn Fn(SessionManagerInput, &App) -> Option<ConnectionImeFrame>>;

#[derive(Clone)]
pub enum CatalogAction {
    Open {
        target: SessionManagerOpenTarget,
        open_sftp: bool,
    },
    OpenSftpConsole(SessionManagerOpenTarget),
    Edit(SessionManagerOpenTarget),
    EditSelected(Vec<SessionManagerOpenTarget>),
    Delete(SessionManagerRowActionTarget),
    DeleteSelected,
    Duplicate(String),
    Test(String),
    ImportSshConfig(String),
    OpenSshConfigImporter,
    LoadDiscovery(String),
    RefreshDiscovery(String),
    EditDiscoverySource(String),
    OpenImporters,
    NewConnectionInGroup(String),
    NewGroup,
    NewSubgroup(String),
    RenameGroup(String),
    ConnectGroup(String),
    Move {
        targets: Vec<SessionManagerSelectionTarget>,
        group: Option<String>,
    },
    SetSort {
        field: SessionSortField,
        direction: SortDirection,
    },
    Reorder {
        targets: Vec<SessionManagerSelectionTarget>,
        target: SessionManagerSelectionTarget,
        group: Option<String>,
        placement: SessionManagerDropPlacement,
        visible_siblings: Vec<String>,
    },
    ReorderGroup {
        source: String,
        target: String,
        placement: SessionManagerDropPlacement,
        visible_siblings: Vec<String>,
    },
    StopTunnel(String),
    StartTunnels(Vec<String>),
    ShowBatchAdd,
    TogglePrivacyMode,
    MoveSelected(Option<String>),
    CloseSidebarSort,
    CloseGroupManager,
    CancelGroupEditor,
    SaveGroup,
    CancelDelete,
    ConfirmDelete,
}

#[derive(Clone, Copy)]
pub(crate) enum CatalogMount {
    Main,
    Rows,
    Dialogs,
    SidebarSearch,
    SidebarSearchButton,
}

pub(super) struct FileAction {
    pub allowed: Box<dyn Fn(&str, &App) -> bool>,
    pub open: Box<dyn Fn(String, &mut App)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CatalogDropTarget {
    Item(SessionManagerSelectionTarget),
    Group(String),
}

pub(crate) struct CatalogView {
    pub(super) host_tools: bool,
    pub(super) mount: CatalogMount,
    pub(super) open_files: Option<Box<FileAction>>,
    session_manager: Entity<SessionManagerState>,
    _observation: Subscription,
    tokens: ThemeTokens,
    i18n: I18n,
    theme: ConnectionsEnvironmentSource,
    query: CatalogSource,
    dispatch: CatalogDispatch,
    environment: DisplayFrame,
    layout: Option<layout::Layout>,
    drag_selection: std::cell::OnceCell<Arc<[SessionManagerSelectionTarget]>>,
    anchors: RefCell<HashMap<SelectAnchorId, OverlayAnchor>>,
    drop_indicator: Option<(CatalogDropTarget, SessionManagerDropPlacement)>,
    batch_move_scroll: ScrollHandle,
    group_scroll: ScrollHandle,
    ime: CatalogIme,
}

impl CatalogView {
    pub(super) fn mount(
        mount: CatalogMount,
        manager: Entity<SessionManagerState>,
        theme: ConnectionsEnvironmentSource,
        query: CatalogSource,
        ime: CatalogIme,
        dispatch: CatalogDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        let observation = cx.observe(&manager, |_, _, cx| cx.notify());
        Self {
            host_tools: true,
            open_files: None,
            mount,
            session_manager: manager,
            _observation: observation,
            tokens: oxideterm_theme::default_tokens(),
            i18n: I18n::new(oxideterm_i18n::Locale::En),
            theme,
            query,
            dispatch,
            environment: Default::default(),
            layout: None,
            drag_selection: Default::default(),
            anchors: RefCell::new(HashMap::new()),
            drop_indicator: None,
            batch_move_scroll: ScrollHandle::new(),
            group_scroll: ScrollHandle::new(),
            ime,
        }
    }

    pub(super) fn sibling(&self, kind: CatalogMount, cx: &mut Context<Self>) -> Self {
        let mut view = Self::mount(
            kind,
            self.session_manager.clone(),
            self.theme.clone(),
            self.query.clone(),
            self.ime.clone(),
            self.dispatch.clone(),
            cx,
        );
        view.host_tools = self.host_tools;
        view
    }

    fn action(&self, action: CatalogAction, window: Option<&mut Window>, cx: &mut App) {
        use CatalogAction as Action;
        if !self.host_tools
            && matches!(
                action,
                Action::Test(_)
                    | Action::ShowBatchAdd
                    | Action::TogglePrivacyMode
                    | Action::OpenImporters
            )
        {
            return;
        }
        let reset_composition = match action {
            Action::NewGroup | Action::NewSubgroup(_) => {
                let parent_path = match action {
                    Action::NewSubgroup(group) => Some(group),
                    _ => None,
                };
                self.session_manager.update(cx, |manager, cx| {
                    manager.open_group_editor(
                        SessionManagerGroupEditor::Create { parent_path },
                        String::new(),
                        cx,
                    );
                });
                true
            }
            Action::RenameGroup(group) => {
                self.session_manager
                    .update(cx, |manager, cx| manager.rename_group_editor(group, cx));
                true
            }
            Action::CloseGroupManager => {
                self.session_manager
                    .update(cx, SessionManagerState::close_session_group_manager);
                true
            }
            Action::CancelGroupEditor => {
                self.session_manager
                    .update(cx, SessionManagerState::cancel_group_editor);
                true
            }
            Action::Delete(SessionManagerRowActionTarget::Group(group)) => {
                self.session_manager.update(cx, |manager, cx| {
                    manager.request_delete_session_group(group, cx)
                });
                false
            }
            Action::DeleteSelected => {
                self.session_manager
                    .update(cx, SessionManagerState::request_selected_delete);
                false
            }
            Action::CancelDelete => {
                self.session_manager
                    .update(cx, SessionManagerState::cancel_delete);
                false
            }
            action => return (self.dispatch)(Request::Catalog(action), window, cx),
        };
        if reset_composition {
            (self.dispatch)(Request::ClearComposition, None, cx);
        }
    }

    fn open_session_manager_target_with_sftp(
        &self,
        target: SessionManagerOpenTarget,
        open_sftp: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.action(CatalogAction::Open { target, open_sftp }, Some(window), cx);
    }

    fn move_dragged_sessions_to_group(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        group: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.set_drop_indicator(None, cx);
        self.action(
            CatalogAction::Move {
                targets: targets.to_vec(),
                group: group.map(str::to_owned),
            },
            None,
            cx,
        );
    }

    fn set_drop_indicator(
        &mut self,
        next: Option<(CatalogDropTarget, SessionManagerDropPlacement)>,
        cx: &mut Context<Self>,
    ) {
        if self.drop_indicator != next {
            self.drop_indicator = next;
            cx.notify();
        }
    }

    fn current_drop_placement(
        &self,
        target: &CatalogDropTarget,
    ) -> Option<SessionManagerDropPlacement> {
        self.drop_indicator
            .as_ref()
            .and_then(|(active, placement)| (active == target).then_some(*placement))
    }

    fn take_drop_placement(
        &mut self,
        target: &CatalogDropTarget,
        cx: &mut Context<Self>,
    ) -> SessionManagerDropPlacement {
        let placement = self
            .current_drop_placement(target)
            .unwrap_or(SessionManagerDropPlacement::After);
        self.set_drop_indicator(None, cx);
        placement
    }

    fn reorder_dragged_sessions(
        &mut self,
        targets: &[SessionManagerSelectionTarget],
        target: SessionManagerSelectionTarget,
        group: Option<String>,
        placement: SessionManagerDropPlacement,
        visible_siblings: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.action(
            CatalogAction::Reorder {
                targets: targets.to_vec(),
                target,
                group,
                placement,
                visible_siblings,
            },
            None,
            cx,
        );
    }

    fn reorder_dragged_group(
        &mut self,
        source: String,
        target: String,
        placement: SessionManagerDropPlacement,
        visible_siblings: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.action(
            CatalogAction::ReorderGroup {
                source,
                target,
                placement,
                visible_siblings,
            },
            None,
            cx,
        );
    }

    fn render_sidebar_empty_state(
        &self,
        icon: LucideIcon,
        title_id: &'static str,
        title: String,
        subtitle: Option<(&'static str, String)>,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let metrics = self.tokens.metrics;
        let theme = self.tokens.ui;
        div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(metrics.empty_sidebar_padding_x))
            .py_4()
            // Place the empty state at the upper golden-ratio point (38.2% / 61.8%).
            .child(div().flex_basis(px(0.0)).flex_grow(1.0))
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().mb(px(10.0)).child(Self::render_lucide_icon(
                        icon,
                        22.0,
                        rgba((theme.text_muted << 8) | 0x52),
                    )))
                    .child(
                        div()
                            .id(title_id)
                            .w_full()
                            .text_center()
                            .text_size(px(metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .opacity(0.74)
                            .child(title),
                    )
                    .when_some(subtitle, |empty, (subtitle_id, subtitle)| {
                        empty.child(
                            div()
                                .id(subtitle_id)
                                .mt_1()
                                .w_full()
                                .text_center()
                                .text_size(px(metrics.empty_sidebar_subtitle_font_size))
                                .text_color(rgb(theme.text_muted))
                                .opacity(0.68)
                                .child(subtitle),
                        )
                    }),
            )
            .child(div().flex_basis(px(0.0)).flex_grow(1.618))
            .into_any_element()
    }

    fn session_group_tree(&self) -> &GroupTree {
        &self.environment.groups
    }

    fn connection_count_for_group(&self, group: &str) -> usize {
        self.environment
            .group_counts
            .get(group)
            .copied()
            .unwrap_or_default()
    }

    fn ssh_tunnel_status(&self, id: &str) -> TunnelDisplayStatus {
        self.environment
            .tunnel_status
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    fn is_tunnel_policy_disabled(&self, id: &str) -> bool {
        self.environment.disabled_tunnels.contains(id)
    }

    fn workspace_chrome_divider(&self) -> Rgba {
        self.environment.chrome_divider
    }

    fn session_tree_node_height(&self) -> f32 {
        (28.0_f32).max((self.tokens.metrics.ui_text_xs + 16.0).round())
    }

    fn render_session_tree_child_with_rails(
        &self,
        depth: usize,
        ancestor_continues: &[bool],
        line_stops_here: bool,
        child: AnyElement,
    ) -> AnyElement {
        oxideterm_gpui_ui::tree::tree_guide_child(
            &self.tokens,
            oxideterm_gpui_ui::tree::TreeGuideMetrics::session_tree(),
            depth,
            ancestor_continues,
            line_stops_here,
            child,
        )
    }

    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        gpui::svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    fn render_animated_chevron(
        &self,
        id: impl Into<gpui::ElementId>,
        expanded: bool,
        size: f32,
        color: Rgba,
    ) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_chevron(
            &self.tokens,
            id,
            gpui::svg()
                .path(LucideIcon::ChevronRight.path())
                .size(px(size))
                .text_color(color),
            expanded,
        )
    }

    fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        oxideterm_gpui_ui::button::toolbar_action_button(
            &self.tokens,
            label,
            icon,
            options,
            listener,
        )
    }

    fn workspace_icon_action_button(
        &self,
        icon: LucideIcon,
        size: f32,
        color: Rgba,
        options: IconButtonOptions,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = !(options.disabled || options.loading);
        oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(icon, size, color),
            options,
        )
        .when(enabled, |button| {
            button.on_mouse_down(MouseButton::Left, cx.listener(listener))
        })
        .when(!enabled, |button| {
            button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
    }

    fn workspace_tooltip_icon_button(
        &self,
        icon: LucideIcon,
        size: f32,
        color: Rgba,
        options: IconButtonOptions,
        tooltip: String,
        id: &'static str,
        flex_none: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        _entity: Entity<Self>,
    ) -> AnyElement {
        let enabled = !(options.disabled || options.loading);
        let dispatch = self.dispatch.clone();
        let clear = self.dispatch.clone();
        let tooltip_id = tooltip.clone();
        oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(icon, size, color),
            options,
        )
        .id((gpui::ElementId::from(id), tooltip_id))
        .on_mouse_move({
            let tooltip = tooltip.clone();
            move |event: &MouseMoveEvent, _, cx| {
                dispatch(
                    Request::QueueTooltip {
                        id: tooltip.clone(),
                        label: tooltip.clone(),
                        x: f32::from(event.position.x) + 12.,
                        y: f32::from(event.position.y) + 16.,
                    },
                    None,
                    cx,
                )
            }
        })
        .on_hover(move |hovered, _, cx| {
            if !*hovered {
                clear(Request::ClearTooltip(tooltip.clone()), None, cx);
            }
        })
        .when(enabled, |button| {
            button.on_mouse_down(MouseButton::Left, listener)
        })
        .when(!enabled, |button| {
            button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .when(flex_none, |button| button.flex_none())
        .into_any_element()
    }

    fn queue_workspace_tooltip(&self, id: &str, label: String, x: f32, y: f32, cx: &mut App) {
        (self.dispatch)(
            Request::QueueTooltip {
                id: id.to_owned(),
                label,
                x,
                y,
            },
            None,
            cx,
        );
    }

    fn clear_workspace_tooltip(&self, id: &str, cx: &mut App) {
        (self.dispatch)(Request::ClearTooltip(id.to_owned()), None, cx);
    }

    fn workspace_context_menu_styled_action(
        &self,
        item: Div,
        disabled: bool,
        loading: bool,
        style: ContextMenuActionableStyle,
        close: impl Fn(&mut Self) + 'static,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let item = context_menu_actionable_row(item, disabled, loading, style);
        context_menu_action(
            item,
            disabled,
            loading,
            cx.listener(move |this, event, window, cx| {
                close(this);
                listener(this, event, window, cx);
            }),
        )
    }

    fn close_session_row_menus(&self, cx: &mut App) {
        self.session_manager.update(cx, |manager, cx| {
            if close_session_menu_state(manager) {
                cx.notify();
            }
        });
    }

    fn context_menu_backdrop(&self, menu: AnyElement, cx: &Context<Self>) -> Div {
        oxideterm_gpui_ui::modal::popover_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_session_row_menus(cx);
                    this.action(CatalogAction::CloseSidebarSort, None, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.close_session_row_menus(cx);
                    this.action(CatalogAction::CloseSidebarSort, None, cx);
                    cx.stop_propagation();
                }),
            )
            .child(menu)
    }

    fn select_anchor(&self, id: SelectAnchorId) -> Option<OverlayAnchor> {
        if id == SelectAnchorId::SessionManagerSidebarSort {
            self.environment.sidebar_sort_anchor
        } else {
            self.anchors.borrow().get(&id).copied()
        }
    }

    fn update_select_anchor(&self, anchor: OverlayAnchor, cx: &mut Context<Self>) {
        let changed = self.anchors.borrow_mut().insert(anchor.id, anchor) != Some(anchor);
        if changed {
            let manager = self.session_manager.read(cx);
            if manager.view_mode_menu_open || manager.sort_menu_open || manager.show_batch_move {
                cx.notify();
            }
        }
    }

    fn render_session_text_input(
        &self,
        input: SessionManagerInput,
        value: &str,
        placeholder: String,
        cx: &App,
    ) -> AnyElement {
        let Some(frame) = (self.ime)(input, cx) else {
            return div().into_any_element();
        };
        let theme = self.tokens.ui;
        let focused = self.session_manager.read(cx).focused_input == Some(input);
        let field = text_input_with_viewport(
            &self.tokens,
            TextInputView {
                value,
                placeholder,
                focused,
                caret_visible: frame.caret_visible,
                secret: false,
                selected_all: false,
                selected_range: frame.selected_range,
                marked_text: frame.marked_text.as_ref().map(|s| s.as_str()),
            },
            &frame.viewport,
            frame.active_offset,
        )
        .flex_1()
        .min_w_0()
        .h_full()
        .border_0()
        .px(px(0.))
        .bg(rgba(0));
        let focus = self.dispatch.clone();
        let drag = self.dispatch.clone();
        let search = input == SessionManagerInput::Search;
        let sidebar_search = search && matches!(self.mount, CatalogMount::SidebarSearch);
        let toolbar_search = search && !sidebar_search;
        text_input_anchor_probe(
            frame.anchor_id,
            div()
                .id(("session-manager-input", input.anchor_key()))
                .h(px(if sidebar_search { 36. } else { 32. }))
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .gap(px(if toolbar_search { 8.0 } else { 0.0 }))
                .when(sidebar_search, |input| {
                    input.border_b_1().bg(self.environment.sidebar_background)
                })
                .when(!sidebar_search, |input| {
                    input
                        .border_1()
                        .rounded(px(self.tokens.radii.md))
                        .bg(oxideterm_gpui_ui::control_field_fill_color(&self.tokens))
                })
                .border_color(if focused {
                    rgb(theme.accent)
                } else if sidebar_search {
                    self.workspace_chrome_divider()
                } else {
                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                })
                .when(toolbar_search, |input| {
                    input.child(Self::render_lucide_icon(
                        LucideIcon::Search,
                        14.0,
                        rgb(theme.text_muted),
                    ))
                })
                .child(field)
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    focus(
                        Request::FocusSessionInput(input, event.clone()),
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                })
                .on_mouse_move(move |event, window, cx| {
                    drag(Request::DragInputSelection(event.clone()), Some(window), cx)
                }),
            move |anchor, _, _| (frame.update_anchor)(anchor),
        )
        .into_any_element()
    }

    fn open_menu(
        &self,
        target: SessionManagerRowActionTarget,
        origin: SessionManagerRowActionMenuOrigin,
        x: f32,
        y: f32,
        cx: &mut App,
    ) {
        self.session_manager.update(cx, |manager, cx| {
            close_session_menu_state(manager);
            manager.row_action_menu = Some(SessionManagerRowActionMenu {
                target,
                origin,
                x,
                y,
            });
            cx.notify();
        });
    }

    fn open_session_manager_row_action_menu(
        &self,
        target: SessionManagerRowActionTarget,
        x: f32,
        y: f32,
        cx: &mut App,
    ) {
        self.open_menu(
            target,
            SessionManagerRowActionMenuOrigin::ActionButton,
            x,
            y,
            cx,
        );
    }

    fn open_session_manager_context_menu(
        &self,
        target: SessionManagerRowActionTarget,
        x: f32,
        y: f32,
        cx: &mut App,
    ) {
        self.open_menu(target, SessionManagerRowActionMenuOrigin::Pointer, x, y, cx);
    }

    fn apply_session_manager_selection(
        &self,
        target: SessionManagerSelectionTarget,
        mode: RowSelectionMode,
        cx: &mut App,
    ) {
        self.session_manager.update(cx, |manager, cx| {
            manager.apply_session_manager_selection(target, mode, cx)
        });
    }

    fn clear_session_manager_selection(&self, cx: &mut App) {
        self.session_manager
            .update(cx, SessionManagerState::clear_session_manager_selection);
    }

    fn toggle_session_selection(&self, target: SessionManagerSelectionTarget, cx: &mut App) {
        self.session_manager.update(cx, |manager, cx| {
            manager.toggle_session_selection(target, cx)
        });
    }

    fn toggle_session_multi_select_mode(&self, cx: &mut App) {
        self.session_manager
            .update(cx, SessionManagerState::toggle_multi_select_mode);
    }

    fn exit_session_multi_select_mode(&self, cx: &mut App) {
        self.session_manager.update(cx, |manager, cx| {
            manager.exit_multi_select_mode(cx);
        });
    }

    fn toggle_select_all_sessions(&self, cx: &mut App) {
        self.session_manager
            .update(cx, SessionManagerState::toggle_select_all_sessions);
    }

    fn toggle_group_session_selection(
        &self,
        targets: Vec<SessionManagerSelectionTarget>,
        cx: &mut App,
    ) {
        self.session_manager.update(cx, |manager, cx| {
            manager.toggle_group_selection(targets, cx)
        });
    }

    fn toggle_session_group_expanded(&self, group: &str, cx: &mut App) {
        self.session_manager.update(cx, |manager, cx| {
            manager.toggle_session_group_expanded(group, cx)
        });
    }

    fn set_session_manager_visible_selection_targets(
        &self,
        targets: Vec<SessionManagerSelectionTarget>,
        cx: &mut App,
    ) {
        self.session_manager.update(cx, |manager, _| {
            manager.set_session_manager_visible_selection_targets(targets)
        });
    }

    fn set_session_manager_all_selection_targets(
        &self,
        targets: Vec<SessionManagerSelectionTarget>,
        cx: &mut App,
    ) {
        self.session_manager.update(cx, |manager, _| {
            manager.set_session_manager_all_selection_targets(targets)
        });
    }
}

impl CatalogView {
    fn render_sidebar_search_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.session_manager.read(cx).sidebar_search_open;
        let theme = self.tokens.ui;
        self.workspace_tooltip_icon_button(
            LucideIcon::Search,
            self.tokens.metrics.sidebar_action_icon_size,
            rgb(if open { theme.text } else { theme.text_muted }),
            IconButtonOptions {
                has_background: open,
                background: open.then_some(rgb(theme.bg_active)),
                hover_background: Some(rgb(theme.bg_hover)),
                ..IconButtonOptions::opaque_toolbar(
                    self.tokens.metrics.sidebar_action_size,
                    ButtonRadius::Md,
                )
            },
            self.i18n.t("sidebar.search.title"),
            "sidebar-session-manager-search",
            false,
            cx.listener(|this, _event, window, cx| {
                (this.dispatch)(Request::ToggleCatalogSidebarSearch, Some(window), cx);
            }),
            cx.entity(),
        )
    }
}

impl Render for CatalogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(theme) = (self.theme)(cx) else {
            return div().into_any_element();
        };
        self.tokens = theme.tokens;
        self.i18n = theme.i18n;
        if matches!(self.mount, CatalogMount::SidebarSearchButton) {
            return self.render_sidebar_search_button(cx);
        }
        let (groups, delete) = {
            let state = self.session_manager.read(cx);
            (state.show_group_manager, state.delete_confirm.is_some())
        };
        if matches!(self.mount, CatalogMount::Dialogs) && !groups && !delete {
            return div().into_any_element();
        }
        let include_items = match self.mount {
            CatalogMount::Main => true,
            CatalogMount::Rows => true,
            _ => false,
        };
        let Some(environment) = (self.query)(include_items, cx) else {
            return div().into_any_element();
        };
        self.environment = environment;
        self.drag_selection.take();
        match self.mount {
            CatalogMount::Main => self.render_session_manager_surface(window, cx),
            CatalogMount::Rows => self.render_session_manager_sidebar_surface(window, cx),
            CatalogMount::Dialogs => div()
                .absolute()
                .inset_0()
                .children(groups.then(|| self.render_group_manager_dialog(window, cx)))
                .children(delete.then(|| self.render_session_manager_delete_confirm(cx)))
                .into_any_element(),
            CatalogMount::SidebarSearchButton => unreachable!(),
            CatalogMount::SidebarSearch => self.render_session_text_input(
                SessionManagerInput::Search,
                &self.session_manager.read(cx).search_query,
                self.i18n.t("sessionManager.toolbar.search_placeholder"),
                cx,
            ),
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::views::ConnectionsEnvironment;
    use gpui::{AppContext, TestAppContext};
    use oxideterm_connections::{ConnectionStore, ConnectionStoreData, SerialProfile};

    #[gpui::test]
    fn catalog_renders_filtered_rows_without_a_workspace(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let mut lab = SerialProfile::new("Lab console", "/dev/tty.lab");
        lab.id = "lab".into();
        let mut workshop = SerialProfile::new("Workshop console", "/dev/tty.shop");
        workshop.id = "workshop".into();
        std::fs::write(
            &path,
            serde_json::to_vec(&ConnectionStoreData {
                serial_profiles: vec![lab, workshop],
                ..Default::default()
            })
            .unwrap(),
        )
        .unwrap();
        let store = ConnectionStore::load_read_only(path).unwrap();

        let manager = cx.new(|_| {
            let mut manager = SessionManagerState::default();
            manager.view_mode = SessionManagerViewMode::List;
            manager
        });
        let state = manager.clone();
        let bindings = SessionManagerViewBindings {
            catalog: Rc::new(move |_, cx| {
                Some(CatalogEnvironment {
                    ui_font: "sans-serif".into(),
                    ..CatalogEnvironment::desktop_frame(
                        state.read(cx),
                        &store,
                        None,
                        true,
                        None,
                        false,
                        true,
                    )
                })
            }),
            oxide_environment: Rc::new(|_| None),
            ime: Rc::new(|_, _| None),
            text: Rc::new(|_, _, _, value, _, _, _| div().child(value).into_any_element()),
        };
        let (_, cx) = cx.add_window_view(|_, cx| {
            CatalogView::new(
                CatalogMount::Main,
                manager.clone(),
                Rc::new(|_| {
                    Some(ConnectionsEnvironment {
                        tokens: oxideterm_theme::default_tokens(),
                        i18n: I18n::new(oxideterm_i18n::Locale::En),
                    })
                }),
                &bindings,
                Rc::new(|_, _, _| {}),
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1000.), px(720.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("session-manager-row-lab").is_some());
        assert!(cx.debug_bounds("session-manager-row-workshop").is_some());

        manager.update(cx, |manager, cx| {
            manager.replace_input(SessionManagerInput::Search, None, "lab", cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("session-manager-row-lab").is_some());
        assert!(cx.debug_bounds("session-manager-row-workshop").is_none());
    }
}

struct MenuPosition {
    x: f32,
    y: f32,
}

fn catalog_menu_position(
    x: f32,
    y: f32,
    viewport_width: f32,
    viewport_height: f32,
    width: f32,
    height: f32,
    margin: f32,
) -> MenuPosition {
    MenuPosition {
        x: x.min(viewport_width - width - margin).max(margin),
        y: y.min(viewport_height - height - margin).max(margin),
    }
}
