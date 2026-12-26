use super::*;

impl WorkspaceApp {
    fn collect_tab_affinities(&self, cx: &App) -> HashMap<TabId, Vec<TabAffinity>> {
        self.tab_host
            .read(cx)
            .unfiltered_main_tabs()
            .map(|(_, tab)| (tab.id, self.tab_affinities(tab, cx)))
            .collect()
    }

    pub(in crate::workspace) fn invalidate_tab_affinities(&self, cx: &mut App) {
        self.tab_host
            .update(cx, |host, _| host.invalidate_affinities());
    }

    fn current_tab_affinities<'a>(
        &self,
        cx: &'a App,
    ) -> Option<&'a HashMap<TabId, Vec<TabAffinity>>> {
        let host = self.tab_host.read(cx);
        if host.standalone_surface_revision != self.standalone_connections.surface_revision() {
            return None;
        }
        host.current_affinities()
    }

    pub(in crate::workspace) fn refresh_tab_affinities(&self, cx: &mut App) {
        if self.current_tab_affinities(cx).is_some() {
            return;
        }
        let affinities = self.collect_tab_affinities(cx);
        self.tab_host.update(cx, |host, _| {
            host.update_affinities(affinities);
            host.standalone_surface_revision = self.standalone_connections.surface_revision();
        });
    }

    pub(in crate::workspace) fn tab_scope_counts(
        &self,
        cx: &App,
    ) -> (usize, HashMap<TabAffinity, usize>) {
        // A picker can redraw before its parent after a binding changes.
        let fresh;
        let affinities = match self.current_tab_affinities(cx) {
            Some(current) => current,
            None => {
                fresh = self.collect_tab_affinities(cx);
                &fresh
            }
        };
        let total = affinities.len();
        let mut counts = HashMap::new();
        for values in affinities.values() {
            for affinity in values {
                *counts.entry(affinity.clone()).or_insert(0) += 1;
            }
        }
        (total, counts)
    }

    pub(in crate::workspace) fn sync_tab_scope(&mut self, cx: &mut App) {
        if *self.tab_host.read(cx).scope() == TabScope::All {
            return;
        }
        self.refresh_tab_affinities(cx);
        let previous = self
            .tab_host
            .update(cx, |host, _| host.reconcile_scope_selection());
        self.apply_main_window_active_tab_change(previous, self.active_tab_id(cx), cx);
    }

    pub(in crate::workspace) fn reveal_tab_scope(&mut self, tab: TabId, cx: &mut App) {
        if *self.tab_host.read(cx).scope() == TabScope::All {
            return;
        }
        self.refresh_tab_affinities(cx);
        let host = self.tab_host.read(cx);
        let container = host.container_tab_id(tab);
        if let TabScope::Affinity(current) = host.scope()
            && let Some(values) = host
                .current_affinities()
                .and_then(|map| map.get(&container))
            && !values.contains(current)
            && let Some(first) = values.first().cloned()
        {
            self.tab_host
                .update(cx, |host, _| host.prepare_scope(TabScope::Affinity(first)));
        }
    }

    pub(in crate::workspace) fn select_tab_scope(
        &mut self,
        scope: TabScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_workspace_tooltip("titlebar-tab-scope", cx);
        self.clear_workspace_tooltip("titlebar-show-all-tabs", cx);
        self.refresh_tab_affinities(cx);
        let previous = self.tab_host.update(cx, |host, _| host.switch_scope(scope));
        self.apply_main_window_active_tab_change(previous, self.active_tab_id(cx), cx);
        for strip in [&self.main_window_tabs, &self.right_window_tabs] {
            strip.update(cx, |strip, cx| {
                strip
                    .state
                    .scroll_handle
                    .set_offset(Point::new(px(0.), px(0.)));
                strip.state.drag = None;
                cx.notify()
            });
        }
        self.sync_active_tab_surface(cx);
        self.focus_active_tab_keyboard_owner(window, cx);
        self.reveal_active_tab(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn tab_scope_label(&self, scope: &TabScope, cx: &App) -> String {
        match scope {
            TabScope::All => self.i18n.t("sidebar.tab_scope.all"),
            TabScope::Affinity(TabAffinity::Global) => self.i18n.t("sidebar.tab_scope.global"),
            TabScope::Affinity(TabAffinity::LocalTerminal) => {
                self.i18n.t("sidebar.tab_scope.local")
            }
            TabScope::Affinity(TabAffinity::Ssh(node)) => self
                .ssh_nodes
                .get(node)
                .map(|node| node.title.clone())
                .unwrap_or_else(|| self.i18n.t("sidebar.tab_scope.connection")),
            TabScope::Affinity(TabAffinity::Standalone(id)) => self
                .standalone_connections
                .record(id)
                .map(|record| record.title.clone())
                .unwrap_or_else(|| self.i18n.t("sidebar.tab_scope.connection")),
            TabScope::Affinity(TabAffinity::FileTransfer(id)) => self
                .standalone_sftp_sessions
                .get(id)
                .map(|session| session.title.clone())
                .or_else(|| {
                    self.standalone_sftp_tabs
                        .iter()
                        .find(|(_, binding)| binding.contains_endpoint(id))
                        .and_then(|(tab, _)| self.tab_by_id(*tab, cx))
                        .map(|tab| tab.title.clone())
                })
                .unwrap_or_else(|| self.i18n.t("sidebar.panels.sftp")),
            TabScope::Affinity(TabAffinity::Plugin(id)) => self
                .plugin_entity
                .read(cx)
                .connections
                .profile_for_instance(id)
                .and_then(|profile| {
                    self.connection_store
                        .plugin_profiles()
                        .iter()
                        .find(|value| value.id == profile)
                })
                .map(|profile| profile.name.clone())
                .unwrap_or_else(|| self.i18n.t("sidebar.tab_scope.connection")),
        }
    }

    pub(in crate::workspace) fn tab_scope_choices(
        &self,
        cx: &App,
    ) -> Vec<(TabScope, String, Option<String>)> {
        let mut connections = Vec::new();
        let mut identities = HashSet::new();
        for (id, node) in &self.ssh_nodes {
            let scope = TabScope::Affinity(TabAffinity::Ssh(id.clone()));
            identities.insert(scope.clone());
            connections.push((
                scope,
                node.title.clone(),
                Some(format!(
                    "{}@{}:{}",
                    node.endpoint.username, node.endpoint.host, node.endpoint.port
                )),
            ));
        }
        let mut add = |affinity: TabAffinity| {
            let scope = TabScope::Affinity(affinity);
            if identities.insert(scope.clone()) {
                let label = self.tab_scope_label(&scope, cx);
                connections.push((scope, label, None));
            }
        };
        for record in self.standalone_connections.records() {
            add(TabAffinity::Standalone(record.id.clone()));
        }
        for id in self.plugin_entity.read(cx).connections.sessions.keys() {
            add(TabAffinity::Plugin(id.clone()));
        }
        for id in self
            .standalone_sftp_sessions
            .keys()
            .chain(self.ftp_sessions.keys())
            .chain(self.container_file_sessions.keys())
        {
            add(TabAffinity::FileTransfer(id.clone()));
        }
        connections.sort_by_cached_key(|(scope, label, _)| {
            let identity = match scope {
                TabScope::Affinity(TabAffinity::Ssh(node)) => node.0.as_str(),
                TabScope::Affinity(
                    TabAffinity::Standalone(id)
                    | TabAffinity::FileTransfer(id)
                    | TabAffinity::Plugin(id),
                ) => id.as_str(),
                _ => "",
            };
            (label.to_lowercase(), identity.to_owned())
        });
        let mut choices = [
            TabScope::All,
            TabScope::Affinity(TabAffinity::Global),
            TabScope::Affinity(TabAffinity::LocalTerminal),
        ]
        .into_iter()
        .map(|scope| {
            let label = self.tab_scope_label(&scope, cx);
            (scope, label, None)
        })
        .collect::<Vec<_>>();
        choices.extend(connections);
        choices
    }

    pub(in crate::workspace) fn render_tab_scope_trigger(
        &self,
        available_width: f32,
        text_color: u32,
        hover_bg: u32,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        use oxideterm_gpui_shell::tabs::scope::{ScopeButton, ScopeTrigger};
        let host = self.tab_host.read(cx);
        let trigger = ScopeTrigger {
            label: self.tab_scope_label(host.scope(), cx),
            filtered: *host.scope() != TabScope::All,
            visible_count: host.main_tabs().count(),
            total_count: host.unfiltered_main_tabs().count(),
            available_width,
            text_color,
            hover_bg,
        }
        .render(&self.tokens, &self.i18n, |button, action, tooltip| {
            let id = action.id();
            let activate = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.clear_workspace_tooltip(id, cx);
                match action {
                    ScopeButton::Pick => this.open_tab_scope_picker(window, cx),
                    ScopeButton::Clear => this.select_tab_scope(TabScope::All, window, cx),
                }
            };
            let workspace = cx.weak_entity();
            button
                .debug_selector(move || id.into())
                .role(gpui::Role::Button)
                .aria_label(tooltip.clone())
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    this.queue_workspace_tooltip(
                        id,
                        tooltip.clone(),
                        f32::from(event.position.x) + 12.0,
                        f32::from(event.position.y) + 16.0,
                        cx,
                    );
                }))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if !*hovered {
                        this.clear_workspace_tooltip(id, cx);
                    }
                }))
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
                    let _ = workspace.update(cx, |this, cx| activate(this, w, cx));
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, w, cx| {
                        activate(this, w, cx);
                        cx.stop_propagation();
                    }),
                )
        })?;
        let workspace = cx.weak_entity();
        Some(
            select_anchor_probe(
                SelectAnchorId::TitlebarTabScope,
                trigger,
                move |anchor, _, cx| {
                    let _ = workspace.update(cx, |this, cx| this.update_select_anchor(anchor, cx));
                },
            )
            .into_any_element(),
        )
    }

    pub(in crate::workspace) fn render_empty_tab_scope(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        oxideterm_gpui_shell::tabs::scope::empty_scope(
            &self.tokens,
            &self.i18n,
            cx.listener(|this, _, window, cx| {
                this.select_tab_scope(TabScope::All, window, cx);
            }),
        )
    }
}
