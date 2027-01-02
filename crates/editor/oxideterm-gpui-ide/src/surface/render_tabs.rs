fn tab_scroll_viewport(scroll_handle: &ScrollHandle) -> gpui::Stateful<gpui::Div> {
    // Keep tabs as direct flex children: GPUI derives the horizontal scroll
    // range from this viewport's content bounds.
    div()
        .id("ide-tabs-scroll-viewport")
        .size_full()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .items_center()
        .overflow_x_scroll()
        .track_scroll(scroll_handle)
}

impl IdeSurface {
    fn render_editor_area(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.sync_tab_render_caches(cx);
        let editor_content = div()
            .debug_selector(|| "ide-editor-content".into())
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child({
                #[cfg(not(target_family = "wasm"))]
                let active_preview_tab = self.active_file_preview_tab();
                #[cfg(target_family = "wasm")]
                let active_preview_tab: Option<EditorTabId> = None;

                if let Some(tab_id) = active_preview_tab {
                    #[cfg(not(target_family = "wasm"))]
                    {
                        self.render_active_file_preview(tab_id, cx)
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        let _ = tab_id;
                        div().into_any_element()
                    }
                } else {
                    match self.active_editor() {
                        Some(_) if self.is_markdown_preview() => self.render_markdown_preview(cx),
                        Some(editor) => editor.into_any_element(),
                        None if self
                            .workspace
                            .active_tab()
                            .is_some_and(|tab_id| self.loading_file_tabs.contains(&tab_id)) =>
                        {
                            self.render_loading_file()
                        }
                        None if let Some((tab_id, error)) =
                            self.workspace.active_tab().and_then(|tab| {
                                self.file_open_errors
                                    .get(&tab)
                                    .cloned()
                                    .map(|err| (tab, err))
                            }) =>
                        {
                            self.render_file_open_error(tab_id, &error, cx)
                        }
                        None => self.render_empty_editor(cx),
                    }
                }
            });

        div()
            .flex_1()
            .min_w_0()
            .size_full()
            .flex()
            .flex_col()
            .bg(self.ide_editor_content_bg(self.tokens.ui.bg))
            .child(self.render_tabs(cx))
            .child(editor_content)
            .into_any_element()
    }

