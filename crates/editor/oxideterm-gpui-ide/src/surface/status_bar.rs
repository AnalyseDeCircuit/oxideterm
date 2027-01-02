impl IdeSurface {
    fn render_status_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let dirty_count = self
            .workspace
            .tabs()
            .iter()
            .filter(|tab| self.is_tab_dirty(tab.id, cx))
            .count();
        let active_path = self
            .workspace
            .active_tab()
            .and_then(|tab_id| self.workspace.buffer(tab_id))
            .map(|buffer| match &buffer.location {
                IdeLocation::Remote { path, .. } => path.clone(),
                IdeLocation::Local { path } => path.display().to_string(),
            })
            .unwrap_or_default();
        #[cfg(not(target_family = "wasm"))]
        let preview_status = self.active_file_preview_status();
        #[cfg(target_family = "wasm")]
        let preview_status: Option<(String, String)> = None;
        let (cursor_label, language_label) = if let Some((mime, size)) = preview_status {
            (Some(size), Some(mime))
        } else {
            self.active_editor()
                .map(|editor| {
                    let editor = editor.read(cx);
                    let position = editor
                        .buffer()
                        .offset_to_line_col(editor.cursor().selection().head)
                        .ok()
                        .map(|pos| {
                            format!(
                                "{} {}, {} {}",
                                self.labels.status_line,
                                pos.line + 1,
                                self.labels.status_column,
                                editor
                                    .buffer()
                                    .grapheme_column(editor.cursor().selection().head)
                                    .unwrap_or(pos.column)
                                    + 1
                            )
                        });
                    let language = editor
                        .language()
                        .map(|language| language.display_name().to_string())
                        .unwrap_or_else(|| self.labels.status_plain_text.clone());
                    (position, Some(language))
                })
                .unwrap_or((None, None))
        };

        let project = div().flex().items_center();
        #[cfg(not(target_family = "wasm"))]
        let project = project.child(self.render_agent_status_trigger(cx));
        #[cfg(not(target_family = "wasm"))]
        let project = project.child(oxideterm_gpui_ui::motion::inline_presence(
            &self.tokens,
            "ide-status-transfer-presence",
            self.desktop.transfer.is_some(),
            self.desktop.transfer.as_ref().map(|transfer| {
                div()
                    .pl_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(format!("{} {}%", transfer.label, transfer.percent))
                    .child(
                        div()
                            .id("ide-cancel-file-transfer")
                            .cursor_pointer()
                            .child(self.labels.cancel.clone())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_tree_transfer();
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }),
        ));
        let branch_label = self
            .git_branch
            .as_ref()
            .map(|branch| self.labels.status_git_branch.replace("{{branch}}", branch));
        let dirty_label = (dirty_count > 0).then(|| self.labels.status_unsaved_count(dirty_count));
        let modern = self.tokens.is_modern_shell();
        div()
            .flex_none()
            .h(px(oxideterm_gpui_ui::WORKSPACE_STATUS_BAR_HEIGHT))
            .px(px(if modern { 12.0 } else { 8.0 }))
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(
                    &self.tokens,
                    self.runtime_settings.background_active,
                )
            } else {
                oxideterm_gpui_ui::chrome_seam_color(
                    &self.tokens,
                    self.runtime_settings.background_active,
                )
            })
            .bg(if self.runtime_settings.background_active {
                rgba(0x00000000)
            } else if modern {
                rgb(self.tokens.ui.bg)
            } else {
                rgb(self.tokens.ui.bg_panel)
            })
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(
                project
                    .child(oxideterm_gpui_ui::motion::inline_presence(
                        &self.tokens,
                        "ide-status-git-branch-presence",
                        branch_label.is_some(),
                        branch_label.map(|label| {
                            div()
                                .pl_2()
                                .child(oxideterm_gpui_ui::motion::status_crossfade(
                                    &self.tokens,
                                    "ide-status-git-branch-text",
                                    label,
                                    |text| div().child(text.clone()).into_any_element(),
                                ))
                                .into_any_element()
                        }),
                    ))
                    .child(oxideterm_gpui_ui::motion::inline_presence(
                        &self.tokens,
                        "ide-status-dirty-count-presence",
                        dirty_label.is_some(),
                        dirty_label.map(|label| {
                            div()
                                .pl_2()
                                .child(oxideterm_gpui_ui::motion::status_crossfade(
                                    &self.tokens,
                                    "ide-status-dirty-count-text",
                                    label,
                                    |text| div().child(text.clone()).into_any_element(),
                                ))
                                .into_any_element()
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(div().truncate().child(active_path))
                    .when_some(cursor_label, |row, position| {
                        row.child(
                            div()
                                .flex_none()
                                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                .child(position),
                        )
                    })
                    .when_some(language_label, |row, language| {
                        row.child(div().flex_none().child(language))
                    })
                    .child(self.render_file_format_triggers(cx)),
            )
            .into_any_element()
    }

    fn render_status_menu_item(
        &self,
        icon: AnyElement,
        label: String,
        danger: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let text_color = if danger {
            self.tokens.ui.error
        } else {
            self.tokens.ui.text
        };
        div()
            .h(px(IDE_AGENT_MENU_ITEM_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .px_2()
            .gap_2()
            .cursor_pointer()
            .text_color(rgb(text_color))
            .hover(|style| style.bg(rgb(self.tokens.ui.bg_hover)))
            .child(icon)
            .child(div().flex_1().truncate().child(label))
            .on_mouse_down(MouseButton::Left, listener)
            .into_any_element()
    }
}
