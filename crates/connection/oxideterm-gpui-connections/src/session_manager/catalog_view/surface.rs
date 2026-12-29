use super::*;
use oxideterm_gpui_ui::{
    MaterialRole,
    button::ToolbarButtonIconPosition,
    dropdown_menu::{DropdownMenuItemKind, dropdown_menu_item},
    material_surface,
    select::select_anchor_probe,
};

const MANAGER_TOOLBAR_SEARCH_WIDTH: f32 = 384.0; // Tauri max-w-sm
const MANAGER_VIEW_MODE_MENU_WIDTH: f32 = 168.0; // Tauri DropdownMenuContent min-w-[160px] plus native menu padding.
const MANAGER_VIEW_MODE_MENU_HEIGHT: f32 = 104.0; // Three compact radio rows plus menu padding.
const MANAGER_SORT_MENU_WIDTH: f32 = 184.0; // Sort fields reuse the compact toolbar dropdown rhythm.
const MANAGER_SORT_MENU_HEIGHT: f32 = 264.0; // Custom order, separator, seven radio rows, plus menu padding.
const MANAGER_BATCH_MOVE_MENU_WIDTH: f32 = 220.0; // Tauri batch move DropdownMenuContent natural width.
const MANAGER_BATCH_MOVE_MENU_HEIGHT: f32 = 260.0; // Keeps long group lists scrollable without covering the viewport.
const MANAGER_RESPONSIVE_SM: f32 = 640.0;
const MANAGER_RESPONSIVE_MD: f32 = 768.0;

