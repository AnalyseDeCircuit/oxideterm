// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ActiveSessionSidebarRow, SessionFocus, SessionRequest, SessionTree};
use gpui::{prelude::*, *};
use oxideterm_gpui_shell::sessions::{self as session_view, tree::SessionActionVariant};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_gpui_ui::virtual_list::{
    TauriVirtualListSpec, VirtualListSignatureCache, sync_tauri_variable_list_state_by_signatures,
    tauri_virtual_list,
};
const ACTIVE_SESSION_SIDEBAR_LIST_INITIAL_ITEM_COUNT: usize = 0;
const ACTIVE_SESSION_SIDEBAR_LIST_ESTIMATED_HEIGHT: f32 = 40.0;
const ACTIVE_SESSION_SIDEBAR_LIST_OVERSCAN: usize = 8;

pub struct SessionFrame {
    pub rows: Vec<ActiveSessionSidebarRow>,
    pub footer: Option<AnyElement>,
    pub focus: SessionFocus,
}

pub trait SessionPanelHost: Sized + 'static {
    fn session_frame(&mut self, cx: &mut Context<Self>) -> SessionFrame;
    fn session_tree<'a>(&'a self, cx: &'a App, focus: &'a SessionFocus) -> SessionTree<'a>;
    fn session_request(
        &mut self,
        request: SessionRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn session_empty(&self, cx: &mut Context<Self>) -> Div;
    fn session_panel(
        &mut self,
        content: AnyElement,
        footer: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement;
    fn clear_selection(&mut self, cx: &mut Context<Self>);
    fn open_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>);
}

