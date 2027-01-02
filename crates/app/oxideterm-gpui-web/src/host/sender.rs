mod directory;
use super::*;
use directory::{Directory, Picker};
use oxideterm_gpui_command_sender::{
    ExpandedSender, SenderAction, SenderPanelFrame, TerminalCommandSenderEntity as Model,
    TerminalCommandSenderId, TerminalCommandSenderStatus, TerminalCommandSenderTarget as Target,
    TerminalCommandSenderTargetScope as Scope,
    dock::{self, DockMeasurements, SenderLayout},
    toolbar::{self, Toolbar, ToolbarAction},
};
use oxideterm_gpui_editor::{
    EditorContextMenuLabels,
    line_edit::{FieldEvent, LineField},
};
use oxideterm_gpui_quick_commands::{QuickCommandsRequest, favorites::Favorites};
use oxideterm_gpui_ui::button::{ButtonRadius, IconButtonOptions, icon_button_with_tooltip};
use oxideterm_quick_commands::QuickCommand;
use oxideterm_settings::{TerminalBroadcastTargetKind, TerminalSettings};
use std::cell::Cell;

pub(super) struct WebSender {
    host: WeakEntity<Workspace>,
    model: Entity<Model>,
    measurements: DockMeasurements,
    compact: Entity<LineField>,
    directory: Option<Directory>,
    picker: Option<Picker>,
    directory_chip_bounds: Option<Bounds<Pixels>>,
    directory_left: f32,
    _changes: Subscription,
    placement: Placement,
    last_show_command_sender: bool,
}

enum Placement {
    FollowSettings,
    RequestedOn(Option<TabId>),
}

impl WebSender {
    pub(super) fn new(
        host: WeakEntity<Workspace>,
        tokens: ThemeTokens,
        i18n: &I18n,
        quick_available: Rc<Cell<f32>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = i18n.t("terminal.command_bar.command_placeholder");
        let compact = cx.new(|cx| LineField::new(tokens, placeholder.clone(), true, cx));
        let model = cx.new(|cx| {
            Model::new(
                tokens,
                placeholder,
                i18n.t("terminal.sender.placeholder"),
                EditorContextMenuLabels {
                    copy: i18n.t("menu.copy"),
                    cut: i18n.t("fileManager.cut"),
                    paste: i18n.t("menu.paste"),
                    select_all: i18n.t("fileManager.selectAll"),
                },
                cx,
            )
        });
        let changes = cx.observe(&model, |_, _, cx| cx.notify());
        cx.subscribe_in(&compact, w, |sender, field, e, w, cx| match e {
            FieldEvent::Changed => {
                let text = field.read(cx).text().to_owned();
                sender
                    .model
                    .update(cx, |m, cx| m.replace_active_compact_text(text, cx));
            }
            FieldEvent::Submit => sender.run(sender.model.read(cx).active_document_id(), cx),
            FieldEvent::Cancel => {
                sender.placement = Placement::FollowSettings;
                sender.focus_terminal(w, cx);
            }
        })
        .detach();
        Self {
            host,
            measurements: DockMeasurements::new(
                quick_available,
                model.read(cx).available_height.clone(),
            ),
            model,
            compact,
            directory: None,
            picker: None,
            directory_chip_bounds: None,
            directory_left: oxideterm_gpui_command_sender::directory::TERMINAL_CWD_MENU_MARGIN,
            _changes: changes,
            placement: Placement::FollowSettings,
            last_show_command_sender: true,
        }
    }

