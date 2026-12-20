// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ActiveSessionSidebarRow, SessionFocus, SessionRequest, SessionTree};
use gpui::{prelude::*, *};
use oxideterm_gpui_shell::sessions as session_view;
use oxideterm_gpui_ui::virtual_list::{
    TauriVirtualListSpec, VirtualListSignatureCache, sync_tauri_variable_list_state_by_signatures,
    tauri_virtual_list,
};
const ACTIVE_SESSION_SIDEBAR_LIST_INITIAL_ITEM_COUNT: usize = 0;
const ACTIVE_SESSION_SIDEBAR_LIST_ESTIMATED_HEIGHT: f32 = 40.0;
const ACTIVE_SESSION_SIDEBAR_LIST_OVERSCAN: usize = 8;

pub struct SessionFrame {
    pub rows: Vec<ActiveSessionSidebarRow>,
    pub footer: AnyElement,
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
        footer: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement;
    fn clear_selection(&mut self, cx: &mut Context<Self>);
    fn open_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>);
}

impl super::ActiveSessions {
    pub fn selection_menu<H: SessionPanelHost>(
        &self,
        tokens: &oxideterm_theme::ThemeTokens,
        i18n: &oxideterm_i18n::I18n,
        private: bool,
        toggle: fn(&mut H, &mut Context<H>),
        dismiss: fn(&mut H, &mut Context<H>),
        window: &Window,
        cx: &Context<H>,
    ) -> Option<AnyElement> {
        let (pointer_x, pointer_y, deploy_node_id) = self.context_menu.clone()?;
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
