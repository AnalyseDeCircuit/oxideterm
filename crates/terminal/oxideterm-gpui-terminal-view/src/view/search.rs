use crate::search_bar::{TerminalSearchAction, TerminalSearchBar};
use gpui::{prelude::*, *};
use oxideterm_gpui_editor::{EditorContextMenuLabels, TextEditorView};
use oxideterm_i18n::I18n;
use oxideterm_terminal_emulator::{
    TerminalSearchMatch,
    search::scrollback::{TerminalSearchOptions, TerminalSearchQuery},
};
use std::{sync::Arc, time::Duration};

use super::TerminalView;

pub(super) struct PaneSearch {
    editor: Entity<TextEditorView>,
    _subscription: Subscription,
    version: u64,
    i18n: I18n,
    options: TerminalSearchOptions,
    query: Option<TerminalSearchQuery>,
    invalid: bool,
    visible: bool,
    refresh_pending: bool,
    task: Option<Task<()>>,
    pub(super) matches: Arc<[TerminalSearchMatch]>,
    pub(super) selected: Option<usize>,
}

impl TerminalView {
    pub fn open_search(&mut self, i18n: &I18n, w: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            let editor = TextEditorView::new_search_input(
                "",
                &self.theme.tokens,
                i18n.t("search.placeholder"),
                EditorContextMenuLabels {
                    copy: i18n.t("menu.copy"),
                    cut: i18n.t("fileManager.cut"),
                    paste: i18n.t("menu.paste"),
                    select_all: i18n.t("fileManager.selectAll"),
                },
                cx,
            );
            let subscription = cx.observe(&editor, |view, editor, cx| {
                let Some(s) = &mut view.search else { return };
                let revision = editor.read(cx).buffer().version();
                if s.visible && s.version != revision {
                    s.version = revision;
                    view.change_search(cx);
                }
            });
            self.search = Some(PaneSearch {
                version: editor.read(cx).buffer().version(),
                editor,
                _subscription: subscription,
                i18n: i18n.clone(),
                options: Default::default(),
                query: None,
                visible: false,
                invalid: false,
                refresh_pending: false,
                task: None,
                matches: Arc::default(),
                selected: None,
            });
        }
        let s = self.search.as_mut().unwrap();
        s.i18n = i18n.clone();
        w.focus(&s.editor.read(cx).focus_handle(cx), cx);
        s.editor.update(cx, |editor, cx| editor.select_all(cx));
        if !s.visible {
            s.visible = true;
            self.change_search(cx);
        }
    }

    pub fn search_focused(&self, w: &Window, cx: &App) -> bool {
        self.search
            .as_ref()
            .is_some_and(|s| s.visible && s.editor.read(cx).focus_handle(cx).is_focused(w))
    }

    pub fn search_visible(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.visible)
    }

    pub fn close_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.search {
            s.visible = false;
            s.task = None;
            s.query = None;
            s.matches = Arc::default();
            s.selected = None;
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn refresh_search_style(&self, cx: &mut Context<Self>) {
        if let Some(s) = &self.search {
            let t = &self.theme.tokens;
            s.editor.update(cx, |editor, cx| {
                editor.apply_runtime_settings(
                    t,
                    t.metrics.font_family.into(),
                    t.metrics.ui_text_sm,
                    1.5,
                    false,
                    false,
                    cx,
                )
            });
        }
    }

    fn change_search(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.search else { return };
        let text = s.editor.read(cx).buffer().text();
        s.task = None;
        s.matches = Arc::default();
        s.selected = None;
        s.refresh_pending = false;
        let compiled = (!text.is_empty())
            .then(|| TerminalSearchQuery::new(&text, s.options))
            .transpose();
        // This portable grid is borrowed on the UI thread. Only the desktop
        // pane has a background search source; WASM rejects advanced syntax
        // at compile time, and native users of this view must not run it here.
        s.query = compiled.ok().flatten().filter(|query| !query.is_advanced());
        s.invalid = !text.is_empty() && s.query.is_none();
        self.refresh_search(cx);
        cx.notify();
    }

    pub(super) fn refresh_search(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.search else { return };
        let Some(query) = s.query.as_ref() else {
            return;
        };
        if s.task.is_some() {
            s.refresh_pending = true;
            return;
        }
        let query = query.clone();
        s.task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(45))
                .await;
            let Ok(mut scan) = view.update(cx, |v, _| {
                v.search.as_mut().unwrap().refresh_pending = false;
                v.emulator.borrow().begin_search(&query)
            }) else {
                return;
            };
            loop {
                let Ok(done) = view.read_with(cx, |v, _| {
                    let emu = v.emulator.borrow();
                    let start = Instant::now();
                    loop {
                        if emu.advance_search(&mut scan) {
                            break true;
                        }
                        if start.elapsed() >= Duration::from_millis(3) {
                            break false;
                        }
                    }
                }) else {
                    return;
                };
                if done {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;
            }
            let _ = view.update(cx, |v, cx| {
                let matches = v.emulator.borrow().finish_search(scan);
                let s = v.search.as_mut().unwrap();
                let first = s.selected.is_none();
                s.selected =
                    (!matches.is_empty()).then(|| s.selected.unwrap_or(0).min(matches.len() - 1));
                s.matches = matches.into();
                s.task = None;
                let pending = s.refresh_pending;
                if first {
                    v.reveal_search_hit(cx);
                }
                if pending {
                    v.refresh_search(cx);
                }
                cx.notify();
            });
        }));
    }

    fn reveal_search_hit(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.search else { return };
        let Some(hit) = s.selected.and_then(|i| s.matches.get(i)) else {
            return;
        };
        let top = -(self.snapshot.display_offset as i32);
        let bottom = top + self.size.rows as i32 - 1;
        let last = hit.ranges.last().map_or(hit.line, |r| r.line);
        let delta = if hit.line < top {
            top - hit.line
        } else if last > bottom {
            (bottom - last).max(top - hit.line)
        } else {
            0
        };
        if delta != 0 {
            self.scroll_grid(delta, cx);
        }
    }

    fn navigate_search(&mut self, next: bool, cx: &mut Context<Self>) {
        let Some(s) = &mut self.search else { return };
        let n = s.matches.len();
        let Some(i) = s.selected.filter(|_| n > 0) else {
            return;
        };
        s.selected = Some(if next { (i + 1) % n } else { (i + n - 1) % n });
        self.reveal_search_hit(cx);
        cx.notify();
    }

    pub(super) fn search_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.search.as_ref().filter(|s| s.visible)?;
        let panel = TerminalSearchBar {
            id: cx.entity_id().as_u64(),
            tokens: &self.theme.tokens,
            i18n: &s.i18n,
            editor: s.editor.clone(),
            visible: s.visible,
            options: s.options,
            has_query: s.query.is_some() || s.invalid,
            invalid_pattern: s.invalid,
            pending: s.task.is_some(),
            match_count: s.matches.len(),
            active_match: s.selected,
        }
        .render(cx, Self::search_action);
        Some(
            div()
                .absolute()
                .inset_0()
                .capture_key_down(cx.listener(|v, event: &KeyDownEvent, w, cx| {
                    let Some(s) = v.search.as_ref().filter(|s| s.visible) else {
                        return;
                    };
                    if s.editor
                        .update(cx, |ed, cx| ed.marked_text_range(w, cx).is_some())
                    {
                        return;
                    }
                    if let Some(action) = TerminalSearchAction::for_key(event) {
                        v.search_action(action, w, cx);
                        cx.stop_propagation();
                        w.prevent_default();
                    }
                }))
                .child(panel)
                .into_any_element(),
        )
    }

    fn search_action(
        &mut self,
        action: TerminalSearchAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.search.as_mut().filter(|s| s.visible) else {
            return;
        };
        match action {
            TerminalSearchAction::Focus => {}
            TerminalSearchAction::Toggle(toggle) => {
                toggle(&mut s.options);
                w.focus(&s.editor.read(cx).focus_handle(cx), cx);
                self.change_search(cx);
            }
            TerminalSearchAction::Navigate(next) => {
                w.focus(&s.editor.read(cx).focus_handle(cx), cx);
                self.navigate_search(next, cx);
            }
            TerminalSearchAction::Close => self.close_search(w, cx),
            TerminalSearchAction::ReturnToTerminal => w.focus(&self.focus, cx),
        }
    }
}