    pub(super) fn owns_keys(&self, w: &Window, cx: &App) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|p| p.search.focus_handle(cx).is_focused(w))
            || self.compact.focus_handle(cx).is_focused(w)
            || self
                .model
                .read(cx)
                .active_document_snapshot()
                .is_some_and(|doc| doc.editor.focus_handle(cx).contains_focused(w, cx))
    }

    fn focus_draft(&self, w: &mut Window, cx: &mut App) {
        let m = self.model.read(cx);
        if !m.is_visible() {
            self.focus_terminal(w, cx);
        } else if m.is_expanded() {
            if let Some(doc) = m.active_document_snapshot() {
                w.focus(&doc.editor.focus_handle(cx), cx);
            }
        } else {
            w.focus(&self.compact.focus_handle(cx), cx);
        }
    }

    fn run(&self, id: TerminalCommandSenderId, cx: &mut App) {
        let group = self
            .model
            .read(cx)
            .active_document_snapshot()
            .filter(|doc| doc.id == id && doc.target_scope == Scope::Group)
            .and_then(|doc| doc.selected_group_id);
        let Ok((current, entries, members)) = self.host.read_with(cx, |h, cx| {
            let entries = h.sender_entries();
            let members = group.map(|g| h.sender_group(g, &entries, cx));
            (
                h.layout.active_tab().and_then(|t| t.active_pane_id),
                entries,
                members,
            )
        }) else {
            return;
        };
        let candidates: Vec<_> = entries
            .iter()
            .map(|&(pane_id, session)| {
                let host = self.host.clone();
                Target {
                    pane_id,
                    write: Rc::new(move |frame, cx| {
                        host.update(cx, |h, cx| h.write_sender_frame(session, frame, cx))
                            .ok()
                            .flatten()
                    }),
                }
            })
            .collect();
        self.model.update(cx, |m, cx| {
            if let (Some(g), Some(panes)) = (group, members) {
                m.set_target_group(id, g, &panes, cx);
            }
            m.retain_live_targets(&entries.iter().map(|e| e.0).collect(), cx);
            if !m.start(id, current, candidates, cx) {
                m.set_expanded(true, cx);
            }
        });
    }

    fn action(&mut self, action: SenderAction, w: &mut Window, cx: &mut Context<Self>) {
        match action {
            SenderAction::Start(id) => self.run(id, cx),
            SenderAction::Group(id, group) => {
                if let Ok(panes) = self
                    .host
                    .read_with(cx, |h, cx| h.sender_group(group, &h.sender_entries(), cx))
                {
                    self.model
                        .update(cx, |m, cx| m.set_target_group(id, group, &panes, cx));
                }
            }
            SenderAction::FocusEditor(_) | SenderAction::FocusCompact => self.focus_draft(w, cx),
            SenderAction::BlurHostInput => {}
        }
    }

    pub(super) fn apply_appearance(
        &mut self,
        tokens: ThemeTokens,
        i: &I18n,
        terminal: &TerminalSettings,
        cx: &mut App,
    ) {
        self.compact.update(cx, |f, cx| {
            f.environment(tokens, i.t("terminal.command_bar.command_placeholder"), cx)
        });
        let family = terminal
            .font_family
            .terminal_family_name(&terminal.custom_font_family);
        let show_command_sender = terminal.command_bar.show_command_sender;
        let sync_visibility = self.last_show_command_sender != show_command_sender;
        self.last_show_command_sender = show_command_sender;
        self.model.update(cx, |m, cx| {
            if sync_visibility {
                m.set_visible(show_command_sender, cx);
            }
            m.sync_editor_appearance(
                tokens,
                family,
                terminal.font_size as f32,
                (terminal.resolved_ide_line_height() as f32).max(1.5),
                false,
                cx,
            )
        });
    }
    fn focus_terminal(&self, w: &mut Window, cx: &mut App) {
        let _ = self.host.update(cx, |h, cx| {
            let focus = h
                .active_session()
                .and_then(|id| h.sessions.get(&id))
                .map(|s| s.view.focus_handle(cx))
                .unwrap_or_else(|| h.focus.clone());
            w.focus(&focus, cx);
            h.changed(cx);
        });
    }

    fn toolbar_hint(
        &mut self,
        id: &'static str,
        hint: Option<(String, Point<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        let _ = self
            .host
            .update(cx, |h, cx| h.hint(id.to_owned(), hint, cx));
    }

    fn toolbar_action(&mut self, action: ToolbarAction, w: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        match action {
            ToolbarAction::Customize(position) => {
                use oxideterm_gpui_shell::{ShellHost, ShellRequest, toolbar_menu::Area};
                let _ = self.host.update(cx, |host, cx| {
                    host.request(
                        ShellRequest::CustomizeToolbar(Area::Terminal, position),
                        w,
                        cx,
                    );
                });
            }
            ToolbarAction::Visibility => {
                let visible = self.model.update(cx, |m, cx| m.toggle_visible(cx));
                self.last_show_command_sender = visible;
                let _ = self.host.update(cx, |h, cx| {
                    h.settings.update(cx, |s, cx| {
                        s.edit_preferences(cx, |p| {
                            p.terminal.command_bar.show_command_sender = visible
                        })
                    });
                });
                if visible {
                    self.focus_draft(w, cx);
                } else {
                    self.focus_terminal(w, cx);
                }
            }
            ToolbarAction::Expand => {
                if !self.model.read(cx).is_expanded() {
                    let _ = self.host.update(cx, |h, cx| {
                        if h.tools.quick.pending_execution.is_none() && h.tools.quick.close() {
                            h.changed(cx);
                        }
                    });
                }
                self.model.update(cx, |m, cx| m.toggle_expanded(cx));
                self.focus_draft(w, cx);
            }
            ToolbarAction::QuickCommands => {
                let host = self.host.clone();
                w.defer(cx, move |w, cx| {
                    let _ = host.update(cx, |h, cx| h.action(Action::Quick, w, cx));
                });
            }
            ToolbarAction::Split(direction) => {
                let _ = self
                    .host
                    .update(cx, |h, cx| h.action(Action::Split(direction), w, cx));
            }
            ToolbarAction::Search => {
                let _ = self.host.update(cx, |h, cx| {
                    if let Some(s) = h.active_session().and_then(|id| h.sessions.get(&id)) {
                        s.view.update(cx, |v, cx| {
                            if v.search_visible() {
                                v.close_search(w, cx)
                            } else {
                                v.open_search(&h.i18n, w, cx)
                            }
                        });
                    }
                });
            }
        }
        cx.notify();
    }

    fn pick_category(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.host.update(cx, |h, cx| h.open_quick_category(w, cx));
    }

    fn run_favorite(&mut self, command: &QuickCommand, w: &mut Window, cx: &mut Context<Self>) {
        // Target resolution reads this sender; release its event borrow first.
        let host = self.host.clone();
        let command = command.clone();
        w.defer(cx, move |w, cx| {
            let _ = host.update(cx, |h, cx| {
                h.quick_request(QuickCommandsRequest::Run(command), Some(w), cx)
            });
        });
    }

    fn compact_row(
        &self,
        tokens: &ThemeTokens,
        mono_font: SharedString,
        font_size: f32,
        background: Rgba,
        focused: bool,
        quick: Option<bool>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = self.model.read(cx);
        let id = m.active_document_id();
        let running = m
            .active_document_snapshot()
            .is_some_and(|doc| doc.status == TerminalCommandSenderStatus::Running);
        let draft =
            zeroize::Zeroizing::new(m.active_compact_draft().unwrap_or_default().to_owned());
        self.compact.update(cx, |f, cx| f.sync_value(&draft, cx));
        let has_draft = !draft.is_empty();
        let run = if tokens.is_modern_shell() {
            dock::compact_submit_button(
                tokens,
                has_draft,
                running,
                cx.listener(move |s, _, _, cx| {
                    if running {
                        s.model.update(cx, |m, cx| m.stop(id, cx));
                    } else {
                        s.run(id, cx);
                    }
                    cx.stop_propagation();
                }),
            )
        } else {
            icon_button_with_tooltip(
                tokens,
                if running {
                    LucideIcon::Square
                } else {
                    LucideIcon::Play
                }
                .path(),
                14.,
                rgb(tokens.ui.text_muted),
                IconButtonOptions::opaque_toolbar(24., ButtonRadius::Md),
                i18n.t(if running {
                    "terminal.sender.stop"
                } else {
                    "terminal.sender.start"
                }),
                "sender-run",
                true,
                cx.listener(move |s, _, _, cx| {
                    if running {
                        s.model.update(cx, |m, cx| m.stop(id, cx));
                    } else {
                        s.run(id, cx);
                    }
                }),
            )
            .into_any_element()
        };
        dock::compact_sender(
            tokens,
            background,
            focused,
            quick,
            None,
            div()
                .size_full()
                .font_family(mono_font)
                .text_size(px(font_size))
                .child(self.compact.clone()),
            cx.listener(|s, _, w, cx| s.focus_draft(w, cx)),
            {
                let owner = cx.weak_entity();
                move |action, w, cx| {
                    let _ = owner.update(cx, |s, cx| s.toolbar_action(action, w, cx));
                }
            },
            Some(run),
        )
    }
}

