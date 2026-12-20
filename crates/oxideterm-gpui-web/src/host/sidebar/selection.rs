use super::*;
use oxideterm_gpui_ui::select::{select_option, select_option_action};
use oxideterm_gpui_ui::virtual_list::{
    TauriVirtualListSpec, VirtualListSignatureCache, tauri_virtual_list_state,
};

pub(in crate::host) struct SessionList {
    pub(super) state: ListState,
    pub(super) cache: VirtualListSignatureCache,
    pub(super) selected: HashSet<String>,
    order: Vec<String>,
    anchor: Option<String>,
    pub(in crate::host) menu: Option<(Point<Pixels>, Vec<TerminalSessionId>)>,
}
impl SessionList {
    pub(super) fn spec() -> TauriVirtualListSpec {
        TauriVirtualListSpec::new(px(40.), 8)
    }
    pub(in crate::host) fn new() -> Self {
        Self {
            state: tauri_virtual_list_state(0, ListAlignment::Top, Self::spec()),
            cache: Default::default(),
            selected: HashSet::new(),
            anchor: None,
            order: Vec::new(),
            menu: None,
        }
    }
    pub(super) fn clear(&mut self) {
        self.anchor = None;
        self.selected.clear();
        self.menu = None;
    }
    pub(super) fn sync_selection(&mut self, rows: &[SessionRow]) {
        self.order.clear();
        for row in rows {
            match row {
                SessionRow::Node(g) => self.order.push(g.node_id.clone()),
                SessionRow::User { members, .. } => {
                    self.order.extend(members.iter().map(|m| m.node_id.clone()))
                }
                SessionRow::Host {
                    members,
                    expanded: false,
                    ..
                } => self.order.extend(members.iter().cloned()),
                SessionRow::Host { .. } => {}
            }
        }
        if !self.selected.is_empty() {
            let visible = self.order.iter().collect::<HashSet<_>>();
            self.selected.retain(|id| visible.contains(id));
            if self.anchor.as_ref().is_some_and(|id| !visible.contains(id)) {
                self.anchor = None;
            }
        }
    }
    pub(super) fn select_click(&mut self, event: &ClickEvent, ids: &[String]) -> bool {
        let ClickEvent::Mouse(mouse) = event else {
            return false;
        };
        let mods = mouse.down.modifiers;
        let Some(first) = ids.first() else {
            return false;
        };
        let multi = mods.control || mods.platform;
        if mods.shift {
            self.selected.clear();
            let index = |id: &String| self.order.iter().position(|n| n == id);
            if let Some(a) = self.anchor.as_ref().and_then(index)
                && let Some(b) = index(first)
            {
                self.selected
                    .extend(self.order[a.min(b)..=a.max(b)].iter().cloned());
            }
            self.selected.extend(ids.iter().cloned());
        } else if multi && ids.iter().all(|id| self.selected.contains(id)) {
            for id in ids {
                self.selected.remove(id);
            }
        } else {
            if !multi {
                self.selected.clear();
            }
            self.selected.extend(ids.iter().cloned());
        }
        self.anchor = Some(first.clone());
        multi || mods.shift
    }
}
impl Workspace {
    pub(super) fn selection_listener(
        &self,
        ids: Vec<String>,
        cx: &Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let owner = cx.weak_entity();
        move |e, _, cx| {
            let _ = owner.update(cx, |h, cx| {
                let list = &mut h.session_list;
                if !ids.iter().all(|id| list.selected.contains(id)) {
                    list.selected = ids.iter().cloned().collect();
                    list.anchor = ids.first().cloned();
                }
                // Freeze the consumers at menu open; new tabs must not join an existing close request.
                let sessions = h
                    .sessions
                    .iter()
                    .filter(|(_, s)| list.selected.contains(&s.node))
                    .map(|(id, _)| *id)
                    .collect();
                list.menu = Some((e.position, sessions));
                cx.stop_propagation();
                cx.notify();
            });
        }
    }
    pub(in crate::host) fn session_selection_menu(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (p, _) = self.session_list.menu.as_ref()?;
        let t = &self.tokens;
        let close = select_option_action(
            select_option(t, self.i18n.t("tabbar.close_terminals"), false),
            false,
            false,
            cx.listener(|h, _, w, cx| {
                if let Some((_, mut sessions)) = h.session_list.menu.take() {
                    sessions.retain(|sid| h.sessions.contains_key(sid));
                    if !sessions.is_empty() {
                        h.request_close(
                            CloseTarget::Terminals {
                                sessions,
                                title: h.i18n.t("tabbar.close_terminals"),
                            },
                            w,
                            cx,
                        );
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }),
        );
        let clear = select_option_action(
            select_option(
                t,
                self.i18n
                    .t("settings_view.connections.ssh_config.deselect_all"),
                false,
            ),
            false,
            false,
            cx.listener(|h, _, _, cx| {
                h.session_list.clear();
                cx.stop_propagation();
                cx.notify();
            }),
        );
        Some(session_view::selection_menu(
            t,
            &self.i18n,
            *p,
            w,
            vec![close, clear],
            self.privacy_mode,
            Self::toggle_privacy_mode,
            |h, _| h.session_list.menu = None,
            cx,
        ))
    }
}
