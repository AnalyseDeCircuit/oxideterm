// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use plugin_entity::toolbar::{OverlayFocus, PluginOverlayAnchor, ToolbarEffect};

/// The window owns focus, mounting, and dispatch. The plugin entity decides
/// which pane holds the shared card and which runtimes still have consumers.
impl WorkspaceApp {
    /// Installed, enabled, and activatable as a process runtime. Mirrors the
    /// connection-plugin predicate; permission review blocks activation.
    pub(in crate::workspace) fn native_plugin_available(&self, plugin_id: &str, cx: &App) -> bool {
        self.plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .any(|plugin| {
                plugin.manifest.id == plugin_id
                    && plugin_host::native_plugin_process_activatable(plugin)
            })
    }

    /// Resolves a contributed toolbar action definition by plugin and action
    /// id; a missing entry means the plugin no longer declares it.
    pub(in crate::workspace) fn plugin_toolbar_definition<'a>(
        &self,
        plugin_id: &str,
        action_id: &str,
        cx: &'a App,
    ) -> Option<&'a plugin_host::NativePluginTerminalToolbarActionDef> {
        self.plugin_entity
            .read(cx)
            .toolbar_definition(plugin_id, action_id)
    }

    pub(in crate::workspace) fn apply_plugin_toolbar_state(
        &mut self,
        plugin_id: &str,
        action_id: &str,
        state_id: &str,
        pane_id: PaneId,
        window_handle: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        let Some((changed, overlay)) = self.plugin_entity.update(cx, |plugins, _| {
            plugins.report_toolbar_state(plugin_id, action_id, pane_id, state_id)
        }) else {
            return;
        };
        self.apply_plugin_overlay_lifecycle(
            plugin_id,
            action_id,
            overlay,
            pane_id,
            window_handle,
            cx,
        );
        if changed && let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
            self.push_plugin_toolbar_specs_for_pane(pane_id, &pane, cx);
        }
    }
    fn apply_plugin_overlay_lifecycle(
        &mut self,
        plugin_id: &str,
        action_id: &str,
        overlay: bool,
        pane_id: PaneId,
        window_handle: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        let focus = self.plugin_overlay_focus(cx);
        let effects = self.plugin_entity.update(cx, |plugins, _| {
            plugins.update_overlay(plugin_id, action_id, overlay, pane_id, window_handle, focus)
        });
        self.apply_toolbar_effects(effects, cx);
    }

    fn plugin_overlay_focus(&self, cx: &App) -> OverlayFocus {
        let visible_window = if !self.app_lock.locked
            && self.window_registry.is_main_window_visible()
            && self.window_registry.main_active
            && self.settings_store.settings().terminal.command_bar.enabled
        {
            self.window_registry
                .handle_for_role(window_registry::WindowRole::Main)
        } else {
            None
        };
        OverlayFocus {
            pane: self.active_pane_id(cx),
            visible_window,
        }
    }

    // Dispatch outside the entity update: the host resolver samples that same entity.
    fn apply_toolbar_effects(&mut self, effects: Vec<ToolbarEffect>, cx: &mut Context<Self>) {
        let mut repaint = false;
        for effect in effects {
            match effect {
                ToolbarEffect::Runtime(id) => {
                    if self.plugin_entity.read(cx).toolbar_engaged(&id) {
                        self.activate_toolbar_plugin(&id, cx);
                    } else {
                        self.plugin_entity
                            .update(cx, |plugins, _| plugins.stop_runtime_plugin(&id));
                    }
                }
                ToolbarEffect::Event {
                    plugin_id,
                    name,
                    payload,
                } => {
                    self.dispatch_native_plugin_event(plugin_id, name, payload, cx);
                    repaint = true;
                }
            }
        }
        if repaint {
            cx.notify();
        }
    }
    pub(super) fn activate_toolbar_plugin(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        if self
            .plugin_entity
            .read(cx)
            .runtime_active_or_loading(plugin_id)
        {
            return;
        }
        let resolver = self.native_plugin_host_api_resolver(cx);
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.start_runtime_plugin_activation(plugin_id, resolver)
        });
    }

    pub(in crate::workspace) fn sync_plugin_overlay_visibility(&mut self, cx: &mut Context<Self>) {
        if self.plugin_entity.read(cx).overlay_members().is_empty() {
            return;
        }
        let focus = self.plugin_overlay_focus(cx);
        let effects = self
            .plugin_entity
            .update(cx, |plugins, _| plugins.sync_overlay_focus(focus));
        self.apply_toolbar_effects(effects, cx);
    }
    fn plugin_overlay_bound<'a>(&self, cx: &'a App) -> Option<&'a PluginOverlayAnchor> {
        self.plugin_entity
            .read(cx)
            .overlay_members()
            .get(&self.active_pane_id(cx)?)
    }

    /// Whether the overlay card may render in this window; the call site
    /// additionally requires the window to be focused, so an unfocused
    /// member window shows nothing.
    pub(in crate::workspace) fn plugin_overlay_targets_window(
        &self,
        window: gpui::AnyWindowHandle,
        cx: &App,
    ) -> bool {
        self.plugin_overlay_bound(cx)
            .is_some_and(|member| member.window == Some(window))
    }

    /// The card renders only while a member holds the active pane; a closed
    /// pane loses its membership, so the card never follows focus onto another
    /// pane.
    pub(in crate::workspace) fn plugin_overlay_visible(&self, cx: &App) -> bool {
        self.plugin_overlay_bound(cx)
            .is_some_and(|member| self.tab_host.read(cx).panes().contains_key(&member.pane_id))
    }

    /// Bottom-right overlay card rendering the bound member's `overlayTab`
    /// runtime view. Renders nothing until the activated plugin registers its
    /// view; content refresh is the plugin's responsibility.
    pub(in crate::workspace) fn render_plugin_overlay_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let Some(bound) = self.plugin_overlay_bound(cx).cloned() else {
            return div().into_any_element();
        };
        let Some(definition) =
            self.plugin_toolbar_definition(&bound.plugin_id, &bound.action_id, cx)
        else {
            return div().into_any_element();
        };
        let Some(tab_id) = definition.overlay_tab.as_deref() else {
            return div().into_any_element();
        };
        let Some(mut view) = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_tab_view(&bound.plugin_id, tab_id)
        else {
            return div().into_any_element();
        };
        super::plugin_ui::localize_native_plugin_schema(&mut view.schema, self.i18n.locale());
        let title = view
            .schema
            .title
            .clone()
            .unwrap_or_else(|| view.title.clone());
        let body = self.render_native_plugin_declarative_schema(
            &bound.plugin_id,
            "tab",
            &view.tab_id,
            view.schema,
            cx,
        );
        let modern = self.tokens.is_modern_shell();
        let panel_radius = if modern {
            self.tokens.radii.modern_menu()
        } else {
            self.tokens.radii.lg
        };
        let border_color = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
        } else {
            rgb(theme.border)
        };
        div()
            .absolute()
            .bottom(px(12.0))
            .right(px(12.0))
            .w(px(340.0))
            .max_h(px(420.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(panel_radius))
            .when(modern, |panel| panel.clip_rounded())
            .border_1()
            .border_color(border_color)
            .bg(rgb(if modern {
                theme.bg_elevated
            } else {
                theme.bg_panel
            }))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.tokens,
            ))
            // Panel clicks must not fall through to the terminal surface and
            // steal focus; the schema body keeps its own blur/select handling.
            .on_mouse_down(MouseButton::Left, |_, _, cx: &mut App| {
                cx.stop_propagation();
            })
            .on_scroll(cx.listener(|this, _event, _window, cx| {
                this.close_native_plugin_select(cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(title),
                    )
                    .child(
                        div()
                            .id("plugin-overlay-close")
                            .cursor_pointer()
                            .px(px(4.0))
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(theme.text_muted))
                            .child("×")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    // Closing the card equals the toolbar chip
                                    // cycling to the default state: it releases
                                    // the bound member and re-derives the
                                    // runtime.
                                    let Some(bound) = this.plugin_overlay_bound(cx).cloned() else {
                                        return;
                                    };
                                    let Some(definition) = this.plugin_toolbar_definition(
                                        &bound.plugin_id,
                                        &bound.action_id,
                                        cx,
                                    ) else {
                                        return;
                                    };
                                    let default = definition.default_state.clone();
                                    this.apply_plugin_toolbar_state(
                                        &bound.plugin_id,
                                        &bound.action_id,
                                        &default,
                                        bound.pane_id,
                                        bound.window,
                                        cx,
                                    );
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    // The card's height is content-driven (no definite height),
                    // so the body must size to its content; a flex_1 basis of
                    // zero would collapse it to an empty window frame.
                    .max_h(px(370.0))
                    .overflow_y_scrollbar()
                    .px(px(10.0))
                    .pb(px(10.0))
                    .child(body),
            )
            .into_any_element()
    }

    /// Removes every toolbar state entry owned by a closed pane, releases the
    /// overlay membership it held, and re-derives the runtime of every
    /// affected plugin. Reconnecting opens a fresh pane that seeds the default
    /// state.
    pub(in crate::workspace) fn plugin_toolbar_pane_closed(
        &mut self,
        pane_id: &PaneId,
        cx: &mut Context<Self>,
    ) {
        let focus = self.plugin_overlay_focus(cx);
        let effects = self
            .plugin_entity
            .update(cx, |plugins, _| plugins.close_toolbar_pane(*pane_id, focus));
        self.apply_toolbar_effects(effects, cx);
    }

    pub(in crate::workspace) fn sync_plugin_toolbar_state(&mut self, cx: &mut Context<Self>) {
        let locale = self.i18n.locale();
        if !self
            .plugin_entity
            .update(cx, |plugins, _| plugins.take_toolbar_refresh(locale))
        {
            return;
        }
        let panes = self
            .tab_host
            .read(cx)
            .panes()
            .iter()
            .map(|(id, pane)| (*id, pane.clone()))
            .collect::<Vec<_>>();
        for (id, pane) in panes {
            let specs = self.plugin_entity.read(cx).toolbar_specs(id);
            pane.update(cx, |pane, cx| pane.set_toolbar_actions(specs, cx));
        }
    }
    /// Pushes the chip specs for one pane; used when a pane registers so the
    /// new pane renders the contributed default states immediately.
    pub(in crate::workspace) fn push_plugin_toolbar_specs_for_pane(
        &self,
        pane_id: PaneId,
        pane: &gpui::Entity<TerminalPane>,
        cx: &mut Context<Self>,
    ) {
        let locale = self.i18n.locale();
        let specs = self
            .plugin_entity
            .update(cx, |plugins, _| plugins.pane_toolbar_specs(pane_id, locale));
        pane.update(cx, |pane, cx| pane.set_toolbar_actions(specs, cx));
    }
}
#[cfg(test)]
mod overlay_lifecycle_tests {
    use super::*;
    use crate::workspace::session_manager::tests::isolated_workspace_fixture;
    use gpui::TestAppContext;