impl Render for WebSender {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(host) = self.host.upgrade() else {
            return div().into_any_element();
        };
        let h = host.read(cx);
        let prefs = h.settings.read(cx).settings(cx);
        let bar = &prefs.terminal.command_bar;
        let layout = SenderLayout::read(self.model.read(cx));
        let tokens = h.tokens;
        let i18n = h.i18n.clone();
        let mono_font = oxideterm_gpui_settings_view::components::settings_mono_font_family(prefs);
        let font_size = prefs.terminal.font_size as f32;
        let divider = h.chrome_divider();
        let has_background = h.window_wallpaper().is_some();
        let background = |alpha| {
            if has_background || oxideterm_gpui_ui::in_app_frosted_glass_enabled() {
                h.chrome_fill(tokens.ui.bg)
            } else {
                rgba((tokens.ui.bg << 8) | alpha)
            }
        };
        let compact_bg = background(dock::TERMINAL_SENDER_COMPACT_BACKGROUND_ALPHA);
        let quick = (h.demo && bar.quick_commands_enabled).then_some(h.tools.quick.is_open());
        let session = h.active_session().and_then(|id| h.sessions.get(&id));
        let quick_bar = (h.demo && bar.quick_bar_enabled).then(|| {
            let target = h.active_session().and_then(|id| h.target_context(id));
            h.favorites(cx)
                .render(target.as_ref(), Self::pick_category, Self::run_favorite, cx)
        });
        let drawer = h
            .tools
            .quick
            .views
            .as_ref()
            .filter(|_| h.demo)
            .map(|v| v.dock.clone().into_any_element())
            .unwrap_or_else(|| div().h_0().into_any_element());
        let frame = layout.expanded.then(|| SenderPanelFrame {
            tokens,
            mono_font: mono_font.clone(),
            divider,
            has_background,
            current: session.map(|s| s.title.clone()).unwrap_or_default(),
            targets: h
                .sender_entries()
                .into_iter()
                .map(|(pane, id)| (pane, format!("{} · #{}", h.sessions[&id].title, pane.0)))
                .collect(),
            groups: prefs
                .terminal
                .broadcast_groups
                .iter()
                .map(|g| (g.id, g.name.clone()))
                .collect(),
        });
        let buttons = toolbar::Buttons::new(&prefs.sidebar_ui.hidden_toolbar_items.terminal);
        let context = (!oxideterm_gpui_ui::privacy_mode_enabled())
            .then(|| {
                let text = oxideterm_gpui_terminal_view::activity::context(
                    &session?.view.read(cx).program_activity,
                );
                if text.is_empty() {
                    return None;
                }
                let tooltip = text.clone();
                Some(
                    toolbar::program_context_chip(&tokens, text)
                        .font_family(mono_font.clone())
                        .on_mouse_move(cx.listener(
                            move |this, event: &MouseMoveEvent, _window, cx| {
                                Self::toolbar_hint(
                                    this,
                                    "terminal-context-chip",
                                    Some((tooltip.clone(), event.position)),
                                    cx,
                                );
                            },
                        ))
                        .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                            if !*hovered {
                                Self::toolbar_hint(this, "terminal-context-chip", None, cx);
                            }
                        }))
                        .into_any_element(),
                )
            })
            .flatten();
        let toolbar = Toolbar {
            quick_monitor: None,
            buttons,
            tokens: &tokens,
            i18n: &i18n,
            divider,
            context,
            directory: if buttons.shows(toolbar::BarButton::Directory) {
                self.directory_chip(&tokens, cx)
            } else {
                None
            },
            git: None,
            project: None,
            split: session
                .filter(|s| !s.is_ble())
                .map(|_| h.split_target().is_some()),
            quick,
            broadcast: None,
            search: session.map(|s| s.view.read(cx).search_visible()),
        };
        let base = toolbar::toolbar_base(
            background(toolbar::COMMAND_BAR_BG_ALPHA),
            rgba((tokens.ui.border << 8) | toolbar::COMMAND_BAR_BORDER_ALPHA),
        )
        .children(self.directory_panel(&tokens, &i18n, mono_font.clone(), cx));
        let toolbar = toolbar.render(
            base,
            &self.model,
            cx,
            Self::toolbar_action,
            Self::toolbar_hint,
            None::<fn(Div, &mut Context<Self>) -> Div>,
        );
        let content = if let Some(frame) = frame {
            let owner = cx.weak_entity();
            let panel = ExpandedSender::new(self.model.clone(), frame, i18n, move |a, w, cx| {
                let _ = owner.update(cx, |s, cx| s.action(a, w, cx));
            });
            // The workspace owns pointer capture beyond the resize handle.
            layout.expanded_panel(
                &tokens,
                divider,
                has_background,
                self.model.clone(),
                panel.into_any_element(),
                |_, _, _| {},
                |_, _, _| {},
            )
        } else {
            self.compact_row(
                &tokens,
                mono_font,
                font_size,
                compact_bg,
                self.compact.focus_handle(cx).is_focused(window),
                quick.filter(|open| *open || buttons.shows(toolbar::BarButton::Quick)),
                &i18n,
                cx,
            )
        };
        self.measurements
            .stack(
                &tokens,
                if has_background {
                    oxideterm_gpui_command_sender::dock::DockGutterBackdrop::Wallpaper
                } else {
                    oxideterm_gpui_command_sender::dock::DockGutterBackdrop::Opaque
                },
                quick_bar,
                self.anchor_directory_panel(toolbar, cx),
                drawer,
                layout.reveal(tokens, content),
            )
            .into_any_element()
    }
}

