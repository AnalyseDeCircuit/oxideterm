use super::*;
use oxideterm_gpui_ui::{
    menu::{MenuItemKind, menu_content, menu_item},
    modal::popover_backdrop,
};

#[derive(Clone)]
pub(super) enum KnowledgeAction {
    Select(String),
    Import,
    CreateNotebook,
    RenameNotebook,
    RenameNote,
    RenameDocument(oxideterm_ai::RagDocumentResponse),
    CopyNote(String),
    CutNote(String),
    PasteNote,
    DeleteNote(String, String),
    DeleteNotebook,
    Move,
    MoveTo(String),
    Embeddings,
    Reindex,
    Settings,
}

#[derive(Clone)]
enum MenuKind {
    Notebooks,
    Actions,
    Move,
    Note(oxideterm_ai::RagDocumentResponse),
}

pub(super) struct KnowledgeMenu {
    window_id: gpui::WindowId,
    position: gpui::Point<Pixels>,
    kind: MenuKind,
    selected: usize,
    scroll: gpui::UniformListScrollHandle,
    pub(super) focus: FocusHandle,
}

pub struct KnowledgeRename {
    notebook: bool,
    id: String,
    version: u64,
    pub name: String,
    pub window_id: gpui::WindowId,
    error: Option<String>,
}

