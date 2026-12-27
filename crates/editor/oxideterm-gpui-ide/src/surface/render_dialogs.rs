impl IdeSurface {
    fn render_disconnected_overlay(&self) -> AnyElement {
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(rgba(IDE_OVERLAY_ALPHA))
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .text_color(rgb(self.tokens.ui.text))
            .child(self.icon("lucide/wifi-off.svg", 32.0, self.tokens.ui.error))
            .child(self.labels.disconnected_overlay.clone())
            .into_any_element()
    }

    fn render_dirty_close_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(request) = self.workspace.pending_close() else {
            return div().into_any_element();
        };
        let tokens = &self.tokens;
        let dialog = dialog_content(tokens)
            .child(
                dialog_header(tokens)
                    .child(dialog_title(tokens, self.labels.unsaved_changes.clone()))
                    .child(dialog_description(
                        tokens,
                        self.labels
                            .unsaved_changes_desc
                            .replace("{{fileName}}", &request.title),
                    )),
            )
            .child(
                dialog_footer(tokens)
                    .child(
                        button_with(
                            tokens,
                            self.labels.cancel.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.resolve_dirty_close(DirtyCloseDecision::Cancel, cx);
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            tokens,
                            self.labels.discard.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Destructive,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.resolve_dirty_close(DirtyCloseDecision::Discard, cx);
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            tokens,
                            self.labels.save.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Default,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.resolve_dirty_close(DirtyCloseDecision::Save, cx);
                            }),
                        ),
                    ),
            );
        self.render_modal_overlay(dialog)
    }

    fn render_conflict_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(conflict) = self.conflict_state.as_ref() else {
            return div().into_any_element();
        };
        let tokens = &self.tokens;
        let resolving = self.saving_tabs.contains(&conflict.tab_id);
        let dialog = dialog_content(tokens)
            .child(
                dialog_header(tokens)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.icon("lucide/alert-triangle.svg", 20.0, 0xeab308))
                            .child(dialog_title(tokens, self.labels.conflict_title.clone())),
                    )
                    .child(dialog_description(
                        tokens,
                        self.labels
                            .conflict_desc
                            .replace("{{fileName}}", &conflict.title),
                    )),
            )
            .child(
                modal_body(tokens)
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .child(self.render_conflict_time_row(
                        self.labels.your_version.clone(),
                        format_conflict_mtime(conflict.local_mtime),
                        false,
                    ))
                    .child(self.render_conflict_time_row(
                        self.labels.remote_version.clone(),
                        format_conflict_mtime(conflict.remote_mtime),
                        true,
                    ))
                    .when_some(conflict.error_message.clone(), |content, message| {
                        content.child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .rounded(px(tokens.radii.sm))
                                .bg(rgba((tokens.ui.error << 8) | 0x1a))
                                .text_color(rgb(tokens.ui.error))
                                .child(self.icon("lucide/circle-alert.svg", 16.0, tokens.ui.error))
                                .child(message),
                        )
                    }),
            )
            .child(
                dialog_footer(tokens)
                    .child(
                        button_with(
                            tokens,
                            self.labels.cancel.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: resolving,
                            },
                        )
                        .when(!resolving, |button| {
                            button.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.clear_conflict(cx);
                                }),
                            )
                        }),
                    )
                    .child(
                        button_with(
                            tokens,
                            self.labels.reload_remote.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: resolving,
                            },
                        )
                        .text_color(rgb(self.tokens.ui.info))
                        .when(!resolving, |button| {
                            button.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.reload_conflict(cx);
                                }),
                            )
                        }),
                    )
                    .child(
                        toolbar_button(
                            tokens,
                            self.labels.overwrite.clone(),
                            resolving.then(|| {
                                self.spinner_icon("ide-conflict-overwrite-spinner", 14.0, 0xffffff)
                            }),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Destructive,
                                    size: ButtonSize::Default,
                                    radius: ButtonRadius::Md,
                                    disabled: resolving,
                                },
                                loading: resolving,
                                ..ToolbarButtonOptions::default()
                            },
                        )
                        .when(!resolving, |button| {
                            button.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.overwrite_conflict(cx);
                                }),
                            )
                        }),
                    ),
            );
        self.render_modal_overlay(dialog)
    }

    fn render_conflict_time_row(&self, label: String, value: String, accent: bool) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .py_2()
            .rounded(px(self.tokens.radii.sm))
            .bg(rgba((self.tokens.ui.bg_hover << 8) | 0x80))
            .child(
                div()
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_family(SharedString::from("monospace"))
                    .text_color(rgb(if accent {
                        self.tokens.ui.accent
                    } else {
                        self.tokens.ui.text
                    }))
                    .child(value),
            )
            .into_any_element()
    }

    fn render_folder_switch_confirm_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        let dialog = dialog_content(tokens)
            .child(
                dialog_header(tokens)
                    .child(dialog_title(tokens, self.labels.unsaved_changes.clone()))
                    .child(dialog_description(
                        tokens,
                        self.labels.unsaved_changes_folder.clone(),
                    )),
            )
            .child(
                dialog_footer(tokens)
                    .child(
                        button_with(
                            tokens,
                            self.labels.cancel.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.folder_switch_confirm_open = false;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            tokens,
                            self.labels.discard.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Destructive,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.folder_switch_confirm_open = false;
                                let Some(node_id) = this.node_id.clone() else {
                                    cx.notify();
                                    return;
                                };
                                let initial_path =
                                    this.root_path.clone().unwrap_or_else(|| "/".to_string());
                                this.open_remote_folder_picker_for_node(node_id, initial_path, cx);
                            }),
                        ),
                    ),
            );

        self.render_modal_overlay(dialog)
    }

    fn render_tree_name_input_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(input) = self.tree_name_input.as_ref() else {
            return div().into_any_element();
        };
        let tokens = &self.tokens;
        let (title, placeholder, confirm_label) = match input.kind {
            TreeNameInputKind::NewFile => (
                self.labels.context_new_file.clone(),
                self.labels.new_file_placeholder.clone(),
                self.labels.context_new_file.clone(),
            ),
            TreeNameInputKind::NewFolder => (
                self.labels.context_new_folder.clone(),
                self.labels.new_folder_placeholder.clone(),
                self.labels.context_new_folder.clone(),
            ),
            TreeNameInputKind::Rename => (
                self.labels.context_rename.clone(),
                String::new(),
                self.labels.context_rename.clone(),
            ),
        };
        let can_submit = !input.submitting
            && !input.value.trim().is_empty()
            && validate_file_name(input.value.trim()).is_none();
        let dialog = dialog_content(tokens)
            .child(dialog_header(tokens).child(dialog_title(tokens, title)))
            .child(
                modal_body(tokens)
                    .child(IdeSurfaceInputElement::new(
                        text_input_control(
                            tokens,
                            TextInputView {
                                value: &input.value,
                                placeholder,
                                focused: true,
                                caret_visible: true,
                                secret: false,
                                selected_all: false,
                                selected_range: input.selection_range.clone(),
                                marked_text: input
                                    .marked_text
                                    .as_ref()
                                    .map(|marked| marked.text.as_str()),
                            },
                        )
                        .w_full()
                        .opacity(if input.submitting { 0.5 } else { 1.0 })
                        .border_color(rgb(if input.error.is_some() {
                            tokens.ui.error
                        } else {
                            tokens.ui.accent
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, window, cx| {
                                window.focus(&this.modal_focus_handle, cx);
                                cx.stop_propagation();
                            }),
                        ),
                        cx.entity(),
                        self.modal_focus_handle.clone(),
                    ))
                    .when_some(input.error.clone(), |this, error| {
                        this.child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(tokens.ui.error))
                                .child(self.labels.tree_name_validation_message(&error)),
                        )
                    }),
            )
            .child(
                dialog_footer(tokens)
                    .child(
                        button_with(
                            tokens,
                            self.labels.cancel.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: input.submitting,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.cancel_tree_name_input(cx);
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            tokens,
                            confirm_label,
                            ButtonOptions {
                                variant: ButtonVariant::Default,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: !can_submit,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.submit_tree_name_input(cx);
                            }),
                        ),
                    ),
            );

        self.render_modal_overlay(dialog)
    }

    fn render_project_search_panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        let viewport = window.viewport_size();
        let margin = 12.0;
        let top = 48.0;
        let available_width = (f32::from(viewport.width) - margin * 2.0).max(240.0);
        let panel_width = 420.0_f32.min(available_width);
        let left = (self.tree_width + margin)
            .min((f32::from(viewport.width) - panel_width - margin).max(margin));
        let max_height = (f32::from(viewport.height) - top - margin).clamp(200.0, 560.0);
        let results_max_height = (max_height - 104.0).max(100.0);
        let result_count = self
            .search
            .results
            .iter()
            .map(|group| group.matches.len())
            .sum::<usize>();
        let modern = tokens.is_modern_shell();
        let panel_radius = if modern {
            tokens.radii.modern_palette()
        } else {
            tokens.radii.md
        };
        let panel_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
        } else {
            rgb(tokens.ui.border)
        };
        let header_divider = if modern {
            oxideterm_gpui_ui::surface::hairline_divider_color(&tokens, false)
        } else {
            rgb(tokens.ui.border)
        };
        let panel = div()
            .debug_selector(|| "ide-project-search-panel".into())
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(panel_width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(panel_radius))
            .when(modern, |panel| panel.clip_rounded())
            .border_1()
            .border_color(panel_border)
            .bg(rgb(if modern {
                tokens.ui.bg_elevated
            } else {
                tokens.ui.bg
            }))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
            .occlude()
            .child(
                div()
                    .h(px(42.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(header_divider)
                    .child(self.icon("lucide/search.svg", 15.0, tokens.ui.text_muted))
                    .child(IdeSurfaceInputElement::new(
                        text_input_control(
                            tokens,
                            TextInputView {
                                value: &self.search.query,
                                placeholder: self.labels.search_placeholder.clone(),
                                focused: true,
                                caret_visible: true,
                                secret: false,
                                selected_all: false,
                                selected_range: self.search.selection_range.clone(),
                                marked_text: self
                                    .search
                                    .marked_text
                                    .as_ref()
                                    .map(|marked| marked.text.as_str()),
                            },
                        )
                        .flex_1()
                        .min_w_0()
                        .h(px(28.0))
                        .rounded(px(if modern {
                            tokens.radii.modern_row()
                        } else {
                            tokens.radii.sm
                        }))
                        .bg(if modern {
                            oxideterm_gpui_ui::control_soft_fill_color(tokens)
                        } else {
                            rgb(tokens.ui.bg_sunken)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, window, cx| {
                                window.focus(&this.focus_handle, cx);
                                cx.stop_propagation();
                            }),
                        ),
                        cx.entity(),
                        self.focus_handle.clone(),
                    ))
                    .child({
                        let close_hover = if modern {
                            oxideterm_gpui_ui::control_soft_hover_color(tokens)
                        } else {
                            rgb(tokens.ui.bg_hover)
                        };
                        div()
                            .size(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .rounded(px(if modern {
                                tokens.radii.modern_row()
                            } else {
                                tokens.radii.sm
                            }))
                            .hover(move |style| style.bg(close_hover))
                            .child(self.icon("lucide/x.svg", 14.0, tokens.ui.text_muted))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, window, cx| {
                                    this.close_project_search(window, cx);
                                }),
                            )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(if self.search.searching {
                        self.labels.searching.clone()
                    } else if self.search.query.trim().is_empty() {
                        self.labels.search_hint.clone()
                    } else {
                        self.labels
                            .search_results_count
                            .replace("{{count}}", &result_count.to_string())
                            .replace("{{files}}", &self.search.results.len().to_string())
                    }),
            )
            .when_some(self.search.error.clone(), |panel, error| {
                panel.child(
                    div()
                        .mx_3()
                        .mb_2()
                        .rounded(px(tokens.radii.sm))
                        .bg(rgba((tokens.ui.error << 8) | 0x1a))
                        .px_2()
                        .py_1()
                        .text_color(rgb(tokens.ui.error))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(error),
                )
            })
            .when(self.search.truncated, |panel| {
                panel.child(
                    div()
                        .mx_3()
                        .mb_2()
                        .text_color(rgb(tokens.ui.warning))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(self.labels.search_truncated.clone()),
                )
            })
            .child(self.render_project_search_results(results_max_height, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        popover_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    this.close_project_search(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(panel)
            .into_any_element()
    }

    fn render_project_search_results(&self, max_height: f32, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        let mut list = {
            use oxideterm_gpui_ui::scroll::ScrollableElement;
            div()
                .w_full()
                .max_h(px(max_height))
                .px_2()
                .pb_2()
                .flex()
                .flex_col()
                .gap_1()
                .overflow_y_scrollbar()
                .id("ide-project-search-results")
                .stop_scroll_propagation()
        };

        if self.search.results.is_empty() {
            return list
                .child(
                    div()
                        .px_2()
                        .py_3()
                        .text_color(rgb(tokens.ui.text_muted))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(if self.search.query.trim().is_empty() {
                            self.labels.search_hint.clone()
                        } else if self.search.searching {
                            self.labels.searching.clone()
                        } else {
                            self.labels.no_results.clone()
                        }),
                )
                .into_any_element();
        }

        for group in &self.search.results {
            let expanded = self.search.expanded_paths.contains(&group.path);
            let path = SharedString::from(group.path.clone());
            list = list.child(
                div()
                    .id(path.clone())
                    .debug_selector(|| format!("ide-search-file-{path}"))
                    .role(gpui::Role::Button)
                    .aria_label(path.clone())
                    .aria_expanded(expanded)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .rounded(px(tokens.radii.sm))
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(tokens.ui.bg_hover)))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.ui.text))
                    .child(tree_chevron_icon(
                        tokens,
                        "ide-search-chevron",
                        12.0,
                        tokens.ui.text_secondary,
                        expanded,
                    ))
                    .child(div().min_w_0().child(path.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.search.expanded_paths.remove(path.as_ref()) {
                            this.search.expanded_paths.insert(path.to_string());
                        }
                        cx.notify();
                    })),
            );
            if !expanded {
                continue;
            }
            for hit in &group.matches {
                let hit_for_click = hit.clone();
                list = list.child(
                    div()
                        .debug_selector(|| {
                            format!("ide-search-match-{}-{}-{}", hit.path, hit.line, hit.column)
                        })
                        .rounded(px(tokens.radii.sm))
                        .ml_4()
                        .px_2()
                        .py_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(tokens.ui.bg_hover)))
                        .child(
                            div()
                                .text_color(rgb(tokens.ui.text_muted))
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .child(format!("{}:{}", hit.line, hit.column)),
                        )
                        .child(
                            div()
                                .text_color(rgb(tokens.ui.text))
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .child({
                                    let ranges = project_search_match_ranges(
                                        &hit.preview,
                                        self.search.query.trim(),
                                    );
                                    if ranges.is_empty() {
                                        div().child(hit.preview.clone()).into_any_element()
                                    } else {
                                        let highlight = gpui::HighlightStyle {
                                            color: Some(rgb(tokens.ui.accent).into()),
                                            background_color: Some(
                                                rgba((tokens.ui.accent << 8) | 0x26).into(),
                                            ),
                                            font_weight: Some(FontWeight::SEMIBOLD),
                                            ..Default::default()
                                        };
                                        gpui::StyledText::new(hit.preview.clone())
                                            .with_highlights(
                                                ranges.into_iter().map(|range| (range, highlight)),
                                            )
                                            .into_any_element()
                                    }
                                }),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.open_search_match(hit_for_click.clone(), cx);
                            }),
                        ),
                );
            }
        }

        list.into_any_element()
    }

    fn render_delete_confirm_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(confirm) = self.delete_confirm.as_ref() else {
            return div().into_any_element();
        };
        let tokens = &self.tokens;
        let theme = tokens.ui;
        let can_delete = confirm.unsaved_tab_count == 0 && !confirm.deleting;
        let affected = confirm.affected_tab_count;
        let unsaved = confirm.unsaved_tab_count;

        let mut target_list = {
            use oxideterm_gpui_ui::scroll::ScrollableElement;
            div()
                .w_full()
                .max_h(px(140.0))
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(rgba((theme.border << 8) | 0x66))
                .bg(rgba((theme.bg_hover << 8) | 0x66))
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .overflow_y_scrollbar()
                .id("ide-delete-targets")
                .stop_scroll_propagation()
        };

        if !confirm.entries.is_empty() {
            for entry in &confirm.entries {
                let is_dir = entry.kind == FileKind::Directory;
                let (icon_path, icon_color) = if is_dir {
                    ("lucide/folder.svg", theme.warning)
                } else {
                    ("lucide/file.svg", theme.text_muted)
                };
                target_list = target_list.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .child(self.icon(icon_path, 14.0, icon_color)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_family(SharedString::from("monospace"))
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text))
                                .child(entry.name.clone()),
                        ),
                );
            }
        } else {
            for line in confirm.name.lines() {
                target_list = target_list.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(SharedString::from("monospace"))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text))
                        .child(line.to_string()),
                );
            }
        }

        let mut body = modal_body(tokens).child(target_list);
        if confirm.is_directory {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((theme.warning << 8) | 0x33))
                    .bg(rgba((theme.warning << 8) | 0x14))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.warning))
                    .child(div().flex_none().mt(px(1.0)).child(self.icon(
                        "lucide/alert-triangle.svg",
                        14.0,
                        theme.warning,
                    )))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(self.labels.delete_folder_warning.clone()),
                    ),
            );
        }
        if affected > 0 && unsaved == 0 {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | 0x55))
                    .bg(rgba((theme.bg_panel << 8) | 0x40))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(div().flex_none().child(self.icon(
                        "lucide/info.svg",
                        14.0,
                        theme.text_muted,
                    )))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(self.labels.delete_will_close_tabs(affected)),
                    ),
            );
        }
        if unsaved > 0 {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((theme.error << 8) | 0x40))
                    .bg(rgba((theme.error << 8) | 0x18))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.error))
                    .child(div().flex_none().mt(px(1.0)).child(self.icon(
                        "lucide/circle-alert.svg",
                        14.0,
                        theme.error,
                    )))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(self.labels.delete_has_unsaved(unsaved)),
                    ),
            );
        }

        let dialog = dialog_content(tokens)
            .w(px(420.0))
            .child(
                dialog_header(tokens).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .size(px(28.0))
                                .flex_none()
                                .rounded(px(tokens.radii.md))
                                .border_1()
                                .border_color(rgba((theme.error << 8) | 0x38))
                                .bg(rgba((theme.error << 8) | 0x1a))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(self.icon("lucide/trash-2.svg", 14.0, theme.error)),
                        )
                        .child(dialog_title(
                            tokens,
                            self.labels.delete_confirm_title.clone(),
                        )),
                ),
            )
            .child(body)
            .child(
                dialog_footer(tokens)
                    .child(
                        button_with(
                            tokens,
                            self.labels.cancel.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: confirm.deleting,
                            },
                        )
                        .when(!confirm.deleting, |button| {
                            button.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.cancel_delete_tree_item(cx);
                                }),
                            )
                        }),
                    )
                    .child(
                        toolbar_button(
                            tokens,
                            if confirm.deleting {
                                self.labels.delete_deleting.clone()
                            } else {
                                self.labels.delete_confirm.clone()
                            },
                            confirm.deleting.then(|| {
                                self.spinner_icon("ide-delete-confirm-spinner", 14.0, 0xffffff)
                            }),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Destructive,
                                    size: ButtonSize::Default,
                                    radius: ButtonRadius::Md,
                                    disabled: !can_delete,
                                },
                                loading: confirm.deleting,
                                ..ToolbarButtonOptions::default()
                            },
                        )
                        .when(can_delete, |button| {
                            button.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.confirm_delete_tree_item(cx);
                                }),
                            )
                        }),
                    ),
            );

        self.render_modal_overlay(dialog)
    }

    fn render_folder_picker_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        let current_path = self.folder_picker.current_path.clone();
        let selected_path = self.selected_folder_picker_path();
        let home_disabled = current_path == "/" || self.folder_picker.loading;
        let up_disabled = current_path == "/" || self.folder_picker.loading;
        let dialog = dialog_content(tokens)
            .w(px(IDE_FOLDER_DIALOG_WIDTH))
            .child(
                dialog_header(tokens)
                    .child(dialog_title(tokens, self.labels.select_folder.clone()))
                    .child(dialog_description(
                        tokens,
                        self.labels.select_folder_desc.clone(),
                    )),
            )
            .child(
                div()
                    .px(px(IDE_FOLDER_DIALOG_BODY_PADDING_X))
                    .py(px(IDE_FOLDER_DIALOG_BODY_GAP))
                    .flex()
                    .flex_col()
                    .gap(px(IDE_FOLDER_DIALOG_BODY_GAP))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.render_folder_path_input(cx))
                            .child(
                                button_with(
                                    tokens,
                                    self.labels.go.clone(),
                                    ButtonOptions {
                                        variant: ButtonVariant::Outline,
                                        size: ButtonSize::Sm,
                                        radius: ButtonRadius::Md,
                                        disabled: self.folder_picker.loading,
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.submit_folder_picker_path(cx);
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child({
                                let modern = tokens.is_modern_shell();
                                let hover_bg = if modern {
                                    oxideterm_gpui_ui::control_soft_hover_color(tokens)
                                } else {
                                    rgba((tokens.ui.bg_hover << 8) | IDE_HOVER_ALPHA)
                                };
                                div()
                                    .h(px(tokens.metrics.ui_button_sm_height))
                                    .w(px(tokens.metrics.ui_button_sm_height))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(tokens.radii.md))
                                    .border_1()
                                    .border_color(if modern {
                                        oxideterm_gpui_ui::control_border_color(tokens)
                                    } else {
                                        rgb(tokens.ui.border)
                                    })
                                    .when(modern, |btn| {
                                        btn.bg(oxideterm_gpui_ui::control_soft_fill_color(tokens))
                                    })
                                    .opacity(if home_disabled { 0.5 } else { 1.0 })
                                    .cursor_pointer()
                                    .hover(move |style| {
                                        if home_disabled {
                                            style
                                        } else {
                                            style.bg(hover_bg)
                                        }
                                    })
                                    .child(self.icon(
                                        "lucide/home.svg",
                                        IDE_FOLDER_DIALOG_ICON_SIZE,
                                        tokens.ui.text,
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _event, _window, cx| {
                                            if !home_disabled {
                                                this.go_folder_picker_home(cx);
                                            }
                                            cx.stop_propagation();
                                        }),
                                    )
                            })
                            .child(
                                button_with(
                                    tokens,
                                    self.labels.go_to_parent.clone(),
                                    ButtonOptions {
                                        variant: ButtonVariant::Outline,
                                        size: ButtonSize::Sm,
                                        radius: ButtonRadius::Md,
                                        disabled: up_disabled,
                                    },
                                )
                                .child(self.icon(
                                    "lucide/arrow-up.svg",
                                    IDE_FOLDER_DIALOG_ICON_SIZE,
                                    tokens.ui.text,
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.go_folder_picker_parent(cx);
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    )
                    .child(self.render_folder_picker_list(cx))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(tokens.ui.text_muted))
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(format!("{}: ", self.labels.selected_path))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .px_1()
                                    .rounded(px(tokens.radii.xs))
                                    .font_family(SharedString::from(
                                        tokens.metrics.markdown_code_font_family,
                                    ))
                                    .bg(rgb(tokens.ui.bg_panel))
                                    .text_color(rgb(tokens.ui.text))
                                    .child(selected_path),
                            ),
                    ),
            )
            .child(
                dialog_footer(tokens)
                    .child(
                        button_with(
                            tokens,
                            self.labels.cancel.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.close_folder_picker(cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            tokens,
                            self.labels.open_folder.clone(),
                            ButtonOptions {
                                variant: ButtonVariant::Default,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: self.folder_picker.loading,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.confirm_folder_picker(cx);
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );

        self.render_modal_overlay(dialog)
    }

    fn render_folder_path_input(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        let surface = cx.entity();
        div()
            .flex_1()
            .min_w_0()
            .child(text_input_anchor_probe(
                IDE_FOLDER_PATH_INPUT_ANCHOR_ID,
                IdeSurfaceInputElement::new(
                    text_input_control(
                        tokens,
                        TextInputView {
                            value: &self.folder_picker.path_input,
                            placeholder: "/".to_string(),
                            focused: self.folder_picker.path_input_focused,
                            caret_visible: true,
                            secret: false,
                            selected_all: false,
                            selected_range: self.folder_picker.path_selection_range.clone(),
                            marked_text: self
                                .folder_picker
                                .path_marked_text
                                .as_ref()
                                .map(|marked| marked.text.as_str()),
                        },
                    )
                    .flex_1()
                    .min_w_0()
                    .h(px(tokens.metrics.form_input_height))
                    .bg(rgb(tokens.ui.bg_sunken))
                    .font_family(SharedString::from(tokens.metrics.markdown_code_font_family))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.modal_focus_handle, cx);
                            this.begin_folder_picker_path_selection(event, window, cx);
                            cx.stop_propagation();
                        }),
                    ),
                    cx.entity(),
                    self.modal_focus_handle.clone(),
                )
                .into_any_element(),
                move |anchor, _window, cx| {
                    let _ = surface.update(cx, |this, cx| {
                        this.update_folder_picker_path_anchor(anchor, cx);
                    });
                },
            ))
            .into_any_element()
    }

    fn render_folder_picker_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = &self.tokens;
        let mut list = {
            use oxideterm_gpui_ui::scroll::ScrollableElement;
            div()
                .h(px(IDE_FOLDER_DIALOG_LIST_HEIGHT))
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(rgb(tokens.ui.border))
                .overflow_y_scrollbar()
                .id("ide-folder-picker-list")
                .stop_scroll_propagation()
        };

        if self.folder_picker.loading {
            return list
                .flex()
                .items_center()
                .justify_center()
                .child(self.spinner_icon("ide-folder-picker-loading", 24.0, tokens.ui.text_muted))
                .into_any_element();
        }

        if let Some(error) = self.folder_picker.error.clone() {
            return list
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .child(self.icon("lucide/alert-circle.svg", 24.0, tokens.ui.error))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .text_color(rgb(tokens.ui.error))
                        .text_align(gpui::TextAlign::Center)
                        .child(error),
                )
                .child(
                    button_with(
                        tokens,
                        self.labels.retry.clone(),
                        ButtonOptions {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            radius: ButtonRadius::Md,
                            disabled: false,
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.load_folder_picker_current(cx);
                            cx.stop_propagation();
                        }),
                    ),
                )
                .into_any_element();
        }

        if self.folder_picker.folders.is_empty() {
            return list
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(tokens.metrics.ui_text_sm))
                .text_color(rgb(tokens.ui.text_muted))
                .child(self.labels.no_subfolders.clone())
                .into_any_element();
        }

        let mut rows = div()
            .p(px(IDE_FOLDER_DIALOG_LIST_PADDING))
            .flex()
            .flex_col();
        for folder in self.folder_picker.folders.iter().cloned() {
            let selected = self.folder_picker.selected_folder.as_ref() == Some(&folder.name);
            let folder_name = folder.name.clone();
            // Tauri `IdeRemoteFolderDialog.tsx` renders `folders.map(...)`
            // directly inside the fixed-height scroller. The picker list is
            // small and variable-height, so native keeps the same direct rows;
            // uniform_list needs stricter row sizing and made loaded folders
            // look like an empty panel.
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(IDE_FOLDER_DIALOG_ROW_PADDING_X))
                    .py(px(IDE_FOLDER_DIALOG_ROW_PADDING_Y))
                    .rounded(px(tokens.radii.sm))
                    .cursor_pointer()
                    .bg(if selected {
                        rgba((tokens.ui.accent << 8) | IDE_FOLDER_DIALOG_SELECTED_ALPHA)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|style| style.bg(rgba((tokens.ui.bg_hover << 8) | IDE_HOVER_ALPHA)))
                    .text_color(if selected {
                        rgb(tokens.ui.accent)
                    } else {
                        rgb(tokens.ui.text)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener({
                            let folder_name = folder_name.clone();
                            move |this, event: &MouseDownEvent, _window, cx| {
                                if event.click_count >= 2 {
                                    this.enter_folder_picker_folder(&folder_name, cx);
                                } else if this.folder_picker.selected_folder.as_ref()
                                    == Some(&folder_name)
                                {
                                    this.folder_picker.selected_folder = None;
                                    cx.notify();
                                } else {
                                    this.folder_picker.selected_folder = Some(folder_name.clone());
                                    cx.notify();
                                }
                                cx.stop_propagation();
                            }
                        }),
                    )
                    .child(if selected {
                        self.icon(
                            "lucide/folder-open.svg",
                            IDE_FOLDER_DIALOG_ICON_SIZE,
                            tokens.ui.accent,
                        )
                    } else {
                        self.icon(
                            "lucide/folder.svg",
                            IDE_FOLDER_DIALOG_ICON_SIZE,
                            tokens.ui.text_secondary,
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(folder.name.clone()),
                    )
                    .child(self.icon(
                        "lucide/chevron-right.svg",
                        IDE_FOLDER_DIALOG_ICON_SIZE,
                        tokens.ui.text_muted,
                    )),
            );
        }
        list = list.child(rows);
        list.into_any_element()
    }
}

fn project_search_match_ranges(haystack: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
    if haystack.is_empty() || needle.is_empty() {
        return Vec::new();
    }
    let needle_lower = needle.to_lowercase();
    if needle_lower.is_empty() {
        return Vec::new();
    }
    // Map each lowercased byte back to its originating UTF-8 span in `haystack`
    // so case-folding characters that change byte length cannot misalign ranges.
    let mut folded = String::with_capacity(haystack.len());
    let mut byte_map: Vec<(usize, usize)> = Vec::with_capacity(haystack.len());
    for (orig_start, ch) in haystack.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            let len = lower_ch.len_utf8();
            folded.push(lower_ch);
            for _ in 0..len {
                byte_map.push((orig_start, orig_end));
            }
        }
    }
    let mut ranges = Vec::new();
    let mut offset = 0;
    while let Some(pos) = folded[offset..].find(&needle_lower) {
        let match_start = offset + pos;
        let match_end = match_start + needle_lower.len();
        if let (Some(&(orig_start, _)), Some(&(_, orig_end))) =
            (byte_map.get(match_start), byte_map.get(match_end - 1))
        {
            ranges.push(orig_start..orig_end);
        }
        offset = match_end;
    }
    ranges
}
