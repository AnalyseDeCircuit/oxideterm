use super::*;

pub(in crate::workspace) struct GroupResize {
    start: Pixels,
    percent: f32,
    width: f32,
}

impl WorkspaceApp {
    pub(super) fn group_strip(&self, right: bool) -> &Entity<MeasuredTabStrip> {
        if right {
            &self.right_window_tabs
        } else {
            &self.main_window_tabs
        }
    }

    pub(in crate::workspace) fn drag_strip(&self, cx: &App) -> &Entity<MeasuredTabStrip> {
        self.group_strip(self.right_window_tabs.read(cx).state.drag.is_some())
    }

    pub(in crate::workspace) fn strip_at(&self, point: Point<Pixels>, cx: &App) -> Option<bool> {
        self.tab_strip_window_origin?;
        [false, true].into_iter().find(|&right| {
            (!right || self.two_groups_visible(cx))
                && self
                    .group_strip(right)
                    .read(cx)
                    .state
                    .scroll_handle
                    .bounds()
                    .contains(&point)
        })
    }

    pub(in crate::workspace) fn two_groups_visible(&self, cx: &App) -> bool {
        self.tab_host.read(cx).group_selection(true).is_some()
            && !self.onboarding_disclaimer_locked()
    }

    pub(super) fn over_other_strip(&self, id: TabId, point: Point<Pixels>, cx: &App) -> bool {
        let host = self.tab_host.read(cx);
        host.group_eligible(id)
            && !host.is_outside_main_window(id)
            && self.two_groups_visible(cx)
            && self.strip_at(point, cx) == Some(!host.in_right_group(id))
    }

    pub(super) fn move_tab_group(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .tab_host
            .update(cx, |host, _| host.move_to_other_group(id))
        {
            return false;
        }
        self.set_active_tab(id, window, cx);
        true
    }