    /// WorkspaceApp owns process-wide storage, so run the overlay state
    /// machine against an isolated portable fixture directory like the other
    /// workspace-level tests. The shell window registers as Main, which the
    /// visibility check compares against the member window.
    fn overlay_test_workspace(
        cx: &mut TestAppContext,
    ) -> Option<(Entity<WorkspaceApp>, gpui::AnyWindowHandle)> {
        let _fixture_dir = isolated_workspace_fixture(cx, "OXIDETERM_PLUGIN_OVERLAY_TEST_DIR")?;
        let settings_path = default_settings_path();
        let mut settings = SettingsStore::load_from_path(settings_path).unwrap();
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        cx.executor().allow_parking();
        let (shell, _window_cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let window = workspace.update(cx, |workspace, cx| {
            workspace.handle_window_activation_change(true, true, cx);
            workspace
                .window_registry
                .handle_for_role(window_registry::WindowRole::Main)
                .expect("the shell window registers as main")
        });
        Some((workspace, window))
    }

    /// Installs one tab with three panes so focus can move between overlay
    /// members and a non-member pane; the first pane starts active.
    fn overlay_test_panes(
        workspace: &Entity<WorkspaceApp>,
        cx: &mut TestAppContext,
    ) -> [PaneId; 3] {
        let panes = [PaneId(1), PaneId(2), PaneId(3)];
        workspace.update(cx, |ws, cx| {
            ws.tab_host.update(cx, |host, _cx| {
                host.insert_and_select_main_tab(Tab {
                    id: TabId(1),
                    kind: TabKind::LocalTerminal,
                    title: "overlay-test".into(),
                    title_source: TabTitleSource::Static,
                    root_pane: Some(PaneNode::leaf(panes[0], TerminalSessionId(1))),
                    active_pane_id: Some(panes[0]),
                });
                assert!(host.split_pane(
                    TabId(1),
                    panes[0],
                    PaneId(10),
                    SplitDirection::Horizontal,
                    panes[1],
                    TerminalSessionId(2),
                ));
                assert!(host.split_pane(
                    TabId(1),
                    panes[1],
                    PaneId(11),
                    SplitDirection::Horizontal,
                    panes[2],
                    TerminalSessionId(3),
                ));
                assert!(host.set_active_pane(Some(TabId(1)), panes[0]));
            });
        });
        panes
    }

    #[gpui::test]
    fn plugin_overlay_membership_lifecycle_and_pane_close(cx: &mut TestAppContext) {
        let Some((workspace, window)) = overlay_test_workspace(cx) else {
            return;
        };
        let [first, second, _third] = overlay_test_panes(&workspace, cx);
        workspace.update(cx, |ws, cx| {
            // Active pane claim binds and opens; an inactive pane's claim coexists
            // without preempting or opening the card.
            ws.apply_plugin_overlay_lifecycle("p", "a1", true, first, Some(window), cx);
            let member = ws
                .plugin_entity
                .read(cx)
                .overlay_members()
                .get(&first)
                .expect("first claim registers a member");
            assert_eq!(
                (member.plugin_id.as_str(), member.action_id.as_str()),
                ("p", "a1")
            );
            assert!(member.opened);
            assert!(member.visible);

            ws.apply_plugin_overlay_lifecycle("p", "a2", true, second, Some(window), cx);
            assert_eq!(ws.plugin_entity.read(cx).overlay_members().len(), 2);
            assert!(
                ws.plugin_entity.read(cx).overlay_members()[&first].opened,
                "the bound member keeps the card"
            );
            let second_member = &ws.plugin_entity.read(cx).overlay_members()[&second];
            assert!(
                !second_member.opened,
                "an inactive claim must not open the card"
            );
            assert!(!second_member.visible);
            assert!(ws.plugin_entity.read(cx).overlay_members()[&first].visible);

            // Releasing one member drops only that member.
            ws.apply_plugin_overlay_lifecycle("p", "a1", false, first, Some(window), cx);
            assert!(
                !ws.plugin_entity
                    .read(cx)
                    .overlay_members()
                    .contains_key(&first)
            );
            assert!(
                ws.plugin_entity
                    .read(cx)
                    .overlay_members()
                    .contains_key(&second)
            );
            ws.apply_plugin_overlay_lifecycle("p", "a2", false, second, Some(window), cx);
            assert!(ws.plugin_entity.read(cx).overlay_members().is_empty());

            // Re-reporting an action keeps its binding and ignores unrelated releases.
            ws.apply_plugin_overlay_lifecycle("p", "a1", true, first, Some(window), cx);
            assert!(ws.plugin_entity.read(cx).overlay_members()[&first].opened);

            ws.apply_plugin_overlay_lifecycle("p", "a2", true, first, Some(window), cx);
            let replaced = ws
                .plugin_entity
                .read(cx)
                .overlay_members()
                .get(&first)
                .expect("replacement member");
            assert_eq!(replaced.action_id, "a2");
            assert!(
                replaced.opened,
                "the bound pane's card moved to the new action"
            );
            assert!(replaced.visible);
            assert_eq!(ws.plugin_entity.read(cx).overlay_members().len(), 1);

            ws.apply_plugin_overlay_lifecycle("p", "a2", true, first, Some(window), cx);
            assert!(ws.plugin_entity.read(cx).overlay_members()[&first].opened);
            assert!(ws.plugin_entity.read(cx).overlay_members()[&first].visible);

            ws.apply_plugin_overlay_lifecycle("p", "a1", false, first, Some(window), cx);
            assert_eq!(
                ws.plugin_entity.read(cx).overlay_members()[&first].action_id,
                "a2"
            );

            // A fresh claim on the same pane must be visible without a timer tick.
            ws.apply_plugin_overlay_lifecycle("p", "a2", false, first, Some(window), cx);
            assert!(ws.plugin_entity.read(cx).overlay_members().is_empty());

            ws.apply_plugin_overlay_lifecycle("p", "a2", true, first, Some(window), cx);
            let reclaimed = ws
                .plugin_entity
                .read(cx)
                .overlay_members()
                .get(&first)
                .expect("reclaim registers");
            assert!(reclaimed.opened && reclaimed.visible);

            // Closing a pane removes only that pane's membership and toolbar state entries.
            ws.apply_plugin_overlay_lifecycle("p", "a3", true, second, Some(window), cx);
            ws.plugin_entity.update(cx, |plugins, _| {
                plugins.record_toolbar_state("p", "a2", first, "overlay", "default")
            });
            ws.plugin_toolbar_pane_closed(&first, cx);
            assert!(
                !ws.plugin_entity
                    .read(cx)
                    .overlay_members()
                    .contains_key(&first)
            );
            assert!(
                ws.plugin_entity
                    .read(cx)
                    .overlay_members()
                    .contains_key(&second),
                "closing one pane must not drop other members"
            );
            assert!(
                ws.plugin_entity
                    .read(cx)
                    .toolbar_state("p", "a2", first)
                    .is_none()
            );
        });
    }

    #[gpui::test]
    fn plugin_overlay_tracks_visibility_focus_loss_and_handover(cx: &mut TestAppContext) {
        let Some((workspace, window)) = overlay_test_workspace(cx) else {
            return;
        };
        let [first, second, third] = overlay_test_panes(&workspace, cx);
        workspace.update(cx, |ws, cx| {
            ws.apply_plugin_overlay_lifecycle("p", "a1", true, first, Some(window), cx);
            ws.apply_plugin_overlay_lifecycle("p", "a2", true, second, Some(window), cx);
        });

        // The active member reports visibility before any timer advances.
        cx.run_until_parked();
        workspace.read_with(cx, |ws, cx| {
            let member = &ws.plugin_entity.read(cx).overlay_members()[&first];
            assert!(member.opened);
            assert!(member.visible, "the focused main-window member is visible");
            assert!(!ws.plugin_entity.read(cx).overlay_members()[&second].opened);
        });

        workspace.update(cx, |ws, cx| {
            ws.handle_window_activation_change(false, true, cx);
            assert!(!ws.plugin_entity.read(cx).overlay_members()[&first].visible);
            assert!(ws.plugin_entity.read(cx).overlay_members()[&first].opened);
            ws.handle_window_activation_change(true, true, cx);
            assert!(ws.plugin_entity.read(cx).overlay_members()[&first].visible);
        });
        // Moving focus to a non-member pane hides the card without closing it.
        workspace.update(cx, |ws, cx| {
            ws.tab_host.update(cx, |host, _cx| {
                assert!(host.set_active_pane(Some(TabId(1)), third));
            });
            ws.sync_active_tab_surface(cx);
        });
        cx.run_until_parked();
        workspace.read_with(cx, |ws, cx| {
            let member = &ws.plugin_entity.read(cx).overlay_members()[&first];
            assert!(
                member.opened,
                "losing focus to a non-member pane must not close the card"
            );
            assert!(!member.visible, "the hidden holder reports invisible");
            assert_eq!(
                ws.plugin_entity
                    .read(cx)
                    .overlay_members()
                    .values()
                    .filter(|member| member.opened)
                    .count(),
                1
            );
        });

        // Moving focus to the second member hands the card over and closes the previous holder.
        workspace.update(cx, |ws, cx| {
            ws.tab_host.update(cx, |host, _cx| {
                assert!(host.set_active_pane(Some(TabId(1)), second));
            });
            ws.sync_active_tab_surface(cx);
        });
        cx.run_until_parked();
        workspace.read_with(cx, |ws, cx| {
            let old_holder = &ws.plugin_entity.read(cx).overlay_members()[&first];
            assert!(!old_holder.opened, "the old holder receives overlayClosed");
            assert!(!old_holder.visible, "closing resets the visibility mirror");
            assert!(
                ws.plugin_entity
                    .read(cx)
                    .overlay_members()
                    .contains_key(&first),
                "the old holder keeps its overlay membership"
            );
            let new_holder = &ws.plugin_entity.read(cx).overlay_members()[&second];
            assert!(
                new_holder.opened,
                "the newly bound member receives overlayOpened"
            );
            assert!(
                new_holder.visible,
                "the focused main-window member is visible"
            );
        });
    }
}