impl KnowledgeWorkspaceView {
    pub fn handle_knowledge_input_key(
        &mut self,
        target: KnowledgeInput,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match target {
            KnowledgeInput::Rename => {
                if self.state.read(cx).metadata_task.is_none() {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            self.state.update(cx, |state, _| state.rename = None);
                            (self.bindings.input)(KnowledgeInputRequest::Clear, window, cx);
                            window.focus(&self.focus_handle, cx);
                            cx.notify();
                        }
                        "enter" => {
                            let name = self
                                .state
                                .read(cx)
                                .rename
                                .as_ref()
                                .map(|rename| rename.name.clone());
                            self.save_knowledge_metadata(name, None, cx);
                        }
                        _ => {}
                    }
                }
                true
            }
            KnowledgeInput::Search => {
                if event.keystroke.key == "escape" {
                    (self.bindings.input)(KnowledgeInputRequest::Clear, window, cx);
                    cx.notify();
                }
                true
            }
        }
    }

    fn toggle_knowledge_navigation(&mut self, narrow: bool, cx: &mut Context<Self>) {
        let closing = self.state.update(cx, |state, _| {
            state.navigator_motion_task = None;
            if narrow {
                state.mobile_navigator_open = !state.mobile_navigator_open;
            } else {
                state.navigator_hidden = !state.navigator_hidden;
            }
            state.menu = None;
            let closing = if narrow {
                !state.mobile_navigator_open
            } else {
                state.navigator_hidden
            };
            state.navigator_closing = closing && self.tokens.motion.enabled;
            state.navigator_closing
        });
        if closing {
            let delay = oxideterm_gpui_ui::motion::duration(
                &self.tokens,
                oxideterm_gpui_ui::motion::MotionDuration::Control,
            );
            let task = cx.spawn(async move |workspace, cx| {
                cx.background_executor().timer(delay).await;
                let _ = workspace.update(cx, |workspace, cx| {
                    workspace.state.update(cx, |state, _| {
                        state.navigator_closing = false;
                        state.navigator_motion_task = None;
                    });
                    cx.notify();
                });
            });
            self.state
                .update(cx, |state, _| state.navigator_motion_task = Some(task));
        }
    }

    pub fn queue_knowledge_search(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |s, _| s.cancel_search());
        let task = cx.spawn(async move |workspace, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = workspace.update(cx, |workspace, cx| workspace.filter_navigator(cx));
        });
        self.state
            .update(cx, |state, _| state.search_task = Some(task));
    }

    pub(super) fn knowledge_workspace_header(
        &self,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.state.read(cx);
        let navigator_visible = if narrow {
            state.mobile_navigator_open || (state.editor.is_none() && !state.loading)
        } else {
            !state.navigator_hidden
        };
        let action_inset =
            (KNOWLEDGE_NAVIGATOR_ACTION_SIZE - KNOWLEDGE_NAVIGATOR_ACTION_ICON_SIZE) / 2.0;
        let modern = self.tokens.is_modern_shell();
        div()
            .h(px(self.tokens.metrics.ui_button_lg_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.two - action_inset))
            .pl(px(self.tokens.spacing.two - action_inset))
            .pr(px(self.tokens.spacing.two))
            .border_b_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, self.has_background)
            } else {
                rgb(self.tokens.ui.border)
            })
            .bg(if self.has_background {
                oxideterm_gpui_ui::color_for_background(
                    if modern {
                        self.tokens.ui.bg
                    } else {
                        self.tokens.ui.bg_panel
                    },
                    true,
                    oxideterm_gpui_ui::theme_glass_card_background_alpha(&self.tokens),
                )
            } else if modern {
                rgb(self.tokens.ui.bg)
            } else {
                rgb(self.tokens.ui.bg_secondary)
            })
            .child(self.knowledge_navigator_action(
                "notes-toggle-navigation",
                if navigator_visible {
                    LucideIcon::PanelLeftClose
                } else {
                    LucideIcon::PanelLeft
                },
                self.i18n.t(if navigator_visible {
                    "sidebar.actions.collapse"
                } else {
                    "sidebar.actions.expand"
                }),
                false,
                false,
                move |this, _, _, cx| {
                    this.toggle_knowledge_navigation(narrow, cx);
                    cx.stop_propagation();
                    cx.notify();
                },
                cx,
            ))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(self.i18n.t("settings_view.knowledge.notes_title")),
            )
            .into_any_element()
    }

    pub fn open_knowledge_note_menu(
        &mut self,
        note: oxideterm_ai::RagDocumentResponse,
        position: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_knowledge_menu(MenuKind::Note(note), position, window, cx);
    }

    pub(super) fn open_knowledge_list_menu(
        &mut self,
        position: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_knowledge_menu(MenuKind::Actions, position, window, cx);
    }

    fn open_knowledge_menu(
        &mut self,
        kind: MenuKind,
        position: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.state.update(cx, |state, _| {
            state.menu = Some(KnowledgeMenu {
                kind,
                position,
                selected: 0,
                scroll: gpui::UniformListScrollHandle::new(),
                focus,
                window_id: window.window_handle().window_id(),
            });
        });
        cx.notify();
    }

    pub(super) fn knowledge_navigator_toolbar(
        &self,
        collection: Option<&oxideterm_ai::RagCollectionResponse>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = collection.map(|item| item.name.clone()).unwrap_or_default();
        let mut options = ToolbarButtonOptions::compact_text(
            ButtonVariant::Ghost,
            ButtonRadius::Sm,
            28.0,
            8.0,
            self.tokens.metrics.ui_text_sm,
        );
        options.show_label = false;
        options.icon_gap = Some(self.tokens.spacing.two);
        div()
            .h(px(self.tokens.metrics.ui_button_lg_height))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .px(px(self.tokens.spacing.two))
            .gap(px(self.tokens.spacing.one))
            .border_b_1()
            .border_color(rgb(self.tokens.ui.border))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(self.tokens.spacing.two))
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(
                        svg()
                            .path(LucideIcon::BookOpen.path())
                            .size(px(KNOWLEDGE_NAVIGATOR_ACTION_ICON_SIZE))
                            .flex_none()
                            .text_color(rgb(self.tokens.ui.text_muted)),
                    )
                    .child(self.i18n.t("settings_view.knowledge.notebooks")),
            )
            .child(
                oxideterm_gpui_ui::toolbar_button(&self.tokens, String::new(), None, options)
                    .id("notes-notebooks")
                    .flex_1()
                    .min_w_0()
                    .border_0()
                    .justify_start()
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(
                        svg()
                            .path(LucideIcon::ChevronDown.path())
                            .size(px(KNOWLEDGE_NAVIGATOR_ACTION_ICON_SIZE))
                            .flex_none()
                            .text_color(rgb(self.tokens.ui.text_muted)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.open_knowledge_menu(
                                MenuKind::Notebooks,
                                event.position,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(self.knowledge_navigator_action(
                "notes-more",
                LucideIcon::MoreVertical,
                self.i18n.t("settings_view.knowledge.more"),
                false,
                false,
                |this, event, window, cx| {
                    this.open_knowledge_menu(MenuKind::Actions, event.position, window, cx);
                    cx.stop_propagation();
                },
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn knowledge_navigator_documents_header(
        &self,
        collection_id: &str,
        count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collection_id = collection_id.to_owned();
        div()
            .h(px(32.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px(px(self.tokens.spacing.two))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(
                self.i18n
                    .t("settings_view.knowledge.note_count")
                    .replace("{{count}}", &count.to_string()),
            )
            .child(self.knowledge_navigator_action(
                "notes-new",
                LucideIcon::FilePlus,
                self.i18n.t("settings_view.knowledge.new_document"),
                false,
                false,
                move |this, _, window, cx| {
                    let owner = window.window_handle().window_id();
                    this.bindings.page.update(cx, |page, cx| {
                        page.open_knowledge_document_dialog(collection_id.clone(), owner, true);
                        cx.notify();
                    });
                    (this.bindings.request)(
                        KnowledgeRequest::PresentCreationDialog,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                },
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_knowledge_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.state.read(cx);
        let menu = state.menu.as_ref()?;
        if menu.window_id != window.window_handle().window_id() {
            return None;
        }
        let (position, selected, focus, kind) = (
            menu.position,
            menu.selected,
            menu.focus.clone(),
            menu.kind.clone(),
        );
        let collection = state.navigator_snapshot.selected_collection_id.clone();
        let doc = state.editor.as_ref().map(|editor| editor.read(cx));
        let can_edit = state.metadata_task.is_none()
            && doc.is_some_and(|doc| !doc.is_dirty() && doc.is_saved());
        let can_paste = state.clipboard.is_some()
            && collection.is_some()
            && state.metadata_task.is_none()
            && !doc.is_some_and(|doc| doc.is_dirty());
        let entries: Vec<(String, KnowledgeAction, bool)> = match &kind {
            MenuKind::Note(note) => {
                let busy = state.metadata_task.is_some()
                    || doc.is_some_and(|doc| {
                        doc.document_id == note.id && (doc.is_dirty() || !doc.is_saved())
                    });
                vec![
                    (
                        self.i18n.t("settings_view.knowledge.rename_note"),
                        KnowledgeAction::RenameDocument(note.clone()),
                        busy,
                    ),
                    (
                        self.i18n.t("fileManager.copy"),
                        KnowledgeAction::CopyNote(note.id.clone()),
                        busy,
                    ),
                    (
                        self.i18n.t("fileManager.cut"),
                        KnowledgeAction::CutNote(note.id.clone()),
                        busy,
                    ),
                    (
                        self.i18n.t("fileManager.paste"),
                        KnowledgeAction::PasteNote,
                        !can_paste,
                    ),
                    (
                        self.i18n.t("fileManager.delete"),
                        KnowledgeAction::DeleteNote(note.id.clone(), note.title.clone()),
                        busy,
                    ),
                ]
            }
            MenuKind::Notebooks | MenuKind::Move => Vec::new(),
            MenuKind::Actions => vec![
                (
                    self.i18n.t("fileManager.paste"),
                    KnowledgeAction::PasteNote,
                    !can_paste,
                ),
                (
                    self.i18n.t("settings_view.knowledge.new_notebook"),
                    KnowledgeAction::CreateNotebook,
                    false,
                ),
                (
                    self.i18n.t("settings_view.knowledge.rename_notebook"),
                    KnowledgeAction::RenameNotebook,
                    collection.is_none(),
                ),
                (
                    self.i18n.t("settings_view.knowledge.delete_notebook"),
                    KnowledgeAction::DeleteNotebook,
                    collection.is_none(),
                ),
                (
                    self.i18n.t("settings_view.knowledge.rename_note"),
                    KnowledgeAction::RenameNote,
                    !can_edit,
                ),
                (
                    self.i18n.t("settings_view.knowledge.move_note"),
                    KnowledgeAction::Move,
                    !can_edit || state.navigator_snapshot.collections.len() < 2,
                ),
                (
                    self.i18n.t("settings_view.knowledge.import_files"),
                    KnowledgeAction::Import,
                    collection.is_none(),
                ),
                (
                    self.i18n.t("settings_view.knowledge.generate_embeddings"),
                    KnowledgeAction::Embeddings,
                    collection.is_none() || self.status(cx).embedding,
                ),
                (
                    self.i18n.t("settings_view.knowledge.reindex"),
                    KnowledgeAction::Reindex,
                    collection.is_none() || self.status(cx).reindex,
                ),
                (
                    self.i18n.t("settings_view.knowledge.configure_embeddings"),
                    KnowledgeAction::Settings,
                    false,
                ),
            ],
        };
        let scroll = menu.scroll.clone();
        let notebooks = matches!(kind, MenuKind::Notebooks);
        let collections = state.navigator_snapshot.collections.clone();
        let (len, entry): (
            usize,
            Rc<dyn Fn(usize) -> Option<(String, KnowledgeAction, bool)>>,
        ) = match kind {
            MenuKind::Notebooks => {
                let new_label = self.i18n.t("settings_view.knowledge.new_notebook");
                (
                    collections.len() + 1,
                    Rc::new(move |i| {
                        if i == collections.len() {
                            Some((new_label.clone(), KnowledgeAction::CreateNotebook, false))
                        } else {
                            collections.get(i).map(|c| {
                                (c.name.clone(), KnowledgeAction::Select(c.id.clone()), false)
                            })
                        }
                    }),
                )
            }
            MenuKind::Move => {
                let skip = doc
                    .and_then(|d| {
                        state
                            .navigator_snapshot
                            .collection_positions
                            .get(&d.collection_id)
                    })
                    .copied();
                let len = if doc.is_some() {
                    collections.len() - usize::from(skip.is_some())
                } else {
                    0
                };
                (
                    len,
                    Rc::new(move |i| {
                        let offset = usize::from(skip.is_some_and(|pos| pos <= i));
                        collections.get(i + offset).map(|c| {
                            (
                                c.name.clone(),
                                KnowledgeAction::MoveTo(c.id.clone()),
                                !can_edit,
                            )
                        })
                    }),
                )
            }
            _ => (entries.len(), Rc::new(move |i| entries.get(i).cloned())),
        };
        let keyboard_entry = entry.clone();
        let mut panel = menu_content(&self.tokens)
            .id("notes-menu")
            .track_focus(&focus)
            .max_h(px(360.0))
            .overflow_y_scroll()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.state.update(cx, |state, _| state.menu = None);
                        window.focus(&this.focus_handle, cx);
                    }
                    "up" | "down" => {
                        this.state.update(cx, |state, _| {
                            if let Some(menu) = state.menu.as_mut() {
                                menu.selected = if event.keystroke.key == "up" {
                                    menu.selected.saturating_sub(1)
                                } else {
                                    (menu.selected + 1).min(len.saturating_sub(1))
                                };
                                if len > 12 {
                                    menu.scroll.scroll_to_item(
                                        menu.selected,
                                        gpui::ScrollStrategy::Nearest,
                                    );
                                }
                            }
                        });
                    }
                    "enter" => {
                        if let Some((_, action, false)) = keyboard_entry(selected) {
                            this.run_knowledge_action(action.clone(), position, window, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let tokens = self.tokens;
        let row = move |index: usize, cx: &Context<Self>| {
            let (label, action, disabled) = entry(index)?;
            let checked =
                matches!(&action, KnowledgeAction::Select(id) if collection.as_ref() == Some(id));
            Some(
                menu_item(
                    &tokens,
                    label,
                    if notebooks {
                        MenuItemKind::Radio(checked)
                    } else {
                        MenuItemKind::Plain
                    },
                    false,
                    disabled,
                )
                .id(("notes-menu-item", index))
                .when(index == selected, |row| row.bg(rgb(tokens.ui.bg_hover)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        if !disabled {
                            this.run_knowledge_action(action.clone(), position, window, cx);
                        }
                        cx.stop_propagation();
                    }),
                ),
            )
        };
        if len > 12 {
            let view = cx.entity();
            panel = panel.w(px(280.)).child(
                oxideterm_gpui_ui::virtual_list::tauri_virtual_uniform_list(
                    "knowledge-menu-rows",
                    len,
                    scroll,
                    TauriVirtualListSpec::new(px(28.), 3),
                    move |range, _, app| {
                        view.update(app, |_, cx| {
                            range.filter_map(|i| row(i, cx)).collect::<Vec<_>>()
                        })
                    },
                )
                .h(px(336.))
                .w_full(),
            );
        } else {
            panel = panel.children((0..len).filter_map(|i| row(i, cx)));
        }
        Some(
            popover_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.state.update(cx, |state, _| state.menu = None);
                        window.focus(&this.focus_handle, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(position)
                            .position_mode(gpui::AnchoredPositionMode::Window)
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &self.tokens,
                                "knowledge-action-menu",
                                div().child(panel),
                                -4.0,
                                gpui::point(0.5, 0.0),
                            )),
                    )
                    .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
                )
                .into_any_element(),
        )
    }

    fn run_knowledge_action(
        &mut self,
        action: KnowledgeAction,
        position: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let collection = self
            .state
            .read(cx)
            .navigator_snapshot
            .selected_collection_id
            .clone();
        self.state.update(cx, |state, _| state.menu = None);
        window.focus(&self.focus_handle, cx);
        match action {
            KnowledgeAction::Select(id) => self.change_knowledge_notebook(id, false, cx),
            KnowledgeAction::CreateNotebook => {
                self.bindings.page.update(cx, |page, cx| {
                    page.open_knowledge_create_dialog();
                    cx.notify();
                });
                (self.bindings.request)(KnowledgeRequest::PresentCreationDialog, Some(window), cx)
            }
            KnowledgeAction::DeleteNotebook => {
                if let Some(col) = self
                    .state
                    .read(cx)
                    .navigator_snapshot
                    .selected_collection
                    .clone()
                {
                    self.confirm_knowledge_delete(true, col.id, col.name, window, cx);
                }
            }
            KnowledgeAction::Import => {
                if let Some(id) = collection {
                    (self.bindings.request)(KnowledgeRequest::Import(id), Some(window), cx);
                }
            }
            KnowledgeAction::Embeddings => {
                if let Some(id) = collection
                    && let Some(job) = (self.bindings.embedding_job)(cx)
                {
                    self.bindings
                        .page
                        .update(cx, |page, cx| page.request_embeddings(id, job, cx));
                }
            }
            KnowledgeAction::Reindex => {
                if let Some(id) = collection {
                    self.bindings
                        .page
                        .update(cx, |page, cx| page.request_knowledge_reindex(id, cx));
                }
            }
            KnowledgeAction::Settings => {
                (self.bindings.request)(KnowledgeRequest::Settings, Some(window), cx)
            }
            KnowledgeAction::Move => self.open_knowledge_menu(MenuKind::Move, position, window, cx),
            KnowledgeAction::RenameNotebook => self.open_knowledge_rename(true, None, window, cx),
            KnowledgeAction::RenameNote => self.open_knowledge_rename(false, None, window, cx),
            KnowledgeAction::RenameDocument(note) => {
                self.open_knowledge_rename(false, Some(note), window, cx)
            }
            KnowledgeAction::CopyNote(id) => self.copy_knowledge_note(id, false, cx),
            KnowledgeAction::CutNote(id) => self.copy_knowledge_note(id, true, cx),
            KnowledgeAction::PasteNote => self.paste_knowledge_note(cx),
            KnowledgeAction::DeleteNote(id, title) => {
                self.confirm_knowledge_delete(false, id, title, window, cx);
            }
            KnowledgeAction::MoveTo(target) => self.save_knowledge_metadata(None, Some(target), cx),
        }
        cx.notify();
    }

    fn open_knowledge_rename(
        &mut self,
        notebook: bool,
        target: Option<oxideterm_ai::RagDocumentResponse>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        let data = if let Some(note) = target {
            let version = state
                .editor
                .as_ref()
                .map(|editor| editor.read(cx))
                .filter(|editor| editor.document_id == note.id)
                .map_or(note.version, |editor| editor.version);
            Some((note.id, note.title, version))
        } else if notebook {
            state
                .navigator_snapshot
                .selected_collection
                .as_ref()
                .map(|col| (col.id.clone(), col.name.clone(), 0))
        } else {
            state.editor.as_ref().map(|editor| {
                let doc = editor.read(cx);
                (doc.document_id.clone(), doc.title.clone(), doc.version)
            })
        };
        let Some((id, name, version)) = data else {
            return;
        };
        (self.bindings.input)(KnowledgeInputRequest::Clear, window, cx);
        self.state.update(cx, |state, _| {
            state.rename = Some(KnowledgeRename {
                notebook,
                id,
                version,
                name,
                window_id: window.window_handle().window_id(),
                error: None,
            })
        });
        (self.bindings.input)(
            KnowledgeInputRequest::Focus(KnowledgeInput::Rename),
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_knowledge_rename(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.state.read(cx);
        let rename = state.rename.as_ref()?;
        if rename.window_id != window.window_handle().window_id() {
            return None;
        }
        let input = self.render_text_input(KnowledgeInput::Rename, &rename.name, String::new(), cx);
        let error = rename.error.clone();
        let busy = state.metadata_task.is_some();
        let title = self.i18n.t(if rename.notebook {
            "settings_view.knowledge.rename_notebook"
        } else {
            "settings_view.knowledge.rename_note"
        });
        let dialog = oxideterm_gpui_ui::dialog::dialog_content(&self.tokens)
            .w(px(420.0))
            .max_w_full()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !busy {
                    this.state.update(cx, |state, _| state.rename = None);
                    window.focus(&this.focus_handle, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                oxideterm_gpui_ui::dialog::dialog_header(&self.tokens)
                    .child(oxideterm_gpui_ui::dialog::dialog_title(&self.tokens, title)),
            )
            .child(
                div()
                    .px(px(self.tokens.spacing.three))
                    .py(px(self.tokens.spacing.three))
                    .child(input)
                    .when_some(error, |body, error| {
                        body.child(self.knowledge_error_row(&error))
                    }),
            )
            .child(
                oxideterm_gpui_ui::dialog::dialog_footer(&self.tokens)
                    .child(self.knowledge_switch_dialog_button(
                        "notes-rename-cancel",
                        self.i18n.t("common.actions.cancel"),
                        false,
                        cx.listener(move |this, _, window, cx| {
                            if !busy {
                                this.state.update(cx, |state, _| state.rename = None);
                                window.focus(&this.focus_handle, cx);
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    ))
                    .child(self.knowledge_switch_dialog_button(
                        "notes-rename-save",
                        self.i18n.t("settings_view.knowledge.editor_save"),
                        true,
                        cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.save_knowledge_metadata(
                                    this.state
                                        .read(cx)
                                        .rename
                                        .as_ref()
                                        .map(|rename| rename.name.clone()),
                                    None,
                                    cx,
                                );
                            }
                            cx.stop_propagation();
                        }),
                    )),
            );
        Some(oxideterm_gpui_ui::modal_overlay(&self.tokens, dialog))
    }

    fn save_knowledge_metadata(
        &mut self,
        name: Option<String>,
        target: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        if state.metadata_task.is_some() {
            return;
        }
        let data = if let Some(rename) = state.rename.as_ref() {
            Some((rename.notebook, rename.id.clone(), rename.version))
        } else {
            state.editor.as_ref().map(|editor| {
                let doc = editor.read(cx);
                (false, doc.document_id.clone(), doc.version)
            })
        };
        let Some((notebook, id, version)) = data else {
            return;
        };
        let store = self.knowledge_host(cx);
        let task = cx.spawn(async move |workspace, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if notebook {
                        store
                            .rename_collection(&id, name.as_deref().unwrap_or_default())
                            .map(|_| None)
                    } else {
                        let doc = store.edit_metadata(
                            &id,
                            name.as_deref(),
                            target.as_deref(),
                            version,
                        )?;
                        Ok(Some(doc))
                    }
                })
                .await;
            let _ = workspace.update(cx, |workspace, cx| {
                let succeeded = result.is_ok();
                let moved_collection = result
                    .as_ref()
                    .ok()
                    .and_then(|doc| doc.as_ref())
                    .map(|doc| doc.collection_id.clone());
                workspace.state.update(cx, |state, cx| {
                    state.metadata_task = None;
                    match result {
                        Ok(doc) => {
                            state.rename = None;
                            if let Some(doc) = doc
                                && let Some(editor) = state.editor.as_ref()
                            {
                                editor.update(cx, |editor, cx| {
                                    if editor.document_id == doc.id {
                                        editor.title = doc.title;
                                        editor.collection_id = doc.collection_id;
                                        editor.version = doc.version;
                                        editor.start_index_state_poll(cx);
                                        cx.notify();
                                    }
                                });
                            }
                        }
                        Err(_) => {
                            let message =
                                workspace.i18n.t("settings_view.knowledge.metadata_failed");
                            if let Some(rename) = state.rename.as_mut() {
                                rename.error = Some(message);
                            } else {
                                state.metadata_error = Some(message);
                            }
                        }
                    }
                });
                if succeeded {
                    if let Some(collection) = moved_collection {
                        workspace.select_collection(collection, cx);
                    }
                    workspace.refresh_knowledge_navigator(true, cx);
                }
                cx.notify();
            });
        });
        self.state.update(cx, |state, _| {
            state.metadata_error = None;
            state.metadata_task = Some(task);
        });
    }

    pub(super) fn change_knowledge_notebook(
        &mut self,
        id: String,
        discard: bool,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        if state.navigator_snapshot.selected_collection_id.as_ref() == Some(&id) {
            return;
        }
        if !discard
            && state
                .editor
                .as_ref()
                .is_some_and(|editor| editor.read(cx).is_dirty())
        {
            self.state
                .update(cx, |state, _| state.pending_collection_id = Some(id));
            cx.notify();
            return;
        }
        self.state.update(cx, |state, _| {
            state.editor = None;
            state._editor_subscription = None;
            state.selected_document_id = None;
            state.document_load_task = None;
            state.load_generation = state.load_generation.wrapping_add(1);
            state.loading = false;
            state.pending_collection_id = None;
            state.pending_document_id = None;
            state.switch_after_save = false;
            state.navigator_query = Arc::from("");
        });
        self.select_collection(id, cx);
        self.refresh_knowledge_navigator(true, cx);
    }

    pub(super) fn knowledge_resize_handle(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        oxideterm_gpui_ui::separator::sidebar_resize_hotzone_chrome(
            "notes-resize",
            rgb(self.tokens.ui.border),
            true,
        )
        .right_0()
        .top_0()
        .bottom_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.state.update(cx, |state, _| {
                    state.navigator_resize = Some((
                        window.window_handle().window_id(),
                        f32::from(event.position.x),
                        width,
                    ))
                });
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
    }

    pub fn knowledge_resize_active(&self, cx: &App) -> bool {
        self.state.read(cx).navigator_resize.is_some()
    }

    pub fn update_knowledge_resize(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, start, width)) = self.state.read(cx).navigator_resize else {
            return;
        };
        if id != window.window_handle().window_id() {
            return;
        }
        let width = (width + f32::from(event.position.x) - start).clamp(
            self.tokens.metrics.sidebar_min_width,
            self.tokens.metrics.sidebar_max_width,
        );
        self.state
            .update(cx, |state, _| state.navigator_width = Some(width));
        cx.notify();
    }

    pub fn finish_knowledge_resize(&mut self, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, _| state.navigator_resize = None);
    }
}
