use super::{TerminalView, TerminalViewEvent};
use crate::{
    context_menu::{MenuBody, WIDTH, portal},
    selection::{TerminalGridPoint, TerminalSelection, TerminalSelectionMode},
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::context_menu::*;
use oxideterm_i18n::I18n;

pub(super) struct Menu {
    pub edit: bool,
    pub position: Point<Pixels>,
    pub link: Option<String>,
}
impl TerminalView {
    pub fn configure_menu(&mut self, i: &I18n, ai: bool) {
        self.menu_ai = ai;
        self.menu_locale = Some(i.clone());
    }
    pub(super) fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }
    fn all_cells(&self) -> TerminalSelection {
        let anchor = TerminalGridPoint {
            line: -(self.snapshot.scrollback_lines as i32),
            col: 0,
        };
        let head = TerminalGridPoint {
            line: self.size.rows.saturating_sub(1) as i32,
            col: self.size.cols.saturating_sub(1),
        };
        TerminalSelection {
            anchor,
            head,
            mode: if anchor == head {
                TerminalSelectionMode::Semantic
            } else {
                TerminalSelectionMode::Simple
            },
        }
    }
    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.set_selection(Some(self.all_cells()));
        cx.notify();
    }
    pub(super) fn copy_all(&self, cx: &mut App) {
        if let Some(text) = self.text_for_selection(self.all_cells()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
    pub(super) fn edit_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.menu
            && m.edit != open
        {
            m.edit = open;
            cx.notify();
        }
    }
    pub(super) fn render_menu(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let i = self.menu_locale.as_ref()?;
        let t = &self.theme.tokens;
        let copy = i.t("terminal.command_selection.copy");
        let paste = i.t("terminal.paste.paste");
        let all = i.t("settings_view.keybindings.actions.terminal.selectAll");
        let edit = i.t("terminal.command_selection.copy_edit_submenu");
        let ai = i.t("terminal.command_selection.send_to_ai");
        let find = i.t("terminal.command_selection.find");
        let clear = i.t("terminal.command_selection.clear_screen");
        let link = m
            .link
            .as_ref()
            .map(|_| i.t("terminal.command_selection.open_link"));
        let labels = [&copy, &paste, &all, &edit, &ai, &find, &clear];
        let width = oxideterm_gpui_ui::estimate_menu_width(
            t,
            WIDTH,
            320.,
            true,
            labels
                .iter()
                .copied()
                .chain(link.iter())
                .map(String::as_str),
        );
        let rh = context_menu_item_height_estimate(t);
        let sep = context_menu_separator_height_estimate(t);
        let height = rh * (labels.len() + usize::from(link.is_some())) as f32
            + sep * if link.is_some() { 3. } else { 2. }
            + 2. * t.metrics.ui_menu_padding;
        let size = w.viewport_size();
        let pos = clamp_context_menu_position(
            m.position.x.into(),
            m.position.y.into(),
            size.width.into(),
            size.height.into(),
            width,
            height,
            8.,
        );
        let item = |icon: &'static str,
                    label: String,
                    disabled: bool,
                    action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let row = context_menu_item_with_icon(t, icon, label, false, disabled).w_full();
            context_menu_action(
                row,
                disabled,
                false,
                cx.listener(move |v, _: &MouseDownEvent, w, cx| {
                    action(v, w, cx);
                    v.dismiss_menu(cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
        };
        let main = |id: &'static str,
                    icon: &'static str,
                    label: String,
                    disabled: bool,
                    action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            div()
                .id(id)
                .w_full()
                .on_hover(cx.listener(|v, over: &bool, _, cx| {
                    if *over {
                        v.edit_menu(false, cx);
                    }
                }))
                .child(item(icon, label, disabled, action))
                .into_any_element()
        };
        let no_selection = !self.selection.is_some_and(|s| !s.is_empty());
        let submenu = m.edit.then(|| {
            let copy_all = i.t("settings_view.keybindings.actions.terminal.copyAll");
            let fill = i.t("terminal.command_selection.fill_command_bar");
            let sub_width = oxideterm_gpui_ui::estimate_menu_width(
                t,
                WIDTH,
                360.,
                true,
                [copy_all.as_str(), fill.as_str()],
            );
            let anchor = place_context_submenu(
                pos,
                width,
                t.metrics.ui_menu_padding + 3. * rh + if link.is_some() { rh + sep } else { 0. },
                sub_width,
                2. * rh + sep + 2. * t.metrics.ui_menu_padding,
                size.width.into(),
                size.height.into(),
                8.,
            );
            let sub = context_menu_sub_content(t)
                .w(px(sub_width))
                .child(item("lucide/copy.svg", copy_all, false, |v, _, cx| {
                    v.copy_all(cx)
                }))
                .child(context_menu_separator(t))
                .child(item(
                    "lucide/terminal.svg",
                    fill,
                    no_selection,
                    |_, _, cx| cx.emit(TerminalViewEvent::FillCommandBar),
                ));
            anchored()
                .anchor(Anchor::TopLeft)
                .position(point(px(anchor.x), px(anchor.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(context_menu_event_boundary(sub))
                .into_any_element()
        });
        let body = MenuBody {
            link: link.map(|label| {
                main(
                    "terminal-menu-open-link",
                    "lucide/external-link.svg",
                    label,
                    false,
                    |v, _, cx| {
                        if let Some(url) = v.menu.as_mut().and_then(|m| m.link.take()) {
                            cx.emit(TerminalViewEvent::OpenUrl(url));
                        }
                    },
                )
            }),
            copy: main(
                "terminal-menu-copy",
                "lucide/copy.svg",
                copy,
                no_selection,
                |v, _, cx| {
                    if let Some(text) = v.selected_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                },
            ),
            paste: main(
                "terminal-menu-paste",
                "lucide/file-text.svg",
                paste,
                false,
                |v, _, cx| v.read_clipboard_for_paste(cx),
            ),
            select_all: main(
                "terminal-menu-select-all",
                "lucide/check-square.svg",
                all,
                false,
                |v, _, cx| v.select_all(cx),
            ),
            edit: Some(crate::context_menu::submenu_trigger(
                t,
                "terminal-menu-sub-copy-edit",
                "lucide/pencil.svg",
                edit,
                m.edit,
                false,
                |v, cx| v.edit_menu(true, cx),
                cx,
            )),
            ai: Some(main(
                "terminal-menu-send-ai",
                "lucide/sparkles.svg",
                ai,
                no_selection || !self.menu_ai,
                |_, _, cx| cx.emit(TerminalViewEvent::ComposeSelection),
            )),
            find: main(
                "terminal-menu-find",
                "lucide/search.svg",
                find,
                false,
                |v, w, cx| {
                    if let Some(i) = v.menu_locale.clone() {
                        v.open_search(&i, w, cx);
                    }
                },
            ),
            clear: main(
                "terminal-menu-clear",
                "lucide/rotate-ccw.svg",
                clear,
                false,
                |v, _, cx| {
                    v.clear_selection(cx);
                    v.emulator.get_mut().clear_buffer();
                    v.publish_snapshot(true, cx);
                    v.refresh_search(cx);
                },
            ),
            commands: None,
            session: None,
            encoding: None,
        }
        .render(t, width);
        Some(portal(
            t,
            point(px(pos.x), px(pos.y)),
            body,
            submenu,
            true,
            Self::dismiss_menu,
            cx,
        ))
    }
}
