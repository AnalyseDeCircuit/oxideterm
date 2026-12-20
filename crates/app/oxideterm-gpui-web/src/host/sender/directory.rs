use super::*;
use oxideterm_environment::{CurrentDirectoryEntry, current_directory_shell_path_argument};
use oxideterm_gpui_command_sender::cwd::{self, Entry, Kind};
use oxideterm_gpui_command_sender::directory::{self as ui, DirectoryAction};
use oxideterm_gpui_ui::{
    select::{SelectAnchorId, select_anchor_probe},
    virtual_list::tauri_virtual_list_state,
};

#[derive(Clone, PartialEq)]
pub(super) struct Directory {
    session: TerminalSessionId,
    node: String,
    path: String,
}

pub(super) struct Picker {
    path: String,
    entries: Vec<CurrentDirectoryEntry>,
    rows: Vec<Entry>,
    selected: usize,
    pub(super) search: Entity<LineField>,
    scroll: ListState,
    _events: Subscription,
}

#[derive(Clone, Copy)]
enum Action {
    Switch,
    Copy,
    Files,
    Ide,
}

impl Workspace {
    fn sender_directory(&self, cx: &App) -> Option<Directory> {
        let bar = &self.settings.read(cx).settings(cx).terminal.command_bar;
        if !(bar.enabled && bar.current_directory_awareness && bar.show_current_directory) {
            return None;
        }
        let id = self.active_session()?;
        let session = self.sessions.get(&id)?;
        if session.is_ble() || !session.writable(self.ready) {
            return None;
        }
        Some(Directory {
            session: id,
            node: session.node.clone(),
            path: self.transport.as_ref()?.directory(id.0)?.into(),
        })
    }

    pub(in crate::host) fn sync_sender_directory(&self, cx: &mut App) {
        let current = self.sender_directory(cx);
        if self.sender.read(cx).directory != current {
            self.sender.update(cx, |s, cx| {
                s.directory = current;
                s.picker = None;
                cx.notify();
            });
        }
    }
}

impl WebSender {
    fn current_directory(&self, cx: &App) -> Option<&Directory> {
        let origin = self.directory.as_ref()?;
        self.host
            .read_with(cx, |h, cx| h.sender_directory(cx).as_ref() == Some(origin))
            .unwrap_or(false)
            .then_some(origin)
    }

    fn browse(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.current_directory(cx) else {
            return;
        };
        let Ok(Some((tokens, label, entries))) = self.host.read_with(cx, |h, _| {
            Some((
                h.tokens,
                h.i18n.t("terminal.cwd.search_directories"),
                h.files.as_ref()?.cwd_entries(&origin.node, &path)?,
            ))
        }) else {
            let _ = self
                .host
                .update(cx, |h, cx| h.notice("terminal.cwd.unavailable", cx));
            return;
        };
        let search = cx.new(|cx| LineField::new(tokens, label, false, cx));
        let events = cx.subscribe_in(&search, w, |s, field, event, w, cx| {
            let Some(p) = &mut s.picker else { return };
            if field != &p.search {
                return;
            }
            match event {
                FieldEvent::Changed => {
                    let query = field.read(cx).text();
                    p.rows = cwd::choices(&p.path, &p.entries, query);
                    p.selected = if query.trim().is_empty() {
                        0
                    } else {
                        p.rows
                            .iter()
                            .position(|r| r.kind != Kind::Parent)
                            .unwrap_or(0)
                    };
                    p.scroll.reset(p.rows.len());
                    if !p.rows.is_empty() {
                        p.scroll.scroll_to_reveal_item(p.selected);
                    }
                    cx.notify();
                }
                FieldEvent::Submit => s.accept_directory(w, cx),
                FieldEvent::Cancel => {
                    s.picker = None;
                    s.focus_draft(w, cx);
                    cx.notify();
                }
            }
        });
        w.focus(&search.focus_handle(cx), cx);
        let rows = cwd::choices(&path, &entries, "");
        self.picker = Some(Picker {
            scroll: tauri_virtual_list_state(rows.len(), ListAlignment::Top, ui::list_spec()),
            rows,
            path,
            entries,
            selected: 0,
            search,
            _events: events,
        });
        cx.notify();
    }

