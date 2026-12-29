// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

const QUICK_OPEN_RESULTS: usize = 80;

type QuickIndex = std::sync::Arc<std::sync::RwLock<oxideterm_ide_core::ProjectFileIndex>>;
struct QuickOpenState {
    matching: Option<Task<()>>,
    reusable: bool,
    input: Entity<TextEditorView>,
    input_version: u64,
    query: String,
    previous_focus: Option<FocusHandle>,
    index: QuickIndex,
    results: Vec<IdeLocation>,
    selected: Option<IdeLocation>,
    scroll: ScrollHandle,
    scan: Option<Task<()>>,
    finished: bool,
    partial: bool,
    error: Option<String>,
    _input_subscription: gpui::Subscription,
}

impl QuickOpenState {
    fn selected_index(&self) -> usize {
        self.selected
            .as_ref()
            .and_then(|selected| self.results.iter().position(|result| result == selected))
            .unwrap_or(0)
    }
}
impl IdeSurface {
    fn invalidate_quick_index(&mut self) {
        self.quick_index = None;
        if let Some(picker) = &mut self.quick_open {
            picker.reusable = false;
        }
    }
    fn refresh_quick_matches(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.quick_open else {
            return;
        };
        if picker.query.is_empty() {
            return;
        }
        let version = picker.input_version;
        let id = picker.input.entity_id();
        let index = picker.index.clone();
        let query = picker.query.clone();
        picker.matching = Some(cx.spawn(async move |weak, cx| {
            let hits = cx
                .background_executor()
                .spawn(async move { index.read().unwrap().matches(&query, QUICK_OPEN_RESULTS) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(picker) = &mut this.quick_open
                    && picker.input.entity_id() == id
                    && picker.input_version == version
                {
                    picker.results = hits;
                    cx.notify();
                }
            });
        }));
    }

    fn reset_quick_open(&mut self) {
        self.quick_index = None;
        self.quick_open = None;
        self.quick_open_focus = None;
    }