    pub(in crate::workspace) fn update_group_resize(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &self.group_resize else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_group_resize(cx);
            return;
        }
        let delta = f32::from(event.position.x - drag.start) / drag.width * 100.;
        let sizes = oxideterm_workspace::adjusted_split_sizes(
            &[drag.percent, 100. - drag.percent],
            0,
            delta,
        );
        self.settings_store
            .settings_mut()
            .window_ui
            .left_group_percent = Some(sizes[0]);
        cx.notify();
    }

    pub(in crate::workspace) fn finish_group_resize(&mut self, cx: &mut Context<Self>) {
        if self.group_resize.take().is_some() {
            self.persist_main_window_state(cx);
            cx.notify();
        }
    }

    pub(in crate::workspace) fn render_tab_groups(
        &mut self,
        focused: AnyElement,
        show_tabs: bool,
        env: &ShellEnvironment,
        window_background: &Entity<window_shell::WorkspaceWindowBackgroundEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, AnyElement) {
        let host = self.tab_host.read(cx);
        if !self.two_groups_visible(cx) {
            return (
                show_tabs.then(|| {
                    self.rails.tab_row(
                        self.main_window_tabs.clone().into_any_element(),
                        true,
                        true,
                        env,
                        cx,
                    )
                }),
                focused,
            );
        }
        let right = host.right_focused();
        let other = host
            .group_selection(!right)
            .and_then(|id| host.tab_by_id(id))
            .cloned();
        let settings = self.settings_store.settings();
        let blur_inactive_groups = self.privacy_mode && settings.privacy.blur_inactive_panes;
        let dim_inactive_groups = !blur_inactive_groups && settings.appearance.dim_inactive_panes;
        let glass_tint = self.workbench_glass(window).then(|| {
            oxideterm_gpui_ui::surface::in_app_frosted_glass_canvas_background(&self.tokens)
        });
        let other_body = if let Some(tab) = other {
            let id = tab.id;
            let body =
                self.render_tab_content_for_id(id, &tab.kind, tab.root_pane.as_ref(), window, cx);
            let body = self.wrap_split_drop_region(id, None, body, window);
            let body = self.wrap_content_background(
                window_background,
                body,
                content_background_key(&tab.kind, tab.root_pane.is_some()),
                window,
                cx,
            );
            div()
                .size_full()
                .relative()
                .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.set_active_tab(id, window, cx);
                }))
                .child(body)
                .when(blur_inactive_groups, |panel| {
                    panel.child(oxideterm_gpui_shell::panes::privacy_blur_curtain(
                        &self.tokens,
                        self.render_policy.allow_background_blur,
                    ))
                })
                .when(dim_inactive_groups, |panel| {
                    panel.child(oxideterm_gpui_shell::panes::inactive_pane_dim_scrim(
                        &self.tokens,
                    ))
                })
                .into_any_element()
        } else {
            div()
                .size_full()
                .when(self.window_background_active(), |group| {
                    group.bg(oxideterm_gpui_ui::surface::tab_base_background(
                        &self.tokens,
                    ))
                })
                .when_some(glass_tint, |group, tint| group.bg(tint))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    oxideterm_gpui_ui::button::icon_button(
                        &self.tokens,
                        Self::render_lucide_icon(
                            LucideIcon::Plus,
                            self.tokens.metrics.sidebar_action_icon_size,
                            rgb(self.tokens.ui.text_muted),
                        ),
                        oxideterm_gpui_ui::IconButtonOptions::compact(
                            self.tokens.metrics.tabbar_height,
                        ),
                    )
                    .id("empty-group-new-terminal")
                    .aria_label(self.i18n.t("sessions.tree.actions.new_terminal"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.new_terminal_in_group(!right, window, cx);
                    })),
                )
                .into_any_element()
        };
        let (left, right_body) = if right {
            (other_body, focused)
        } else {
            (focused, other_body)
        };
        let min = oxideterm_workspace::MIN_PANE_FRACTION;
        let percent = self
            .settings_store
            .settings()
            .window_ui
            .left_group_percent
            .unwrap_or(50.)
            .clamp(min, 100. - min);
        let handle = self.tokens.metrics.split_handle_size;
        let width = Rc::new(Cell::new(1.0_f32));
        let extent = width.clone();
        let dragging_groups = self.group_resize.is_some();
        let line_color = if dragging_groups {
            rgb(self.tokens.ui.accent)
        } else {
            self.workspace_chrome_divider()
        };
        let line_width = if dragging_groups { 2.0 } else { 1.0 };
        let hover_line_color = rgba((self.tokens.ui.accent << 8) | 0xcc);
        let divider = div()
            .group("main-tab-group-divider")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .w(px(handle))
            .h_full()
            .flex_none()
            .cursor(CursorStyle::ResizeColumn)
            .bg(if dragging_groups {
                rgba((self.tokens.ui.accent << 8) | 0x1a)
            } else {
                glass_tint.unwrap_or_else(|| rgba(0x00000000))
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px((handle - line_width) / 2.0))
                    .w(px(line_width))
                    .bg(line_color)
                    .group_hover("main-tab-group-divider", move |style| {
                        style
                            .left(px((handle - 2.0) / 2.0))
                            .w(px(2.0))
                            .bg(hover_line_color)
                    }),
            )
            .when(dragging_groups, |divider| {
                divider.child(
                    gpui::deferred(oxideterm_gpui_shell::panes::split_ratio_badge(
                        &self.tokens,
                        percent,
                        100.0 - percent,
                    ))
                    .with_priority(10),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if event.click_count >= 2 {
                        this.settings_store
                            .settings_mut()
                            .window_ui
                            .left_group_percent = None;
                        this.persist_main_window_state(cx);
                    } else {
                        this.group_resize = Some(GroupResize {
                            start: event.position.x,
                            percent,
                            width: extent.get(),
                        });
                    }
                    cx.notify();
                }),
            );
        let column = |side: bool, body: AnyElement, size: f32| {
            div()
                .id(("main-tab-group", side as usize))
                .flex()
                .flex_col()
                .flex_none()
                .flex_shrink_1()
                .flex_basis(relative(size / 100.))
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .when(show_tabs, |col| {
                    let bar = self.rails.tab_row(
                        self.group_strip(side).clone().into_any_element(),
                        !side,
                        side,
                        env,
                        cx,
                    );
                    if let Some(tint) = glass_tint {
                        col.child(div().w_full().flex_none().bg(tint).child(bar))
                    } else {
                        col.child(bar)
                    }
                })
                .child(
                    div()
                        .flex_1()
                        .relative()
                        .overflow_hidden()
                        .child(div().absolute().inset_0().child(body)),
                )
        };
        let row = div()
            .size_full()
            .flex()
            .child(column(false, left, percent))
            .child(divider)
            .child(column(true, right_body, 100. - percent));
        (
            None,
            div()
                .size_full()
                .child(row)
                .on_children_prepainted(move |bounds, _, _| {
                    if let Some(rect) = bounds.first() {
                        width.set((f32::from(rect.size.width) - handle).max(1.));
                    }
                })
                .into_any_element(),
        )
    }
}