    fn render_tabs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tabs = self.workspace.tabs().to_vec();
        let active_tab = self.workspace.active_tab();
        let modern = self.tokens.is_modern_shell();
        let seam = if modern {
            oxideterm_gpui_ui::hairline_divider_color(
                &self.tokens,
                self.runtime_settings.background_active,
            )
        } else {
            oxideterm_gpui_ui::chrome_seam_color(
                &self.tokens,
                self.runtime_settings.background_active,
            )
        };
        let tab_count = tabs.len();
        // GPUI treats an empty scroll container's `content_size` as `bounds.size`,
        // so adding horizontal padding on an empty viewport creates a phantom
        // `max_offset.x` equal to the padding width and shows a full-width scrollbar.
        let mut scroll_viewport = tab_scroll_viewport(&self.tab_scroll_handle)
            .when(modern && tab_count > 0, |vp| vp.px(px(6.0)).gap(px(4.0)));
        let next_is_active: Vec<bool> = tabs
            .iter()
            .enumerate()
            .map(|(idx, _)| {
                tabs.get(idx + 1)
                    .is_some_and(|next| Some(next.id) == active_tab)
            })
            .collect();
        for (tab_index, tab) in tabs.into_iter().enumerate() {
            let active = Some(tab.id) == active_tab;
            let next_tab_active = next_is_active[tab_index];
            let dirty = self.is_tab_dirty(tab.id, cx);
            let loading = self.loading_file_tabs.contains(&tab.id);
            let tab_id = tab.id;
            let tab_group = SharedString::from(format!("ide-tab-group-{}", tab_id.0));
            let is_dragging = self
                .tab_drag
                .is_some_and(|drag| drag.activated && drag.tab_id == tab_id);
            let file_icon = file_icons::file_icon(&tab.title);
            let a11y_view = cx.entity();
            let modern_active_bg = if self.tokens.ui.is_light() {
                rgb(self.tokens.ui.bg_card)
            } else {
                rgb(self.tokens.ui.bg_elevated)
            };
            let modern_active_border = oxideterm_gpui_ui::control_border_color(&self.tokens);
            scroll_viewport = scroll_viewport.child(
                oxideterm_gpui_ui::tab_a11y(
                    div().id(gpui::SharedString::from(format!("ide-tab-{}", tab_id.0))),
                    tab.title.clone(),
                    active,
                    tab_index,
                    tab_count,
                )
                .group(tab_group.clone())
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                    a11y_view.update(cx, |this, cx| {
                        this.activate_tab(tab_id, cx);
                    });
                })
                .when(modern, |tab| {
                    tab.h(px((IDE_WORKSPACE_HEADER_HEIGHT - 8.0).max(24.0)))
                        .rounded(px(self.tokens.radii.modern_row()))
                        .when(active, |tab| {
                            tab.border_1().border_color(modern_active_border).shadow(
                                oxideterm_gpui_ui::surface::modern_pill_shadow(&self.tokens),
                            )
                        })
                })
                .when(!modern, |tab| {
                    tab.h_full()
                        .when(active && tab_index > 0, |tab| {
                            tab.border_l_1().border_color(seam)
                        })
                        .when(active, |tab| tab.border_r_1().border_color(seam))
                        .when(!active && !next_tab_active, |tab| {
                            tab.child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .top(px((IDE_WORKSPACE_HEADER_HEIGHT - 14.0).max(4.0) / 2.0))
                                    .h(px(14.0))
                                    .w(px(1.0))
                                    .bg(seam),
                            )
                        })
                })
                .flex_none()
                .px(px(IDE_TAB_PADDING_X))
                .py(px(IDE_TAB_PADDING_Y))
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .relative()
                .bg(if active {
                    if modern {
                        modern_active_bg
                    } else if self.runtime_settings.background_active {
                        oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                    } else {
                        rgb(self.tokens.ui.bg)
                    }
                } else {
                    rgba(0x00000000)
                })
                .when(!active, |tab| {
                    let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&self.tokens);
                    tab.hover(move |style| style.bg(hover_bg))
                })
                .opacity(if is_dragging { 0.7 } else { 1.0 })
                .when(is_dragging, |this| {
                    this.shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                        &self.tokens,
                    ))
                    .rounded(px(if modern {
                        self.tokens.radii.modern_row()
                    } else {
                        self.tokens.radii.sm
                    }))
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        this.tab_context_menu = None;
                        this.tree_context_menu = None;
                        this.start_tab_drag(tab_id, event.position);
                        if event.click_count >= 2 {
                            this.toggle_tab_pin(tab_id, cx);
                        } else {
                            this.activate_tab(tab_id, cx);
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _event, _window, cx| {
                        this.close_tab(tab_id, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(
                    cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                        this.update_tab_drag(tab_id, event, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                        this.finish_tab_drag(cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        this.tab_context_menu = Some(TabContextMenu {
                            tab_id,
                            x: f32::from(event.position.x),
                            y: f32::from(event.position.y),
                        });
                        this.tree_context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .when(tab.is_pinned, |this| {
                    this.child(self.icon("lucide/pin.svg", 12.0, self.tokens.ui.accent))
                })
                .child(file_icon.render(IDE_FILE_ICON_SIZE, &self.tokens))
                .child(
                    div()
                        .max_w(px(120.0))
                        .truncate()
                        .text_color(rgb(if active {
                            self.tokens.ui.text_heading
                        } else {
                            self.tokens.ui.text_muted
                        }))
                        .when(active, |this| this.font_weight(gpui::FontWeight::MEDIUM))
                        .when(dirty, |this| this.italic())
                        .child(tab.title),
                )
                .when(dirty && !loading, |this| {
                    this.child(
                        div()
                            .size(px(6.0))
                            .when(modern, |dot| dot.rounded_full())
                            .when(!modern, |dot| {
                                dot.rounded(px(self.tokens.radii.active_indicator))
                            })
                            .bg(rgb(self.tokens.ui.accent)),
                    )
                })
                .child(if loading {
                    div()
                        .ml_1()
                        .size(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.spinner_icon(
                            SharedString::from(format!("ide-tab-loading-{tab_id:?}")),
                            12.0,
                            self.tokens.ui.text_muted,
                        ))
                        .into_any_element()
                } else {
                    let close_hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&self.tokens);
                    div()
                        .ml_1()
                        .size(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(self.tokens.radii.sm))
                        .when(!active, |btn| {
                            btn.opacity(0.0)
                                .group_hover(tab_group.clone(), |style| style.opacity(1.0))
                        })
                        .hover(move |style| style.bg(close_hover_bg))
                        .child(self.icon("lucide/x.svg", 12.0, self.tokens.ui.text_secondary))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.close_tab(tab_id, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element()
                })
                .when(active && !modern, |this| {
                    this.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top_0()
                            .h(px(self.tokens.metrics.tab_active_accent_height))
                            .bg(rgb(self.tokens.ui.accent)),
                    )
                }),
            );
        }
        div()
            .id("ide-tabs-scroll")
            .relative()
            .w_full()
            .min_w(px(0.0))
            .flex_none()
            .h(px(IDE_WORKSPACE_HEADER_HEIGHT))
            .overflow_hidden()
            .bg(self.ide_bg(
                if modern {
                    self.tokens.ui.bg
                } else {
                    self.tokens.ui.shell_bg()
                },
                0xff,
            ))
            .flex()
            .items_center()
            // Paint the bottom chrome seam beneath the tab viewport so the
            // active editor tab merges cleanly into the editor canvas below.
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(1.0))
                    .bg(seam),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(scroll_viewport)
                    .when(tab_count > 0, |bar| {
                        bar.child(
                            Scrollbar::new(&self.tab_scroll_handle)
                                .id("ide-tabs-horizontal-scrollbar")
                                .axis(ScrollbarAxis::Horizontal),
                        )
                    }),
            )
            .when(
                self.active_markdown_tab().is_some() && self.active_editor().is_some(),
                |row| row.child(self.render_markdown_toggle(cx)),
            )
            .when_some(
                {
                    #[cfg(not(target_family = "wasm"))]
                    {
                        if let Some((_, previewing)) = self.active_toggleable_preview_tab(cx) {
                            Some(self.render_file_preview_toggle(previewing, cx))
                        } else if let Some(tab_id) = self.active_file_preview_tab() {
                            self.render_preview_download_button(tab_id, cx)
                        } else {
                            None
                        }
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        None::<AnyElement>
                    }
                },
                |row, action| row.child(action),
            )
            .into_any_element()
    }

    fn render_tab_context_menu(
        &self,
        menu: TabContextMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pinned = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.id == menu.tab_id)
            .map(|tab| tab.is_pinned)
            .unwrap_or(false);
        let pin_label = if pinned {
            self.labels.unpin_tab.as_str()
        } else {
            self.labels.pin_tab.as_str()
        };
        let menu_labels = [
            pin_label,
            self.labels.close_tab.as_str(),
            self.labels.close_other_tabs.as_str(),
            self.labels.close_all_tabs.as_str(),
        ];
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            IDE_TAB_CONTEXT_MENU_WIDTH,
            280.0,
            true,
            menu_labels,
        );
        let rows_height = IDE_TAB_CONTEXT_MENU_ITEM_HEIGHT * menu_labels.len() as f32;
        let viewport = window.viewport_size();
        let x = menu
            .x
            .min(f32::from(viewport.width) - menu_width - 8.0)
            .max(8.0);
        let y = menu
            .y
            .min(f32::from(viewport.height) - rows_height - 16.0)
            .max(8.0);

        let popup = context_menu_event_boundary(
            context_menu_content(&self.tokens)
                .w(px(menu_width))
                .min_w_0()
                .child(self.render_tab_context_menu_item(
                    "lucide/pin.svg",
                    pin_label.to_owned(),
                    false,
                    false,
                    cx.listener(move |this, _event, _window, cx| {
                        this.toggle_tab_pin(menu.tab_id, cx);
                        this.tab_context_menu = None;
                        cx.stop_propagation();
                    }),
                ))
                .child(context_menu_separator(&self.tokens))
                .child(self.render_tab_context_menu_item(
                    "lucide/x.svg",
                    self.labels.close_tab.clone(),
                    true,
                    false,
                    cx.listener(move |this, _event, _window, cx| {
                        this.close_tab(menu.tab_id, cx);
                        this.tab_context_menu = None;
                        cx.stop_propagation();
                    }),
                ))
                .children(
                    [
                        (&self.labels.close_other_tabs, Some(menu.tab_id)),
                        (&self.labels.close_all_tabs, None),
                    ]
                    .into_iter()
                    .map(|(label, keep)| {
                        self.render_tab_context_menu_item(
                            "lucide/x.svg",
                            label.clone(),
                            true,
                            !self.can_close_file_tabs(keep),
                            cx.listener(move |this, _event, _window, cx| {
                                this.tab_context_menu = None;
                                this.close_file_tabs(keep, cx);
                                cx.stop_propagation();
                            }),
                        )
                    }),
                ),
        )
        .into_any_element();

        popover_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.tab_context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, _window, cx| {
                    this.tab_context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(gpui::point(px(x), px(y)))
                        .position_mode(AnchoredPositionMode::Window)
                        .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                            &self.tokens,
                            "ide-context-menu-motion",
                            div().child(popup),
                            -4.0,
                            gpui::point(0.0, 0.0),
                        )),
                )
                .with_priority(IDE_TAB_CONTEXT_MENU_Z),
            )
            .into_any_element()
    }

    fn render_tab_context_menu_item(
        &self,
        icon: &'static str,
        label: String,
        danger: bool,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        context_menu_action(
            context_menu_item_with_icon(&self.tokens, icon, label, danger, disabled).w_full(),
            disabled,
            false,
            listener,
        )
        .into_any_element()
    }

    fn open_tree_context_menu(
        &mut self,
        location: IdeLocation,
        is_directory: bool,
        name: String,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.tab_context_menu = None;
        if !self.workspace.file_tree().selection().contains(&location) {
            let _ = self.workspace.select_tree_entry(Some(location.clone()));
        }
        self.tree_context_menu = Some(TreeContextMenu {
            location,
            is_directory,
            name,
            x: f32::from(position.x),
            y: f32::from(position.y),
        });
        cx.notify();
    }

    fn render_tree_context_menu(
        &self,
        menu: TreeContextMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu_width = oxideterm_gpui_ui::estimate_menu_width_with_shortcuts(
            &self.tokens,
            IDE_TREE_CONTEXT_MENU_WIDTH,
            320.0,
            true,
            [
                (self.labels.context_new_file.as_str(), None),
                (self.labels.upload.as_str(), None),
                (self.labels.download.as_str(), None),
                (self.labels.preview.as_str(), None),
                (self.labels.context_new_folder.as_str(), None),
                (self.labels.context_rename.as_str(), Some("F2")),
                (self.labels.context_delete.as_str(), None),
                (self.labels.context_copy.as_str(), None),
                (self.labels.context_cut.as_str(), None),
                (self.labels.context_paste.as_str(), None),
                (self.labels.context_copy_path.as_str(), None),
            ],
        );
        let viewport = window.viewport_size();
        let x = menu
            .x
            .min(f32::from(viewport.width) - menu_width - 8.0)
            .max(8.0);
        let y = menu
            .y
            .min(f32::from(viewport.height) - IDE_TREE_CONTEXT_MENU_MAX_HEIGHT - 8.0)
            .max(8.0);
        let remote_disabled = !self.remote_actions_ready();
        let multiple = self.workspace.file_tree().selection().len() > 1;
        let paste_disabled = remote_disabled || self.tree_clipboard.is_none();

        #[cfg(not(target_family = "wasm"))]
        let preview_item = (!menu.is_directory).then(|| {
            let location = menu.location.clone();
            self.render_tree_context_menu_item(
                "lucide/eye.svg",
                self.labels.preview.clone(),
                None,
                false,
                remote_disabled,
                cx.listener(move |this, _, _, cx| {
                    this.tree_context_menu = None;
                    this.open_tree_entry_as_preview(location.clone(), cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
        });
        #[cfg(target_family = "wasm")]
        let preview_item: Option<AnyElement> = None;

        #[cfg(not(target_family = "wasm"))]
        let transfer_item = Some(self.render_tree_context_menu_item(
            if menu.is_directory {
                "lucide/upload.svg"
            } else {
                "lucide/download.svg"
            },
            if menu.is_directory {
                self.labels.upload.clone()
            } else {
                self.labels.download.clone()
            },
            None,
            false,
            remote_disabled || self.desktop.transfer.is_some(),
            cx.listener(|this, _, window, cx| {
                if let Some(menu) = this.tree_context_menu.take() {
                    this.pick_transfer_file(menu, window, cx);
                }
                cx.stop_propagation();
                cx.notify();
            }),
        ));
        #[cfg(target_family = "wasm")]
        let transfer_item: Option<AnyElement> = None;

        let popup = context_menu_event_boundary(
            context_menu_content(&self.tokens)
                .w(px(menu_width))
                .min_w_0(),
        )
        .child(self.render_tree_context_menu_item(
            "lucide/file-plus.svg",
            self.labels.context_new_file.clone(),
            None,
            false,
            remote_disabled,
            cx.listener({
                let location = menu.location.clone();
                let name = menu.name.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.request_tree_name_input(
                        TreeNameInputKind::NewFile,
                        location.clone(),
                        name.clone(),
                        is_directory,
                        cx,
                    );
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .child(self.render_tree_context_menu_item(
            "lucide/folder-plus.svg",
            self.labels.context_new_folder.clone(),
            None,
            false,
            remote_disabled,
            cx.listener({
                let location = menu.location.clone();
                let name = menu.name.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.request_tree_name_input(
                        TreeNameInputKind::NewFolder,
                        location.clone(),
                        name.clone(),
                        is_directory,
                        cx,
                    );
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .children(preview_item)
        .children(transfer_item)
        .child(self.render_tree_context_menu_divider())
        .child(self.render_tree_context_menu_item(
            "lucide/edit-3.svg",
            self.labels.context_rename.clone(),
            Some("F2"),
            false,
            remote_disabled || multiple,
            cx.listener({
                let location = menu.location.clone();
                let name = menu.name.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.request_tree_name_input(
                        TreeNameInputKind::Rename,
                        location.clone(),
                        name.clone(),
                        is_directory,
                        cx,
                    );
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .child(self.render_tree_context_menu_item(
            "lucide/trash-2.svg",
            self.labels.context_delete.clone(),
            None,
            true,
            remote_disabled,
            cx.listener({
                let location = menu.location.clone();
                let name = menu.name.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.request_delete_tree_item(location.clone(), name.clone(), is_directory, cx);
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .child(self.render_tree_context_menu_divider())
        .child(self.render_tree_context_menu_item(
            "lucide/copy.svg",
            self.labels.context_copy.clone(),
            None,
            false,
            remote_disabled,
            cx.listener({
                let location = menu.location.clone();
                let name = menu.name.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.request_copy_tree_item(location.clone(), name.clone(), is_directory, cx);
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .child(self.render_tree_context_menu_item(
            "lucide/scissors.svg",
            self.labels.context_cut.clone(),
            None,
            false,
            remote_disabled,
            cx.listener({
                let location = menu.location.clone();
                let name = menu.name.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.request_cut_tree_item(location.clone(), name.clone(), is_directory, cx);
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .child(self.render_tree_context_menu_item(
            "lucide/clipboard-paste.svg",
            self.labels.context_paste.clone(),
            None,
            false,
            paste_disabled,
            cx.listener({
                let location = menu.location.clone();
                let is_directory = menu.is_directory;
                move |this, _event, _window, cx| {
                    this.paste_tree_clipboard(location.clone(), is_directory, cx);
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                }
            }),
        ))
        .child(self.render_tree_context_menu_divider())
        .child(self.render_tree_context_menu_item(
            "lucide/copy.svg",
            self.labels.context_copy_path.clone(),
            None,
            false,
            false,
            cx.listener({
                let path = self
                    .workspace
                    .file_tree()
                    .selection()
                    .iter()
                    .cloned()
                    .map(location_path)
                    .collect::<Vec<_>>()
                    .join("\n");
                move |this, _event, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }),
        ))
        .into_any_element();

        popover_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, _window, cx| {
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(gpui::point(px(x), px(y)))
                        .position_mode(AnchoredPositionMode::Window)
                        .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                            &self.tokens,
                            "ide-context-menu-motion",
                            div().child(popup),
                            -4.0,
                            gpui::point(0.0, 0.0),
                        )),
                )
                .with_priority(IDE_TREE_CONTEXT_MENU_Z),
            )
            .into_any_element()
    }

    fn render_tree_context_menu_item(
        &self,
        icon: &'static str,
        label: String,
        shortcut: Option<&'static str>,
        danger: bool,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let row = if let Some(shortcut) = shortcut {
            context_menu_item_with_icon_and_shortcut(
                &self.tokens,
                icon,
                label,
                context_menu_shortcut(&self.tokens, shortcut),
                danger,
                disabled,
            )
        } else {
            context_menu_item_with_icon(&self.tokens, icon, label, danger, disabled)
        }
        .w_full();
        context_menu_action(row, disabled, false, listener).into_any_element()
    }

    fn render_tree_context_menu_divider(&self) -> AnyElement {
        context_menu_separator(&self.tokens).into_any_element()
    }

    fn render_ide_empty_action_chip(
        &self,
        id: &'static str,
        icon_path: &'static str,
        label: String,
        shortcut: Option<&'static str>,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let radius = if modern {
            self.tokens.radii.modern_scaled(8.0, 10.0)
        } else {
            self.tokens.radii.md
        };
        let bg = if modern {
            oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
        } else {
            rgb(theme.bg_panel)
        };
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let border = if modern {
            oxideterm_gpui_ui::control_border_color(&self.tokens)
        } else {
            rgb(theme.border)
        };
        div()
            .id(id)
            .h(px(30.0))
            .px(px(11.0))
            .rounded(px(radius))
            .border_1()
            .border_color(border)
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(theme.text_secondary))
            .hover(move |chip| chip.bg(hover_bg).text_color(rgb(theme.text_heading)))
            .child(self.icon(icon_path, 13.0, theme.text_muted))
            .child(label)
            .when_some(shortcut, |chip, key| {
                chip.child(
                    div()
                        .ml(px(2.0))
                        .px(px(4.5))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(rgba((theme.text << 8) | 0x0f))
                        .text_size(px(10.0))
                        .text_color(rgb(theme.text_muted))
                        .child(key),
                )
            })
            .on_mouse_down(MouseButton::Left, listener)
            .into_any_element()
    }

    fn render_file_open_error(
        &self,
        tab_id: EditorTabId,
        error: &IdeFileError,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let tab = self
            .workspace
            .tabs()
            .iter()
            .find(|tab| tab.id == tab_id)
            .cloned();
        #[cfg(not(target_family = "wasm"))]
        let is_sqlite_snapshot_notice = error.kind == IdeFileErrorKind::Unsupported
            && error.message == SQLITE_SNAPSHOT_REQUIRED_KEY;
        #[cfg(target_family = "wasm")]
        let is_sqlite_snapshot_notice = false;
        let is_unsupported_content = matches!(
            error.kind,
            IdeFileErrorKind::Binary | IdeFileErrorKind::TooLarge
        ) || is_sqlite_snapshot_notice;
        let badge_radius = if modern {
            self.tokens.radii.modern_scaled(14.0, 16.0)
        } else {
            self.tokens.radii.lg
        };
        let (badge_bg, badge_border, badge_icon) = if is_unsupported_content {
            let icon = match tab.as_ref() {
                Some(tab) => file_icons::file_icon(&tab.title).render(24.0, &self.tokens),
                None => self.icon("lucide/alert-triangle.svg", 22.0, theme.warning),
            };
            (
                if modern {
                    oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                } else {
                    rgba((theme.warning << 8) | 0x16)
                },
                if modern {
                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                } else {
                    rgba((theme.warning << 8) | 0x38)
                },
                icon,
            )
        } else {
            (
                rgba((theme.error << 8) | 0x16),
                rgba((theme.error << 8) | 0x38),
                self.icon("lucide/alert-triangle.svg", 22.0, theme.error),
            )
        };

        let message = self.file_error_message(error);
        let title = if is_unsupported_content {
            tab.as_ref().map(|t| t.title.clone())
        } else {
            None
        };

        #[cfg(not(target_family = "wasm"))]
        let download_button: Option<AnyElement> = tab
            .as_ref()
            .filter(|t| {
                is_unsupported_content
                    && matches!(t.location, IdeLocation::Remote { .. })
                    && self.remote_actions_ready()
                    && self.desktop.transfer.is_none()
            })
            .map(|t| {
                let location = t.location.clone();
                let name = t.title.clone();
                self.render_ide_empty_action_chip(
                    "ide-file-open-error-download",
                    "lucide/download.svg",
                    self.labels.download.clone(),
                    None,
                    cx.listener(move |this, _, window, cx| {
                        this.pick_transfer_file(
                            TreeContextMenu {
                                location: location.clone(),
                                is_directory: false,
                                name: name.clone(),
                                x: 0.0,
                                y: 0.0,
                            },
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
            });
        #[cfg(target_family = "wasm")]
        let download_button: Option<AnyElement> = None;

        let close_button = self.render_ide_empty_action_chip(
            "ide-file-open-error-close",
            "lucide/x.svg",
            self.labels.close_tab.clone(),
            None,
            cx.listener(move |this, _, _window, cx| {
                this.close_tab(tab_id, cx);
                cx.stop_propagation();
            }),
        );

        div()
            .debug_selector(|| "ide-file-open-error".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.0))
            .bg(self.ide_editor_content_bg(theme.bg))
            .child(
                div()
                    .size(px(52.0))
                    .rounded(px(badge_radius))
                    .border_1()
                    .border_color(badge_border)
                    .bg(badge_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(badge_icon),
            )
            .when_some(title, |container, name| {
                container.child(
                    div()
                        .mt(px(14.0))
                        .max_w(px(380.0))
                        .truncate()
                        .text_size(px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(name),
                )
            })
            .child(
                div()
                    .mt(px(if is_unsupported_content && tab.is_some() {
                        6.0
                    } else {
                        14.0
                    }))
                    .max_w(px(380.0))
                    .text_center()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .line_height(px(20.0))
                    .text_color(rgb(if is_unsupported_content && tab.is_some() {
                        theme.text_muted
                    } else {
                        theme.text
                    }))
                    .child(message),
            )
            .child(
                div()
                    .mt(px(16.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .when_some(download_button, |row, button| row.child(button))
                    .child(close_button),
            )
            .into_any_element()
    }

    fn render_empty_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let badge_radius = if modern {
            self.tokens.radii.modern_scaled(14.0, 16.0)
        } else {
            self.tokens.radii.lg
        };
        let actions_ready =
            self.remote_actions_ready() && !matches!(self.load_state, IdeLoadState::Loading);
        let quick_open_shortcut = if cx.platform_info().is_mac() {
            "⌘P"
        } else {
            "Ctrl+P"
        };
        let folder_ready = actions_ready && !self.workspace.has_dirty_buffers();

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.0))
            .bg(self.ide_editor_content_bg(theme.bg))
            .child(
                div()
                    .size(px(52.0))
                    .rounded(px(badge_radius))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                    } else {
                        rgb(theme.bg_panel)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon(
                        "lucide/code-2.svg",
                        IDE_EMPTY_ICON_SIZE,
                        theme.text_secondary,
                    )),
            )
            .child(
                div()
                    .mt(px(14.0))
                    .text_size(px(14.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_heading))
                    .child(self.labels.no_open_files.clone()),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.labels.click_to_open.clone()),
            )
            .when(actions_ready, |container| {
                container.child(
                    div()
                        .mt(px(16.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(self.render_ide_empty_action_chip(
                            "ide-empty-quick-open",
                            "lucide/list-filter.svg",
                            self.labels.find_file_by_name.clone(),
                            Some(quick_open_shortcut),
                            cx.listener(|this, _, window, cx| {
                                this.open_quick_open(window, cx);
                                cx.stop_propagation();
                            }),
                        ))
                        .child(self.render_ide_empty_action_chip(
                            "ide-empty-search",
                            "lucide/search.svg",
                            self.labels.search.clone(),
                            None,
                            cx.listener(|this, _, window, cx| {
                                this.open_project_search(window, cx);
                                cx.stop_propagation();
                            }),
                        ))
                        .when(folder_ready, |row| {
                            row.child(self.render_ide_empty_action_chip(
                                "ide-empty-open-folder",
                                "lucide/folder-input.svg",
                                self.labels.open_folder.clone(),
                                None,
                                cx.listener(|this, _, _window, cx| {
                                    this.request_open_folder_picker(cx);
                                    cx.stop_propagation();
                                }),
                            ))
                        }),
                )
            })
            .into_any_element()
    }

    fn render_loading_file(&self) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(self.ide_editor_content_bg(self.tokens.ui.bg))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.spinner_icon("ide-editor-file-loading", 24.0, self.tokens.ui.text_muted))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .child(self.labels.loading_file.clone()),
            )
            .into_any_element()
    }
}