impl Workspace {
    pub(crate) fn favorites<'a>(&'a self, cx: &'a App) -> Favorites<'a> {
        Favorites {
            tokens: self.tokens,
            i18n: &self.i18n,
            commands: &self.tools.quick,
            category: self
                .settings
                .read(cx)
                .settings(cx)
                .terminal
                .command_bar
                .quick_bar_category
                .as_deref(),
            background: self.chrome_fill(self.tokens.ui.bg),
            border: self.chrome_divider(),
        }
    }

    pub(super) fn toggle_quick_drawer(&mut self, cx: &mut Context<Self>) {
        if self.active_session().is_some()
            && self
                .settings
                .read(cx)
                .settings(cx)
                .terminal
                .command_bar
                .enabled
        {
            if self.tools.quick.toggle_open() {
                self.sender.update(cx, |s, cx| {
                    s.picker = None;
                    s.model.update(cx, |m, cx| m.set_expanded(false, cx));
                    cx.notify();
                });
            }
        } else {
            self.tools.quick.open_manager();
        }
        if let Some(v) = &self.tools.quick.views {
            App::notify(cx, v.dock.entity_id());
            App::notify(cx, v.manager.entity_id());
        }
    }
    fn sender_entries(&self) -> Vec<(PaneId, TerminalSessionId)> {
        let mut entries = Vec::new();
        for (_, tab) in self.layout.unfiltered_main_tabs() {
            if let Some(root) = &tab.root_pane {
                let mut ids = Vec::new();
                root.collect_pane_ids(&mut ids);
                for pane in ids {
                    if let Some(session) = root.session_id_for_pane(pane)
                        && self
                            .sessions
                            .get(&session)
                            .is_some_and(|s| s.writable(self.ready))
                    {
                        entries.push((pane, session));
                    }
                }
            }
        }
        entries
    }