impl super::ActiveSessions {
    #[allow(clippy::too_many_arguments)]
    pub fn selection_menu<H: SessionPanelHost>(
        &self,
        host: &H,
        tokens: &oxideterm_theme::ThemeTokens,
        i18n: &oxideterm_i18n::I18n,
        private: bool,
        toggle: fn(&mut H, &mut Context<H>),
        dismiss: fn(&mut H, &mut Context<H>),
        window: &Window,
        cx: &Context<H>,
    ) -> Option<AnyElement> {
        let (pointer_x, pointer_y, target) = self.context_menu.clone()?;
        if tokens.is_modern_shell() {
            let empty_focus = SessionFocus::default();
            let tree = host.session_tree(cx, &empty_focus);
            let (tools, lifecycle) = tree.context_menu_groups(&target, cx);
            let map_specs = |specs: Vec<super::tree_view::SessionActionSpec>| -> Vec<AnyElement> {
                specs
                    .into_iter()
                    .map(|spec| {
                        let danger = matches!(spec.variant, SessionActionVariant::Danger);
                        let request = spec.request;
                        oxideterm_gpui_ui::menu::menu_item_with_icon(
                            tokens,
                            spec.icon.path(),
                            spec.label,
                            danger,
                            false,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                dismiss(this, cx);
                                this.session_request(request.clone(), window, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element()
                    })
                    .collect()
            };
            let mut primary_group = map_specs(tools);
            if let Some(node_id) = target.deploy_ready_node() {
                primary_group.push(
                    oxideterm_gpui_ui::menu::menu_item_with_icon(
                        tokens,
                        LucideIcon::KeyRound.path(),
                        i18n.t("modals.deploy_key.title"),
                        false,
                        false,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            dismiss(this, cx);
                            this.session_request(
                                SessionRequest::DeployKey(node_id.clone()),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element(),
                );
            }
            let lifecycle_group = map_specs(lifecycle);
            let mut batch_group = Vec::new();
            if !self.selection.selected.is_empty() {
                batch_group.push(
                    oxideterm_gpui_ui::menu::menu_item_with_icon(
                        tokens,
                        LucideIcon::Trash2.path(),
                        i18n.t("sessions.tree.actions.remove_selected"),
                        true,
                        false,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            dismiss(this, cx);
                            this.session_request(SessionRequest::RemoveSelected, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element(),
                );
            }
            return Some(session_view::grouped_context_menu(
                tokens,
                i18n,
                gpui::point(px(pointer_x), px(pointer_y)),
                window,
                vec![primary_group, lifecycle_group, batch_group],
                private,
                toggle,
                dismiss,
                cx,
            ));
        }

        let deploy_node_id = target.deploy_ready_node();
        let mut actions = Vec::new();
        if let Some(node_id) = deploy_node_id {
            actions.push(oxideterm_gpui_ui::select::select_option_action(
                oxideterm_gpui_ui::select::select_option(
                    tokens,
                    i18n.t("modals.deploy_key.title"),
                    false,
                ),
                false,
                false,
                cx.listener(move |this, _, window, cx| {
                    dismiss(this, cx);
                    this.session_request(SessionRequest::DeployKey(node_id.clone()), window, cx);
                }),
            ));
        }
        if !self.selection.selected.is_empty() {
            actions.push(oxideterm_gpui_ui::select::select_option_action(
                oxideterm_gpui_ui::select::select_option(
                    tokens,
                    i18n.t("sessions.tree.actions.remove_selected"),
                    false,
                ),
                false,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.session_request(SessionRequest::RemoveSelected, window, cx);
                }),
            ));
        }
        Some(session_view::selection_menu(
            tokens,
            i18n,
            gpui::point(px(pointer_x), px(pointer_y)),
            window,
            actions,
            private,
            toggle,
            dismiss,
            cx,
        ))
    }
}
pub(super) struct SessionPanel<H: 'static> {
    owner: WeakEntity<H>,
    state: ListState,
    cache: VirtualListSignatureCache,
}
fn spec() -> TauriVirtualListSpec {
    TauriVirtualListSpec::new(
        px(ACTIVE_SESSION_SIDEBAR_LIST_ESTIMATED_HEIGHT),
        ACTIVE_SESSION_SIDEBAR_LIST_OVERSCAN,
    )
}
impl<H: SessionPanelHost> SessionPanel<H> {
    pub(super) fn new(owner: WeakEntity<H>) -> Self {
        Self {
            owner,
            state: ListState::new(
                ACTIVE_SESSION_SIDEBAR_LIST_INITIAL_ITEM_COUNT,
                ListAlignment::Top,
                spec().overdraw(),
            )
            .measure_all(),
            cache: VirtualListSignatureCache::default(),
        }
    }
    fn list(
        &mut self,
        host: &H,
        rows: Vec<ActiveSessionSidebarRow>,
        focus: SessionFocus,
        cx: &mut Context<H>,
    ) -> AnyElement {
        if rows.is_empty() {
            return host
                .session_empty(cx)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|host, e: &MouseDownEvent, _, cx| host.open_menu(e.position, cx)),
                )
                .into_any_element();
        }
        let tree = host.session_tree(cx, &focus);
        let signatures = rows
            .iter()
            .map(|row| tree.signature(row, cx))
            .collect::<Vec<_>>();
        sync_tauri_variable_list_state_by_signatures(
            &self.state,
            &mut self.cache,
            "active-sessions-sidebar",
            &signatures,
            spec(),
        );
        let owner = cx.entity();
        // Only the list element retains this frame. Measurement and painting must
        // address the same ordered rows, even if a transport changes mid-frame.
        let mut rails = RailCursor::default();
        session_view::list("active-sessions-sidebar-scroll")
            .on_click(cx.listener(|host, _, _, cx| host.clear_selection(cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|host, e: &MouseDownEvent, _, cx| host.open_menu(e.position, cx)),
            )
            .child(tauri_virtual_list(
                self.state.clone(),
                spec(),
                move |index, _, cx| {
                    let Some(row) = rows.get(index) else {
                        return div().into_any_element();
                    };
                    let guides = rails.at(&rows, index);
                    session_view::list_item(
                        owner
                            .read(cx)
                            .session_tree(cx, &focus)
                            .item(row, guides, cx),
                    )
                    .into_any_element()
                },
            ))
            .into_any_element()
    }
}

impl<H: SessionPanelHost> Render for SessionPanel<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        owner.update(cx, |host, cx| {
            let SessionFrame {
                rows,
                footer,
                focus,
            } = host.session_frame(cx);
            let content = self.list(host, rows, focus, cx);
            host.session_panel(content, footer, window, cx)
        })
    }
}

// Measurement usually walks adjacent rows. Reuse the ancestor stack rather
// than scanning from row zero for each item. Backward seeks restart the walk.
#[derive(Default)]
struct RailCursor {
    next: usize,
    continuations: Vec<bool>,
}
impl RailCursor {
    fn at(&mut self, rows: &[ActiveSessionSidebarRow], index: usize) -> &[bool] {
        let depth = rows[index].depth;
        if depth <= 1 || index < self.next {
            self.continuations.clear();
            self.next = if depth <= 1 { index } else { 0 };
        }
        for row in &rows[self.next..index] {
            self.continuations.resize(row.depth, false);
            self.continuations.push(row.depth > 0 && !row.is_last);
        }
        self.next = index;
        self.continuations.resize(depth, false);
        self.continuations.get(1..).unwrap_or_default()
    }
}