    fn accept_directory(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.current_directory(cx).is_none() {
            return;
        }
        let Some(p) = &self.picker else { return };
        let Some(row) = p.rows.get(p.selected) else {
            return;
        };
        let action = if row.kind == Kind::File {
            DirectoryAction::Insert(row.path.clone())
        } else {
            DirectoryAction::Switch(row.path.clone(), row.kind != Kind::TypedPath)
        };
        self.picker_action(action, w, cx);
    }

    fn picker_action(
        &mut self,
        action: DirectoryAction<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            DirectoryAction::Hint(id, data) => {
                let _ = self
                    .host
                    .update(cx, |h, cx| h.hint(id.to_owned(), data, cx));
            }
            DirectoryAction::Highlight(path) => {
                if let Some(p) = &mut self.picker
                    && !p.rows.get(p.selected).is_some_and(|r| r.path == path)
                    && let Some(index) = p.rows.iter().position(|r| r.path == path)
                {
                    p.selected = index;
                    cx.notify();
                }
            }
            DirectoryAction::Browse(path) => self.browse(path, w, cx),
            DirectoryAction::Insert(path) => {
                if self.current_directory(cx).is_some()
                    && let Some(arg) = current_directory_shell_path_argument(&path)
                {
                    self.model.update(cx, |m, cx| {
                        if !m.is_visible() {
                            m.toggle_visible(cx);
                        }
                        m.append_active_text(&arg, true, cx);
                    });
                    self.picker = None;
                    self.focus_draft(w, cx);
                    cx.notify();
                }
            }
            DirectoryAction::Switch(path, explicit) => {
                let Some(p) = &self.picker else { return };
                let path = if explicit {
                    path
                } else {
                    match path.strip_prefix('~') {
                        Some("") => LOCAL.into(),
                        Some(tail) if tail.starts_with('/') => DemoFiles::path(LOCAL, &tail[1..]),
                        _ => DemoFiles::path(&p.path, &path),
                    }
                };
                self.directory_action(Action::Switch, path, w, cx);
            }
        }
    }

    fn directory_action(
        &mut self,
        action: Action,
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(origin) = self.current_directory(cx).cloned() else {
            return;
        };
        let Ok(done) = self.host.update(cx, |h, cx| {
            match action {
                Action::Switch => {
                    if let Err(key) =
                        h.change_file_terminal_directory(origin.session, &origin.node, &path, w, cx)
                    {
                        h.notice(key, cx);
                        return false;
                    }
                }
                Action::Copy => cx.write_to_clipboard(ClipboardItem::new_string(path)),
                Action::Files if origin.node == "local" => h.open_file_manager_at(Some(path), cx),
                Action::Files if h.node_allows_sftp(&origin.node) => {
                    h.present_files_at(&origin.node, Some(path), cx)
                }
                Action::Ide if h.node_allows_ide(&origin.node) => {
                    h.open_node_ide_at(&origin.node, Some(&path), w, cx)
                }
                Action::Files | Action::Ide => return false,
            }
            true
        }) else {
            return;
        };
        if done {
            self.picker = None;
            if matches!(action, Action::Copy) {
                self.focus_draft(w, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn directory_chip(&self, t: &ThemeTokens, cx: &Context<Self>) -> Option<AnyElement> {
        let current = self.directory.as_ref()?;
        let open = self.picker.is_some();
        let owner = cx.weak_entity();
        Some(
            select_anchor_probe(
                SelectAnchorId::TerminalCwdMenu,
                ui::directory_chip(t, cwd::chip_label(&current.path), open, false).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, cx| {
                        if open {
                            s.picker = None;
                            s.focus_draft(w, cx);
                            cx.notify();
                        } else if let Some(origin) = s.current_directory(cx) {
                            s.browse(origin.path.clone(), w, cx);
                        }
                        cx.stop_propagation();
                    }),
                ),
                move |chip, _, cx| {
                    let _ = owner.update(cx, |s, _| s.directory_chip_bounds = Some(chip.bounds));
                },
            )
            .into_any_element(),
        )
    }

    pub(super) fn anchor_directory_panel(&self, bar: Div, cx: &Context<Self>) -> AnyElement {
        if self.directory.is_none() {
            return bar.into_any_element();
        }
        let owner = cx.weak_entity();
        // Child probes run first, so both bounds refer to the same layout pass.
        select_anchor_probe(
            SelectAnchorId::TerminalCommandBar,
            bar,
            move |bar, _, cx| {
                let _ = owner.update(cx, |s, cx| {
                    if let Some(chip) = s.directory_chip_bounds.take() {
                        let left = ui::picker_left(chip, bar.bounds);
                        if s.directory_left != left {
                            s.directory_left = left;
                            if s.picker.is_some() {
                                cx.notify();
                            }
                        }
                    }
                });
            },
        )
        .into_any_element()
    }
    pub(super) fn directory_panel(
        &self,
        t: &ThemeTokens,
        i: &I18n,
        mono_font: SharedString,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.picker.as_ref()?;
        let origin = self.current_directory(cx)?;
        let remote = origin.node != "local";
        let (files, ide) = self
            .host
            .read_with(cx, |h, _| {
                (
                    !remote || h.node_allows_sftp(&origin.node),
                    remote && h.node_allows_ide(&origin.node),
                )
            })
            .ok()?;
        let mut trailing = Vec::new();
        for (action, glyph, key, visible) in [
            (
                Action::Switch,
                LucideIcon::Check,
                "terminal.cwd.switch_to_directory",
                p.path != origin.path,
            ),
            (
                Action::Copy,
                LucideIcon::Copy,
                "terminal.cwd.copy_path",
                true,
            ),
            if remote {
                (
                    Action::Files,
                    LucideIcon::Cloud,
                    "terminal.cwd.open_sftp",
                    files,
                )
            } else {
                (
                    Action::Files,
                    LucideIcon::FolderOpen,
                    "terminal.cwd.open_file_manager",
                    files,
                )
            },
            (
                Action::Ide,
                LucideIcon::FileCode,
                "terminal.cwd.open_ide",
                ide,
            ),
        ] {
            if !visible {
                continue;
            }
            let path = p.path.clone();
            let switch = matches!(action, Action::Switch);
            trailing.push(
                icon_button_with_tooltip(
                    t,
                    glyph.path(),
                    12.,
                    rgb(if switch { t.ui.accent } else { t.ui.text_muted }),
                    ui::action_options(t, switch),
                    i.t(key),
                    key,
                    true,
                    cx.listener(move |s, _, w, cx| {
                        s.directory_action(action, path.clone(), w, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element(),
            );
        }
        let context = ui::context_row(t, mono_font.clone(), p.path.clone(), trailing);
        let body = if p.rows.is_empty() {
            ui::directory_message(
                t,
                icon(LucideIcon::Folder, t),
                i.t("terminal.cwd.no_directories"),
            )
        } else {
            let owner = cx.entity();
            let tokens = *t;
            let i18n = i.clone();
            ui::directory_list(
                p.scroll.clone(),
                ui::list_spec(),
                p.rows.len(),
                move |index, cx| {
                    owner.update(cx, |s, cx| {
                        let Some(p) = &s.picker else {
                            return div().into_any_element();
                        };
                        let Some(entry) = p.rows.get(index).cloned() else {
                            return div().into_any_element();
                        };
                        ui::directory_entry(
                            &tokens,
                            &i18n,
                            mono_font.clone(),
                            entry,
                            index == p.selected,
                            Self::picker_action,
                            cx,
                        )
                    })
                },
            )
        };
        Some(
            ui::directory_panel(
                t,
                self.directory_left,
                p.search.clone().into_any_element(),
                Some(context),
                body,
            )
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.picker = None;
                cx.notify();
            }))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                let Some(p) = &mut s.picker else { return };
                match e.keystroke.key.as_str() {
                    "up" => p.selected = p.selected.saturating_sub(1),
                    "down" => p.selected = (p.selected + 1).min(p.rows.len().saturating_sub(1)),
                    _ => return,
                }
                if !p.rows.is_empty() {
                    p.scroll.scroll_to_reveal_item(p.selected);
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .into_any_element(),
        )
    }
}

fn icon(glyph: LucideIcon, t: &ThemeTokens) -> AnyElement {
    svg()
        .path(glyph.path())
        .size(px(13.))
        .text_color(rgb(t.ui.text_muted))
        .into_any_element()
}