    fn sender_group(
        &self,
        id: uuid::Uuid,
        entries: &[(PaneId, TerminalSessionId)],
        cx: &App,
    ) -> Vec<PaneId> {
        let Some(group) = self
            .settings
            .read(cx)
            .settings(cx)
            .terminal
            .broadcast_groups
            .iter()
            .find(|g| g.id == id)
        else {
            return vec![];
        };
        entries
            .iter()
            .filter_map(|(pane, id)| {
                let s = self.sessions.get(id)?;
                let kind = if s.is_ble() {
                    TerminalBroadcastTargetKind::Ble
                } else if s.node != "local" {
                    TerminalBroadcastTargetKind::Ssh
                } else {
                    return None;
                };
                group
                    .members
                    .iter()
                    .any(|r| r.kind == kind && r.saved_connection_id == s.node)
                    .then_some(*pane)
            })
            .collect()
    }

    pub(crate) fn insert_sender_draft(
        &mut self,
        text: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placement = if self.active_session().is_some()
            && self
                .settings
                .read(cx)
                .settings(cx)
                .terminal
                .command_bar
                .enabled
        {
            Placement::FollowSettings
        } else {
            Placement::RequestedOn(self.layout.active_tab_id())
        };
        self.sender.update(cx, |s, cx| {
            s.placement = placement;
            s.model.update(cx, |m, cx| {
                if !m.is_visible() {
                    m.toggle_visible(cx);
                }
                m.replace_active_text(text, cx)
            });
            s.focus_draft(w, cx);
            cx.notify();
        });
        self.changed(cx);
    }