impl CatalogView {
    pub(super) fn render_session_manager_surface(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let has_background = self.environment.has_background;
        let (
            view_mode,
            row_action_menu,
            view_mode_menu_open,
            sort_menu_open,
            show_batch_move,
            has_selection,
            multi_select_active,
        ) = {
            let session_manager = self.session_manager.read(cx);
            (
                session_manager.view_mode,
                (!session_manager.show_group_manager)
                    .then(|| session_manager.row_action_menu.clone())
                    .flatten(),
                session_manager.view_mode_menu_open,
                session_manager.sort_menu_open,
                session_manager.show_batch_move,
                !session_manager.selected_items.is_empty(),
                session_manager.is_multi_select_active(),
            )
        };
        let content = self.render_session_manager_view_content(window, has_background, cx);
        let content = oxideterm_gpui_ui::motion::fade_in(
            &self.tokens,
            ("session-manager-view", view_mode as usize),
            div().size_full().child(content),
            oxideterm_gpui_ui::motion::MotionDuration::Micro,
        );
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // Session Manager is ordinary UI chrome, so it must explicitly
            // follow the configured Tauri UI font instead of inheriting a
            // terminal/mono font from surrounding tab content.
            .font_family(self.environment.ui_font.clone())
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .text_color(rgb(theme.text))
            .child(self.render_session_manager_toolbar(window, has_background, cx))
            .when(multi_select_active, |surface| {
                surface.child(self.render_session_manager_batch_bar(has_background, cx))
            })
            .child(div().flex_1().min_h(px(0.0)).min_w(px(0.0)).child(content))
            .when_some(row_action_menu, |surface, menu| {
                let menu =
                    self.render_session_manager_row_action_menu(menu, window, has_background, cx);
                let backdrop = self.context_menu_backdrop(menu, cx).on_scroll(cx.listener(
                    |this, _event, _window, cx| {
                        // Pointer-positioned menus are stale as soon as their list scrolls.
                        this.close_session_row_menus(cx);
                        cx.stop_propagation();
                    },
                ));
                surface.child(backdrop)
            })
            .when(view_mode_menu_open, |surface| {
                surface.child(self.context_menu_backdrop(
                    self.render_session_manager_view_mode_menu(window, has_background, cx),
                    cx,
                ))
            })
            .when(sort_menu_open, |surface| {
                surface.child(self.context_menu_backdrop(
                    self.render_session_manager_sort_menu(
                        window,
                        has_background,
                        SelectAnchorId::SessionManagerSort,
                        false,
                        cx,
                    ),
                    cx,
                ))
            })
            .when(has_selection && show_batch_move, |surface| {
                surface.child(
                    self.context_menu_backdrop(self.render_batch_move_popover(window, cx), cx),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_session_manager_toolbar(
        &self,
        window: &Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (multi_select_active, search_query) = {
            let manager = self.session_manager.read(cx);
            (
                manager.is_multi_select_active(),
                manager.search_query.clone(),
            )
        };
        let viewport_width = f32::from(window.viewport_size().width);
        let show_primary_labels = viewport_width >= MANAGER_RESPONSIVE_SM;
        let show_secondary_labels = viewport_width >= MANAGER_RESPONSIVE_MD;
        div()
            .min_h(px(48.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(self.workspace_chrome_divider())
            .bg(theme_bg(theme.bg, has_background))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                    this.open_session_manager_context_menu(
                        SessionManagerRowActionTarget::GroupRoot,
                        f32::from(event.position.x),
                        f32::from(event.position.y),
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.0))
                    .max_w(px(MANAGER_TOOLBAR_SEARCH_WIDTH))
                    .child(self.render_session_text_input(
                        SessionManagerInput::Search,
                        &search_query,
                        self.i18n.t("sessionManager.toolbar.search_placeholder"),
                        cx,
                    )),
            )
            .child(
                self.render_toolbar_button(
                    LucideIcon::Plus,
                    self.i18n.t("sessionManager.toolbar.new_connection"),
                    ButtonVariant::Ghost,
                    has_background,
                    show_primary_labels,
                    cx.listener(|this, _event, window, cx| {
                        this.action(
                            CatalogAction::NewConnectionInGroup(String::new()),
                            Some(window),
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .flex_none(),
            )
            .when(self.host_tools, |toolbar| {
                toolbar.child(
                    self.render_toolbar_button(
                        LucideIcon::Layers,
                        self.i18n.t("sessionManager.batchAdd.button"),
                        ButtonVariant::Ghost,
                        has_background,
                        show_primary_labels,
                        cx.listener(|this, _event, _window, cx| {
                            this.action(CatalogAction::ShowBatchAdd, None, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .flex_none(),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(14.0))
                            .bg(self.workspace_chrome_divider()),
                    )
                    .child(self.render_session_manager_sort_trigger(
                        has_background,
                        show_secondary_labels,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(14.0))
                            .bg(self.workspace_chrome_divider()),
                    )
                    .child(self.render_session_manager_view_mode_trigger(
                        has_background,
                        show_secondary_labels,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(14.0))
                            .bg(self.workspace_chrome_divider()),
                    )
                    .child(self.render_toolbar_button(
                        LucideIcon::ListChecks,
                        if multi_select_active {
                            self.i18n.t("sessionManager.batch.done")
                        } else {
                            self.i18n.t("sessionManager.batch.select")
                        },
                        if multi_select_active {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        },
                        has_background,
                        show_secondary_labels,
                        cx.listener(|this, _event, _window, cx| {
                            this.toggle_session_multi_select_mode(cx);
                            cx.stop_propagation();
                        }),
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_session_manager_batch_bar(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (selected_count, total_count, select_all_state, selected_tunnels) = {
            let manager = self.session_manager.read(cx);
            let total_targets = if !manager.all_selection_targets.is_empty() {
                &manager.all_selection_targets
            } else {
                &manager.visible_selection_targets
            };
            let selected_tunnels = manager
                .selected_items
                .iter()
                .map(|target| match target {
                    SessionManagerSelectionTarget::Tunnel(id) => Some(id.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>();
            (
                manager.selected_items.len(),
                total_targets.len(),
                selection_checkbox_state(total_targets, &manager.selected_items),
                selected_tunnels,
            )
        };
        let has_selection = selected_count > 0;
        let count_label = self
            .i18n
            .t("sessionManager.batch.selected_of_total")
            .replace("{{selected}}", &selected_count.to_string())
            .replace("{{total}}", &total_count.to_string());
        let workspace = cx.entity();
        div()
            .min_h(px(36.0))
            .px_3()
            .py_1()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .border_b_1()
            .border_color(self.workspace_chrome_divider())
            .bg(if has_background {
                rgba((theme.accent << 8) | 0x16)
            } else {
                rgba((theme.accent << 8) | 0x0f)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        oxideterm_gpui_ui::checkbox_with_state(
                            &self.tokens,
                            "session-manager-batch-select-all",
                            self.i18n.t("sessionManager.table.select_all"),
                            select_all_state,
                            oxideterm_gpui_ui::CheckboxOptions {
                                disabled: total_count == 0,
                                ..Default::default()
                            },
                        )
                        .when(total_count > 0, |checkbox| {
                            checkbox.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.toggle_select_all_sessions(cx);
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_features(oxideterm_gpui_ui::tabular_nums_features())
                            .text_color(rgb(theme.text_muted))
                            .child(count_label),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(
                        selected_tunnels.filter(|ids| {
                            !ids.is_empty()
                                && ids.iter().any(|id| {
                                    !self.ssh_tunnel_status(id).can_stop()
                                        && !self.is_tunnel_policy_disabled(id)
                                })
                        }),
                        |actions, ids| {
                            actions.child(self.render_batch_action_button(
                                LucideIcon::Play,
                                self.i18n.t("ssh_tunnel.start_selected"),
                                ButtonVariant::Ghost,
                                false,
                                cx.listener(move |this, _event, window, cx| {
                                    this.action(
                                        CatalogAction::StartTunnels(ids.clone()),
                                        Some(window),
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            ))
                        },
                    )
                    .when(cfg!(not(target_family = "wasm")), |row| {
                        row.child(self.render_batch_action_button(
                            LucideIcon::Pencil,
                            self.i18n.t("sessionManager.batch.edit"),
                            ButtonVariant::Ghost,
                            self.environment.edit_targets.is_none(),
                            cx.listener(|this, _event, window, cx| {
                                if let Some(targets) = this.environment.edit_targets.clone() {
                                    this.action(
                                        CatalogAction::EditSelected((*targets).clone()),
                                        Some(window),
                                        cx,
                                    );
                                }
                                cx.stop_propagation();
                            }),
                        ))
                    })
                    .child(select_anchor_probe(
                        SelectAnchorId::SessionManagerBatchMove,
                        self.render_batch_action_button(
                            LucideIcon::FolderInput,
                            self.i18n.t("sessionManager.batch.move_to_group"),
                            ButtonVariant::Ghost,
                            !has_selection,
                            cx.listener(|this, _event, _window, cx| {
                                this.session_manager.update(cx, |manager, cx| {
                                    manager.show_batch_move = !manager.show_batch_move;
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .flex_none(),
                        move |anchor, _window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.update_select_anchor(anchor, cx);
                            });
                        },
                    ))
                    .child(
                        self.render_batch_action_button(
                            LucideIcon::Trash2,
                            self.i18n.t("sessionManager.batch.delete"),
                            ButtonVariant::Destructive,
                            !has_selection,
                            cx.listener(|this, _event, _window, cx| {
                                this.action(CatalogAction::DeleteSelected, None, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .flex_none(),
                    )
                    .child(
                        self.render_batch_action_button(
                            LucideIcon::X,
                            self.i18n.t("sessionManager.batch.done"),
                            ButtonVariant::Ghost,
                            false,
                            cx.listener(|this, _event, _window, cx| {
                                this.exit_session_multi_select_mode(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .flex_none(),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_session_manager_view_mode_trigger(
        &self,
        has_background: bool,
        show_label: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (current_mode, menu_open) = {
            let manager = self.session_manager.read(cx);
            (manager.view_mode, manager.view_mode_menu_open)
        };
        let workspace = cx.entity();
        let trigger = self.render_toolbar_button(
            current_mode.icon(),
            self.i18n.t(current_mode.label_key()),
            ButtonVariant::Ghost,
            has_background,
            show_label,
            cx.listener(move |this, _event, _window, cx| {
                this.toggle_session_view_mode_menu(cx);
                cx.notify();
                cx.stop_propagation();
            }),
        );

        // Keep the trigger rect warm while closed, matching Radix's immediate
        // trigger measurement and avoiding pointer-coordinate drift.
        select_anchor_probe(
            SelectAnchorId::SessionManagerViewMode,
            trigger.when(menu_open, |trigger| trigger.underline()),
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        )
        .into_any_element()
    }

    pub(super) fn render_session_manager_sort_trigger(
        &self,
        has_background: bool,
        show_label: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (direction, sort_field, menu_open) = {
            let manager = self.session_manager.read(cx);
            (
                manager.sort_direction,
                manager.sort_field,
                manager.sort_menu_open,
            )
        };
        let label = self.i18n.t(sort_field.label_key());
        let workspace = cx.entity();
        let trigger = self.render_toolbar_button(
            direction.icon(),
            label,
            ButtonVariant::Ghost,
            has_background,
            show_label,
            cx.listener(move |this, _event, _window, cx| {
                this.toggle_session_sort_menu(cx);
                cx.notify();
                cx.stop_propagation();
            }),
        );

        select_anchor_probe(
            SelectAnchorId::SessionManagerSort,
            trigger.when(menu_open, |trigger| trigger.underline()),
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        )
        .into_any_element()
    }

    pub(super) fn render_session_manager_view_mode_menu(
        &self,
        window: &Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(anchor) = self.select_anchor(SelectAnchorId::SessionManagerViewMode) else {
            return div().into_any_element();
        };
        let modes = [
            SessionManagerViewMode::Tree,
            SessionManagerViewMode::Grid,
            SessionManagerViewMode::List,
        ];
        let mode_labels = modes
            .iter()
            .map(|mode| self.i18n.t(mode.label_key()))
            .collect::<Vec<_>>();
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            MANAGER_VIEW_MODE_MENU_WIDTH,
            260.0,
            true,
            mode_labels.iter().map(String::as_str),
        );
        let viewport = window.viewport_size();
        let placement = catalog_menu_position(
            f32::from(anchor.bounds.right()) - menu_width,
            f32::from(anchor.bounds.bottom()) + 4.0,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            MANAGER_VIEW_MODE_MENU_HEIGHT,
            8.0,
        );
        let mut menu =
            context_menu_event_boundary(dropdown_menu_content(&self.tokens).w(px(menu_width)));
        let current_mode = self.session_manager.read(cx).view_mode;
        for (mode, label) in modes.into_iter().zip(mode_labels) {
            let active = current_mode == mode;
            let item = dropdown_menu_item(
                &self.tokens,
                label,
                DropdownMenuItemKind::Radio(active),
                false,
                false,
            );
            menu = menu.child(self.render_session_manager_menu_action(
                item,
                false,
                false,
                has_background,
                move |this, _event, _window, cx| {
                    this.session_manager.update(cx, |manager, cx| {
                        manager.view_mode = mode;
                        cx.notify();
                    });
                    this.close_session_row_menus(cx);
                    cx.stop_propagation();
                },
                cx,
            ));
        }
        // The trigger probe reports window coordinates. Mount this like the
        // settings/AI popovers instead of as a surface-local absolute child.
        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    &self.tokens,
                    "session-manager-view-menu-motion",
                    div().child(overlay_content_boundary(menu)),
                    -6.0,
                    gpui::point(0.5, 0.0),
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    pub(super) fn render_session_manager_sort_menu(
        &self,
        window: &Window,
        has_background: bool,
        anchor_id: SelectAnchorId,
        sidebar: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(anchor) = self.select_anchor(anchor_id) else {
            return div().into_any_element();
        };
        let fields = [
            SessionSortField::Custom,
            SessionSortField::Name,
            SessionSortField::Host,
            SessionSortField::Port,
            SessionSortField::Username,
            SessionSortField::AuthType,
            SessionSortField::Group,
            SessionSortField::LastUsed,
        ];
        let (current_field, current_direction) = {
            let manager = self.session_manager.read(cx);
            (manager.sort_field, manager.sort_direction)
        };
        let field_labels = fields
            .iter()
            .map(|&field| {
                let mut label = self.i18n.t(field.label_key());
                if current_field == field && field != SessionSortField::Custom {
                    label.push_str(match current_direction {
                        SortDirection::Asc => " ↑",
                        SortDirection::Desc => " ↓",
                    });
                }
                label
            })
            .collect::<Vec<_>>();
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            MANAGER_SORT_MENU_WIDTH,
            280.0,
            true,
            field_labels.iter().map(String::as_str),
        );
        let viewport = window.viewport_size();
        let placement = catalog_menu_position(
            f32::from(anchor.bounds.right()) - menu_width,
            f32::from(anchor.bounds.bottom()) + 4.0,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            MANAGER_SORT_MENU_HEIGHT,
            8.0,
        );
        let mut menu =
            context_menu_event_boundary(dropdown_menu_content(&self.tokens).w(px(menu_width)));
        for (index, (field, label)) in fields.into_iter().zip(field_labels).enumerate() {
            if index == 1 {
                menu = menu.child(dropdown_menu_separator(&self.tokens));
            }
            let active = current_field == field;
            let item = dropdown_menu_item(
                &self.tokens,
                label,
                DropdownMenuItemKind::Radio(active),
                false,
                false,
            );
            menu = menu.child(self.render_session_manager_menu_action(
                item,
                false,
                false,
                has_background,
                move |this, _event, _window, cx| {
                    this.set_session_sort_field(field, cx);
                    // Sidebar uses its own open flag; the tab shares the
                    // entity's sort_menu_open with the row action menu.
                    if sidebar {
                        this.action(CatalogAction::CloseSidebarSort, None, cx);
                    } else {
                        this.close_session_row_menus(cx);
                    }
                    cx.notify();
                    cx.stop_propagation();
                },
                cx,
            ));
        }
        // The sort trigger is inside the tab content, while the popup floats
        // at window level just like Radix DropdownMenuContent in Tauri.
        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    &self.tokens,
                    "session-manager-view-menu-motion",
                    div().child(overlay_content_boundary(menu)),
                    -6.0,
                    gpui::point(0.5, 0.0),
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    pub(super) fn render_batch_move_popover(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let groups = self.environment.stored_groups.clone();
        let Some(anchor) = self.select_anchor(SelectAnchorId::SessionManagerBatchMove) else {
            return div().into_any_element();
        };
        let viewport = window.viewport_size();
        let viewport_height = f32::from(viewport.height);
        let below_y = f32::from(anchor.bounds.bottom()) + 4.0;
        // Open upward when the trigger sits near the bottom edge (such as the sidebar footer).
        let preferred_y = if below_y + MANAGER_BATCH_MOVE_MENU_HEIGHT > viewport_height - 8.0 {
            f32::from(anchor.bounds.top()) - MANAGER_BATCH_MOVE_MENU_HEIGHT - 4.0
        } else {
            below_y
        };
        let placement = catalog_menu_position(
            f32::from(anchor.bounds.left()),
            preferred_y,
            f32::from(viewport.width),
            viewport_height,
            MANAGER_BATCH_MOVE_MENU_WIDTH,
            MANAGER_BATCH_MOVE_MENU_HEIGHT,
            8.0,
        );
        let popup = {
            use oxideterm_gpui_ui::scroll::ScrollableElement;
            material_surface(&self.tokens, div(), MaterialRole::Popover)
                .w(px(MANAGER_BATCH_MOVE_MENU_WIDTH))
                .max_h(px(MANAGER_BATCH_MOVE_MENU_HEIGHT))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgb(theme.border))
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                    &self.tokens,
                ))
                .overflow_y_scrollbar()
                .id("session-manager-batch-move-scroll")
                .track_scroll(&self.batch_move_scroll)
                .stop_scroll_propagation()
                .child(self.render_batch_move_item(
                    None,
                    self.i18n.t("sessionManager.folder_tree.ungrouped"),
                    cx,
                ))
                .children(
                    groups
                        .iter()
                        .cloned()
                        .map(|group| self.render_batch_move_item(Some(group.clone()), group, cx)),
                )
        };

        // Batch move is a Radix dropdown in Tauri; keep it anchored to the
        // actual trigger instead of the old toolbar-relative hard-coded corner.
        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    &self.tokens,
                    "session-manager-batch-move-motion",
                    div().child(overlay_content_boundary(popup)),
                    -6.0,
                    gpui::point(0.5, 0.0),
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    pub(super) fn render_batch_move_item(
        &self,
        group: Option<String>,
        label: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .h(px(34.0))
            .px_3()
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .hover(move |row| row.bg(rgb(theme.bg_hover)))
            .text_color(rgb(theme.text))
            .child(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.action(CatalogAction::MoveSelected(group.clone()), None, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    /// Renders the session manager as a tree-only panel inside the sidebar body.
    /// Reuses the tab's tree row renderer, context menu, and sort menu, but keeps
    /// its own virtual list state so the tab and sidebar don't fight over scroll.
    pub(super) fn render_session_manager_sidebar_surface(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_background = self.environment.has_background;
        let items = std::mem::take(&mut self.environment.items);
        let body = self.render_session_manager_sidebar_tree(items, cx);
        let (row_action_menu, sort_menu_open, show_batch_move, has_selection, multi_select_active) = {
            let manager = self.session_manager.read(cx);
            (
                manager.row_action_menu.clone(),
                manager.sidebar_sort_open,
                manager.show_batch_move,
                !manager.selected_items.is_empty(),
                manager.is_multi_select_active(),
            )
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h(px(0.0)).child(body))
            .when(multi_select_active, |surface| {
                surface.child(self.render_session_manager_sidebar_batch_bar(cx))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .when(sort_menu_open, |this| {
                        this.child(self.context_menu_backdrop(
                            self.render_session_manager_sort_menu(
                                window,
                                has_background,
                                SelectAnchorId::SessionManagerSidebarSort,
                                true,
                                cx,
                            ),
                            cx,
                        ))
                    })
                    .when(has_selection && show_batch_move, |this| {
                        this.child(
                            self.context_menu_backdrop(
                                self.render_batch_move_popover(window, cx),
                                cx,
                            ),
                        )
                    })
                    .when_some(row_action_menu, |this, menu| {
                        this.child(self.context_menu_backdrop(
                            self.render_session_manager_row_action_menu(
                                menu,
                                window,
                                has_background,
                                cx,
                            ),
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }

    fn render_session_manager_sidebar_batch_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let (selected_count, total_count, select_all_state) = {
            let manager = self.session_manager.read(cx);
            let total_targets = if !manager.all_selection_targets.is_empty() {
                &manager.all_selection_targets
            } else {
                &manager.visible_selection_targets
            };
            (
                manager.selected_items.len(),
                total_targets.len(),
                selection_checkbox_state(total_targets, &manager.selected_items),
            )
        };
        let has_selection = selected_count > 0;
        let workspace = cx.entity();
        let move_button = select_anchor_probe(
            SelectAnchorId::SessionManagerBatchMove,
            self.workspace_tooltip_icon_button(
                LucideIcon::FolderInput,
                14.0,
                rgb(if has_selection {
                    theme.text
                } else {
                    theme.text_muted
                }),
                IconButtonOptions {
                    disabled: !has_selection,
                    ..IconButtonOptions::opaque_toolbar(24.0, ButtonRadius::Sm)
                },
                self.i18n.t("sessionManager.batch.move_to_group"),
                "sidebar-batch-move",
                true,
                cx.listener(|this, _event, _window, cx| {
                    this.session_manager.update(cx, |manager, cx| {
                        manager.show_batch_move = !manager.show_batch_move;
                        cx.notify();
                    });
                    cx.stop_propagation();
                }),
                cx.entity(),
            ),
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        );
        let delete_button = self.workspace_tooltip_icon_button(
            LucideIcon::Trash2,
            14.0,
            rgb(if has_selection {
                theme.error
            } else {
                theme.text_muted
            }),
            IconButtonOptions {
                disabled: !has_selection,
                hover_background: Some(rgba((theme.error << 8) | 0x1f)),
                ..IconButtonOptions::opaque_toolbar(24.0, ButtonRadius::Sm)
            },
            self.i18n.t("sessionManager.batch.delete"),
            "sidebar-batch-delete",
            true,
            cx.listener(|this, _event, _window, cx| {
                this.action(CatalogAction::DeleteSelected, None, cx);
                cx.stop_propagation();
            }),
            cx.entity(),
        );
        let done_button = self.workspace_tooltip_icon_button(
            LucideIcon::X,
            14.0,
            rgb(theme.text_muted),
            IconButtonOptions::opaque_toolbar(24.0, ButtonRadius::Sm),
            self.i18n.t("sessionManager.batch.done"),
            "sidebar-batch-done",
            true,
            cx.listener(|this, _event, _window, cx| {
                this.exit_session_multi_select_mode(cx);
                cx.stop_propagation();
            }),
            cx.entity(),
        );
        div()
            .w_full()
            .min_w_0()
            .h(px(36.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .px(px(self.tokens.spacing.two))
            .border_t_1()
            .border_color(rgba((theme.accent << 8) | 0x4d))
            .bg(self.environment.sidebar_background)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        oxideterm_gpui_ui::checkbox_with_state(
                            &self.tokens,
                            "session-manager-sidebar-select-all",
                            String::new(),
                            select_all_state,
                            oxideterm_gpui_ui::CheckboxOptions {
                                disabled: total_count == 0,
                                ..Default::default()
                            },
                        )
                        .when(total_count > 0, |checkbox| {
                            checkbox.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.toggle_select_all_sessions(cx);
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_features(oxideterm_gpui_ui::tabular_nums_features())
                            .text_color(rgb(theme.text))
                            .child(selected_count_label(&self.i18n, selected_count)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .when(cfg!(not(target_family = "wasm")), |row| {
                        row.child(self.workspace_tooltip_icon_button(
                            LucideIcon::Pencil,
                            14.0,
                            rgb(if self.environment.edit_targets.is_some() {
                                theme.text
                            } else {
                                theme.text_muted
                            }),
                            IconButtonOptions {
                                disabled: self.environment.edit_targets.is_none(),
                                ..IconButtonOptions::opaque_toolbar(24.0, ButtonRadius::Sm)
                            },
                            self.i18n.t("sessionManager.batch.edit"),
                            "sidebar-batch-edit",
                            true,
                            cx.listener(|this, _event, window, cx| {
                                if let Some(targets) = this.environment.edit_targets.clone() {
                                    this.action(
                                        CatalogAction::EditSelected((*targets).clone()),
                                        Some(window),
                                        cx,
                                    );
                                }
                                cx.stop_propagation();
                            }),
                            cx.entity(),
                        ))
                    })
                    .child(move_button)
                    .child(delete_button)
                    .child(done_button),
            )
            .into_any_element()
    }

    pub(super) fn render_batch_action_button(
        &self,
        icon: LucideIcon,
        label: String,
        variant: ButtonVariant,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let icon_color = match variant {
            ButtonVariant::Destructive => rgb(0xffffff),
            ButtonVariant::Default => rgb(theme.bg),
            _ => rgb(theme.text),
        };
        self.workspace_toolbar_action_button(
            label,
            Some(Self::render_lucide_icon(icon, 14.0, icon_color)),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Sm,
                    disabled,
                },
                icon_position: ToolbarButtonIconPosition::Leading,
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    pub(super) fn render_toolbar_button(
        &self,
        icon: LucideIcon,
        label: String,
        variant: ButtonVariant,
        has_background: bool,
        show_label: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let icon_color = match variant {
            ButtonVariant::Default => rgb(theme.bg),
            _ => rgb(theme.text),
        };
        // Toolbar commands match Tauri Button chrome while sharing the native
        // disabled/loading action guard with other workspace toolbars.
        self.workspace_toolbar_action_button(
            label,
            Some(Self::render_lucide_icon(icon, 16.0, icon_color)),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Sm,
                    disabled: false,
                },
                has_background,
                show_label,
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    fn toggle_session_view_mode_menu(&self, cx: &mut App) {
        self.session_manager.update(cx, |manager, cx| {
            let was_open = manager.view_mode_menu_open;
            close_session_menu_state(manager);
            manager.view_mode_menu_open = !was_open;
            cx.notify();
        });
    }

    fn toggle_session_sort_menu(&self, cx: &mut App) {
        self.session_manager.update(cx, |manager, cx| {
            let was_open = manager.sort_menu_open;
            close_session_menu_state(manager);
            manager.sort_menu_open = !was_open;
            cx.notify();
        });
    }

    fn set_session_sort_field(&self, field: SessionSortField, cx: &mut App) {
        let (field, direction) = self
            .session_manager
            .update(cx, |manager, cx| manager.apply_sort_field(field, cx));
        self.action(CatalogAction::SetSort { field, direction }, None, cx);
    }
}