    fn open_quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_modal()
            || self.shell_return_requested()
            || !self.ensure_remote_actions_ready(cx)
        {
            return;
        }
        if let Some(picker) = &self.quick_open {
            window.focus(&picker.input.focus_handle(cx), cx);
            return;
        }
        let Some(root) = self.workspace.project_root().cloned() else {
            return;
        };
        if self.search.open {
            self.close_project_search(window, cx);
        }
        self.tree_context_menu = None;
        self.tab_context_menu = None;
        self.file_format_menu = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.desktop.agent_status_menu = None;
        }

        let input = TextEditorView::new_search_input(
            "",
            &self.tokens,
            self.labels.find_file_by_name.clone(),
            EditorContextMenuLabels {
                copy: self.labels.editor_copy.clone(),
                cut: self.labels.editor_cut.clone(),
                paste: self.labels.editor_paste.clone(),
                select_all: self.labels.editor_select_all.clone(),
            },
            cx,
        );
        let subscription = cx.observe(&input, |this, input, cx| {
            let version = input.read(cx).buffer().version();
            let Some(picker) = this.quick_open.as_mut() else {
                return;
            };
            if picker.input_version == version {
                return;
            }
            picker.input_version = version;
            picker.query = input.read(cx).buffer().text().trim().to_owned();
            picker.selected = None;
            picker.scroll.scroll_to_item(0);
            if picker.query.is_empty() {
                picker.results = this
                    .workspace
                    .tabs()
                    .iter()
                    .rev()
                    .map(|tab| tab.location.clone())
                    .take(QUICK_OPEN_RESULTS)
                    .collect();
            } else {
                picker.results.clear();
                let scan = picker.scan.is_none() && !picker.finished;
                this.refresh_quick_matches(cx);
                if scan {
                    this.start_quick_open_scan(cx);
                }
            }
            cx.notify();
        });
        let previous_focus = window.focused(cx);
        window.focus(&input.focus_handle(cx), cx);
        // Remote servers do not always supply change events. Bound reuse without a timer.
        let cached = self
            .quick_index
            .as_ref()
            .filter(|(dir, at, _)| dir == &root && at.elapsed() < Duration::from_secs(20))
            .map(|(_, _, i)| i.clone());
        self.quick_open = Some(QuickOpenState {
            matching: None,
            reusable: true,
            input_version: input.read(cx).buffer().version(),
            input,
            previous_focus,
            _input_subscription: subscription,
            query: String::new(),
            index: cached.clone().unwrap_or_else(|| {
                std::sync::Arc::new(std::sync::RwLock::new(
                    oxideterm_ide_core::ProjectFileIndex::new(root),
                ))
            }),
            results: self
                .workspace
                .tabs()
                .iter()
                .rev()
                .map(|tab| tab.location.clone())
                .take(QUICK_OPEN_RESULTS)
                .collect(),
            selected: None,
            scroll: ScrollHandle::new(),
            scan: None,
            finished: cached.is_some(),
            partial: false,
            error: None,
        });
        cx.notify();
    }

    fn start_quick_open_scan(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.quick_open.as_mut() else {
            return;
        };
        let index = picker.index.clone();
        let Some(root) = index.write().unwrap().next_directory() else {
            return;
        };
        let input_id = picker.input.entity_id();
        let jobs = self.file_jobs();
        let fs = self.fs.clone();
        let task = cx.spawn(async move |weak, cx| {
            let mut batch = vec![root.clone()];
            let mut last_paint = Instant::now();
            let mut first = true;
            while !batch.is_empty() {
                let Ok(requests) = weak.read_with(cx, |this, _| {
                    batch
                        .drain(..)
                        .map(|dir| {
                            let cached =
                                this.workspace.file_tree().children(&dir).map(<[_]>::to_vec);
                            (dir, cached)
                        })
                        .collect::<Vec<_>>()
                }) else {
                    break;
                };
                let pending = requests.into_iter().map(|(dir, cached)| {
                    let fs = fs.clone();
                    let jobs = &jobs;
                    async move {
                        let listing = if let Some(entries) = cached {
                            Ok(entries)
                        } else {
                            let path = dir.clone();
                            jobs.run(async move { fs.list_dir(&path).await }).await
                        };
                        (dir, listing)
                    }
                });
                let listings = futures::future::join_all(pending).await;
                let idx = index.clone();
                let origin = root.clone();
                let (next, partial, error) = cx
                    .background_executor()
                    .spawn(async move {
                        let mut index = idx.write().unwrap();
                        let mut partial = false;
                        let mut error = None;
                        for (dir, listing) in listings {
                            match listing {
                                Ok(entries) => index.add_entries(entries),
                                Err(e)
                                    if dir != origin
                                        && matches!(
                                            e.kind,
                                            IdeFileErrorKind::PermissionDenied
                                                | IdeFileErrorKind::NotFound
                                        ) =>
                                {
                                    partial = true
                                }
                                Err(e) => {
                                    error = Some(e.message);
                                    break;
                                }
                            }
                            if index.is_truncated() {
                                partial = true;
                            }
                        }
                        // Preserve BFS order and bound concurrent remote requests per picker.
                        let next = if error.is_some() {
                            Vec::new()
                        } else {
                            (0..4).map_while(|_| index.next_directory()).collect()
                        };
                        (next, partial, error)
                    })
                    .await;
                let finished = next.is_empty();
                if weak
                    .update(cx, |this, cx| {
                        let picker = this
                            .quick_open
                            .as_mut()
                            .filter(|p| p.input.entity_id() == input_id)?;
                        picker.partial |= partial;
                        picker.error = error;
                        picker.finished = finished;
                        if finished && picker.reusable && !picker.partial && picker.error.is_none()
                        {
                            this.quick_index = Some((root.clone(), Instant::now(), index.clone()));
                        }
                        if finished || last_paint.elapsed() >= Duration::from_millis(100) || first {
                            last_paint = Instant::now();
                            this.refresh_quick_matches(cx);
                            cx.notify();
                        }
                        Some(())
                    })
                    .ok()
                    .flatten()
                    .is_none()
                {
                    break;
                }
                first = false;
                batch = next;
            }
        });
        self.quick_open.as_mut().unwrap().scan = Some(task);
    }

    fn close_quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.quick_open.take() {
            window.focus(
                picker.previous_focus.as_ref().unwrap_or(&self.focus_handle),
                cx,
            );
            cx.notify();
        }
    }

    fn accept_quick_open(
        &mut self,
        location: IdeLocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quick_open.take();
        window.focus(&self.focus_handle, cx);
        self.quick_open_focus = self.open_remote_file(location, Some(FileOrigin::User), cx);
        self.focus_quick_open_result_if_ready(window, cx);
        cx.notify();
    }

    fn focus_quick_open_result_if_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.quick_open_focus else {
            return;
        };
        if self.workspace.active_tab() == Some(tab)
            && self.quick_open.is_none()
            && !self.has_modal()
            && self.focus_handle.is_focused(window)
        {
            if self.loading_file_tabs.contains(&tab) {
                return;
            }
            if let Some(editor) = self.active_editor().filter(|_| !self.is_markdown_preview()) {
                window.focus(&editor.focus_handle(cx), cx);
            }
        }
        self.quick_open_focus = None;
    }

    fn handle_quick_open_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if !matches!(
            key,
            "escape" | "enter" | "up" | "arrowup" | "down" | "arrowdown"
        ) {
            return;
        }
        let Some(picker) = self.quick_open.as_mut() else {
            return;
        };
        if picker.input.update(cx, |input, cx| {
            gpui::EntityInputHandler::marked_text_range(input, window, cx).is_some()
        }) {
            return;
        }
        let selected = picker.selected_index();
        match key {
            "escape" => self.close_quick_open(window, cx),
            "enter" => {
                if let Some(location) = picker.results.get(selected).cloned() {
                    self.accept_quick_open(location, window, cx);
                }
            }
            _ if !picker.results.is_empty() => {
                let index = if matches!(key, "up" | "arrowup") {
                    selected.saturating_sub(1)
                } else {
                    (selected + 1).min(picker.results.len() - 1)
                };
                picker.selected = Some(picker.results[index].clone());
                picker.scroll.scroll_to_item(index);
                cx.notify();
            }
            _ => {}
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn render_quick_open(&self, cx: &mut Context<Self>) -> AnyElement {
        let picker = self.quick_open.as_ref().unwrap();
        let tokens = &self.tokens;
        let selected = picker.selected_index();
        let mut list = {
            use oxideterm_gpui_ui::scroll::ScrollableElement;
            div()
                .min_h_0()
                .max_h(px(336.0))
                .overflow_y_scrollbar()
                .id("ide-quick-open-results")
                .track_scroll(&picker.scroll)
                .stop_scroll_propagation()
        };
        let root = self
            .workspace
            .project_root()
            .and_then(remote_path)
            .unwrap_or_default()
            .trim_end_matches('/');
        for (i, location) in picker.results.iter().enumerate() {
            let name = location.display_name();
            let path = remote_path(location).unwrap_or_default();
            let relative = path
                .strip_prefix(root)
                .and_then(|p| p.strip_prefix('/'))
                .unwrap_or(path);
            let parent = relative
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_owned());
            let location = location.clone();
            list = list.child(
                oxideterm_gpui_ui::command::command_item(
                    tokens,
                    i == selected,
                    file_icons::file_icon(&name).render(IDE_FILE_ICON_SIZE, tokens),
                )
                .id(("ide-quick-open-result", i))
                .debug_selector(move || format!("ide-quick-open-result-{i}"))
                .h(px(28.0))
                .min_w_0()
                .px_2()
                .py_0()
                .rounded(px(if tokens.is_modern_shell() {
                    tokens.radii.modern_row()
                } else {
                    tokens.radii.sm
                }))
                .hover({
                    let hover_bg = if tokens.is_modern_shell() {
                        oxideterm_gpui_ui::control_soft_hover_color(tokens)
                    } else {
                        rgb(tokens.ui.bg_hover)
                    };
                    move |el| el.bg(hover_bg)
                })
                .child(div().min_w_0().truncate().child(name))
                .when_some(parent, |el, parent| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(tokens.ui.text_muted))
                            .child(parent),
                    )
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.accept_quick_open(location.clone(), window, cx);
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        let status = if picker.query.is_empty() {
            None
        } else if let Some(error) = &picker.error {
            Some(error)
        } else if picker.scan.is_some() && !picker.finished {
            Some(&self.labels.searching)
        } else if picker.partial {
            Some(&self.labels.file_search_partial)
        } else if picker.results.is_empty() {
            Some(&self.labels.no_results)
        } else {
            None
        };
        let panel = oxideterm_gpui_ui::command_panel(
            tokens,
            oxideterm_gpui_ui::CommandPanelOptions::new()
                .width(560.0)
                .max_width_ratio(1.)
                .padding(oxideterm_gpui_ui::SurfacePadding::Compact),
        )
        .debug_selector(|| "ide-quick-open".into())
        .min_h_0()
        .max_h_full()
        .gap_1()
        .occlude()
        .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            this.handle_quick_open_key(event, window, cx)
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id("ide-quick-open-input")
                .debug_selector(|| "ide-quick-open-input".into())
                .aria_label(self.labels.find_file_by_name.clone())
                .h(px(32.0))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .rounded(px(if tokens.is_modern_shell() {
                    tokens.radii.modern_row()
                } else {
                    tokens.radii.sm
                }))
                .bg(if tokens.is_modern_shell() {
                    oxideterm_gpui_ui::control_soft_fill_color(tokens)
                } else {
                    rgb(tokens.ui.bg_sunken)
                })
                .border_1()
                .border_color(if tokens.is_modern_shell() {
                    oxideterm_gpui_ui::control_border_color(tokens)
                } else {
                    rgb(tokens.ui.accent)
                })
                .child(self.icon(
                    "lucide/search.svg",
                    IDE_FILE_ICON_SIZE,
                    tokens.ui.text_muted,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(picker.input.read(cx).line_height()))
                        .child(picker.input.clone()),
                ),
        )
        .when(!picker.results.is_empty(), |el| el.child(list))
        .when_some(status, |el, text| {
            el.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(text.clone()),
            )
        });
        popover_backdrop()
            .flex()
            .flex_col()
            .items_center()
            .justify_start()
            .px_2()
            .pt_2()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_quick_open(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(panel)
            .into_any_element()
    }
}