    pub(super) fn sender_visible(&self, cx: &App) -> bool {
        let sender = self.sender.read(cx);
        matches!(sender.placement, Placement::RequestedOn(tab) if tab == self.layout.active_tab_id())
            || (self.active_session().is_some()
                && self
                    .settings
                    .read(cx)
                    .settings(cx)
                    .terminal
                    .command_bar
                    .enabled)
    }
    pub(super) fn with_sender(&self, content: AnyElement, cx: &App) -> AnyElement {
        if !self.sender_visible(cx) {
            return content;
        }
        self.sender
            .read(cx)
            .measurements
            .clone()
            .wrap(content, self.sender.clone(), |d| d.overflow_hidden())
    }

    pub(crate) fn quick_target_sessions(&self, cx: &App) -> Vec<TerminalSessionId> {
        let entries = self.sender_entries();
        let current = self.layout.active_tab().and_then(|t| t.active_pane_id);
        let Some(doc) = self
            .sender
            .read(cx)
            .model
            .read(cx)
            .active_document_snapshot()
        else {
            return vec![];
        };
        let selected = if doc.target_scope == Scope::Group {
            doc.selected_group_id
                .map(|g| self.sender_group(g, &entries, cx).into_iter().collect())
                .unwrap_or_default()
        } else {
            doc.selected_targets
        };
        entries
            .into_iter()
            .filter_map(|(p, s)| {
                doc.target_scope
                    .includes(p, current, &selected)
                    .then_some(s)
            })
            .collect()
    }

    pub(super) fn resize_sender(&mut self, event: Option<&MouseMoveEvent>, cx: &mut App) {
        let panel = &mut self.tools.quick.panel;
        if panel.is_resizing() {
            let (changed, released) = match event {
                Some(e) => panel.update_drag(e),
                None => (false, panel.finish_resize()),
            };
            if (changed || released)
                && let Some(views) = &self.tools.quick.views
            {
                App::notify(cx, views.dock.entity_id());
            }
        }
        let model = &self.sender.read(cx).model;
        if model.read(cx).is_resizing() {
            model.clone().update(cx, |m, cx| match event {
                Some(e) => m.update_resize(e.position.y, e.dragging(), cx),
                None => m.finish_resize(cx),
            });
        }
    }
}
