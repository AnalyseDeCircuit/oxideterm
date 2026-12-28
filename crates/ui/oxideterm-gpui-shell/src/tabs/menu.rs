use super::{TabColor, tab_is_renamable};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{context_menu::*, modal::TAURI_POPOVER_LAYER_PRIORITY};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::{SplitDirection, TabId, TabKind, TerminalSessionId};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Rename,
    Edit,
    SetColor(Option<TabColor>),
    DuplicateTerminal,
    NewTerminalInGroup,
    MoveGroup,
    Detach,
    Return,
    Terminal(TerminalSessionId),
    NewTerminal,
    Sftp,
    Ide,
    Forwards,
    DrillIn,
    Disconnect,
    CloseTerminals,
    Sidebar,
    Merge(TabId, SplitDirection),
    Close,
    Others,
    Right,
    All,
}

pub struct Options {
    pub kind: TabKind,
    pub color: Option<TabColor>,
    pub actions: Vec<Command>,
    pub terminals: Vec<(TerminalSessionId, bool)>,
    pub active_merge: Option<TabId>,
    pub merge_targets: Vec<(TabId, String)>,
    pub visible: Vec<TabId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SubmenuKind {
    Color,
    Session,
    Layout,
    Merge(SplitDirection),
    CloseMore,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Choice {
    Run(Command),
    Submenu(SubmenuKind),
}

struct Row {
    label: String,
    icon: &'static str,
    choice: Choice,
    separator: bool,
    active: bool,
}

struct SubmenuItem {
    label: String,
    icon: Option<&'static str>,
    swatch: Option<TabColor>,
    command: Command,
    separator: bool,
    active: bool,
}

impl Options {
    fn is_danger(cmd: Command) -> bool {
        matches!(
            cmd,
            Command::Disconnect | Command::CloseTerminals | Command::Close | Command::All
        )
    }

    fn debug_selector_for_command(cmd: Command) -> Option<&'static str> {
        match cmd {
            Command::Rename => Some("tab-context-menu-rename"),
            Command::Edit => Some("tab-context-menu-edit-connection"),
            Command::Detach | Command::Return => Some("tab-context-menu-detach"),
            _ => None,
        }
    }

    fn debug_selector_for_choice(choice: Choice) -> Option<&'static str> {
        match choice {
            Choice::Run(cmd) => Self::debug_selector_for_command(cmd),
            Choice::Submenu(SubmenuKind::Color) => Some("tab-context-menu-color"),
            Choice::Submenu(SubmenuKind::Session) => Some("tab-context-menu-session"),
            Choice::Submenu(SubmenuKind::Layout) => Some("tab-context-menu-layout"),
            Choice::Submenu(SubmenuKind::Merge(SplitDirection::Horizontal)) => {
                Some("tab-context-menu-merge-horizontal")
            }
            Choice::Submenu(SubmenuKind::Merge(SplitDirection::Vertical)) => {
                Some("tab-context-menu-merge-vertical")
            }
            Choice::Submenu(SubmenuKind::CloseMore) => Some("tab-context-menu-close-more"),
        }
    }

    fn single_merge_target(&self) -> Option<TabId> {
        self.active_merge
            .or_else(|| (self.merge_targets.len() == 1).then(|| self.merge_targets[0].0))
    }

    fn needs_multi_target_merge(&self) -> bool {
        self.active_merge.is_none() && self.merge_targets.len() > 1
    }

    fn push_submenu_item(
        items: &mut Vec<SubmenuItem>,
        label: String,
        icon: &'static str,
        command: Command,
        separator: bool,
        active: bool,
    ) {
        items.push(SubmenuItem {
            label,
            icon: Some(icon),
            swatch: None,
            command,
            separator,
            active,
        });
    }

    fn color_items(&self, i: &I18n) -> Vec<SubmenuItem> {
        let mut items = Vec::with_capacity(TabColor::ALL.len() + 1);
        items.push(SubmenuItem {
            label: i.t("tabbar.tab_color_none"),
            icon: Some("lucide/circle.svg"),
            swatch: None,
            command: Command::SetColor(None),
            separator: false,
            active: self.color.is_none(),
        });
        for (index, color) in TabColor::ALL.into_iter().enumerate() {
            let active = self.color == Some(color);
            items.push(SubmenuItem {
                label: i.t(color.label_key()),
                icon: None,
                swatch: Some(color),
                // Clicking the already-selected color toggles the tag back off.
                command: if active {
                    Command::SetColor(None)
                } else {
                    Command::SetColor(Some(color))
                },
                separator: index == 0,
                active,
            });
        }
        items
    }

    fn session_items(&self, i: &I18n) -> Vec<SubmenuItem> {
        use Command::*;
        let mut items = Vec::new();

        for (cmd, key, icon) in [
            (
                NewTerminal,
                "sessions.tree.actions.new_terminal",
                "lucide/plus.svg",
            ),
            (
                DuplicateTerminal,
                "tabbar.duplicate_terminal",
                "lucide/copy.svg",
            ),
        ] {
            if self.actions.contains(&cmd) {
                Self::push_submenu_item(&mut items, i.t(key), icon, cmd, false, false);
            }
        }

        let had_terminal_actions = !items.is_empty();
        let mut first_tool = true;
        for (cmd, key, icon) in [
            (Sftp, "sessions.tree.actions.sftp", "lucide/folder-open.svg"),
            (Ide, "settings_view.tabs.ide", "lucide/code-2.svg"),
            (
                Forwards,
                "sessions.tree.actions.port_forwarding",
                "lucide/arrow-left-right.svg",
            ),
            (
                DrillIn,
                "sessions.tree.actions.drill_in",
                "lucide/arrow-down-right.svg",
            ),
        ] {
            if self.actions.contains(&cmd) {
                Self::push_submenu_item(
                    &mut items,
                    i.t(key),
                    icon,
                    cmd,
                    had_terminal_actions && first_tool,
                    false,
                );
                first_tool = false;
            }
        }

        // Skip listing a lone terminal when right-clicking that very terminal tab.
        let show_terminal_list =
            self.terminals.len() > 1 || self.terminals.iter().any(|(_, active)| !*active);
        if show_terminal_list {
            let had_preceding = !items.is_empty();
            for (index, (session, active)) in self.terminals.iter().enumerate() {
                Self::push_submenu_item(
                    &mut items,
                    i.t("sessions.tree.terminal")
                        .replace("{{number}}", &(index + 1).to_string()),
                    "lucide/terminal.svg",
                    Terminal(*session),
                    had_preceding && index == 0,
                    *active,
                );
            }
        }

        items
    }

    fn layout_items(&self, i: &I18n) -> Vec<SubmenuItem> {
        use Command::*;
        let mut items = Vec::new();

        if let Some(target) = self.single_merge_target() {
            for (dir, icon, key) in [
                (
                    SplitDirection::Horizontal,
                    "lucide/square-split-horizontal.svg",
                    "tabbar.split_into_active_horizontal",
                ),
                (
                    SplitDirection::Vertical,
                    "lucide/square-split-vertical.svg",
                    "tabbar.split_into_active_vertical",
                ),
            ] {
                Self::push_submenu_item(
                    &mut items,
                    i.t(key),
                    icon,
                    Merge(target, dir),
                    false,
                    false,
                );
            }
        }

        let had_merge = !items.is_empty();
        let mut first_window = true;
        for (cmd, key, icon) in [
            (
                NewTerminalInGroup,
                "tabbar.new_terminal_in_group",
                "lucide/terminal.svg",
            ),
            (
                MoveGroup,
                "tabbar.move_group",
                "lucide/arrow-left-right.svg",
            ),
            (
                Detach,
                "tabbar.detach_to_window",
                "lucide/external-link.svg",
            ),
            (
                Return,
                "tabbar.return_to_main_window",
                "lucide/arrow-left-right.svg",
            ),
        ] {
            if self.actions.contains(&cmd) {
                Self::push_submenu_item(
                    &mut items,
                    i.t(key),
                    icon,
                    cmd,
                    had_merge && first_window,
                    false,
                );
                first_window = false;
            }
        }

        items
    }

    fn close_more_items(&self, tab: TabId, i: &I18n) -> Vec<SubmenuItem> {
        use Command::*;
        let mut items = Vec::new();

        if self.visible.contains(&tab) && self.visible.len() > 1 {
            Self::push_submenu_item(
                &mut items,
                i.t("tabbar.close_other_tabs"),
                "lucide/x.svg",
                Others,
                false,
                false,
            );
            if self.visible.last() != Some(&tab) {
                Self::push_submenu_item(
                    &mut items,
                    i.t("tabbar.close_tabs_to_right"),
                    "lucide/arrow-right.svg",
                    Right,
                    false,
                    false,
                );
            }
            let sep = !items.is_empty();
            Self::push_submenu_item(
                &mut items,
                i.t("tabbar.close_all_tabs"),
                "lucide/x.svg",
                All,
                sep,
                false,
            );
        }

        if self.actions.contains(&CloseTerminals) {
            let sep = !items.is_empty() && !self.visible.contains(&tab);
            Self::push_submenu_item(
                &mut items,
                i.t("tabbar.close_terminals"),
                "lucide/terminal.svg",
                CloseTerminals,
                sep,
                false,
            );
        }

        items
    }

    fn submenu_items(&self, kind: SubmenuKind, tab: TabId, i: &I18n) -> Vec<SubmenuItem> {
        match kind {
            SubmenuKind::Color => self.color_items(i),
            SubmenuKind::Session => self.session_items(i),
            SubmenuKind::Layout => self.layout_items(i),
            SubmenuKind::Merge(dir) => self
                .merge_targets
                .iter()
                .map(|(target, title)| SubmenuItem {
                    label: title.clone(),
                    icon: None,
                    swatch: None,
                    command: Command::Merge(*target, dir),
                    separator: false,
                    active: false,
                })
                .collect(),
            SubmenuKind::CloseMore => self.close_more_items(tab, i),
        }
    }

    fn rows(&self, tab: TabId, i: &I18n) -> Vec<Row> {
        use Command::*;
        let mut rows = Vec::new();
        let mut row = |label: String, icon, choice, separator, active| {
            rows.push(Row {
                label,
                icon,
                choice,
                separator,
                active,
            });
        };

        if tab_is_renamable(&self.kind) {
            row(
                i.t("tabbar.rename_tab"),
                "lucide/pencil.svg",
                Choice::Run(Rename),
                false,
                false,
            );
        }
        if self.actions.contains(&Edit) {
            row(
                i.t("tabbar.edit_connection"),
                "lucide/settings.svg",
                Choice::Run(Edit),
                false,
                false,
            );
        }
        if !matches!(self.kind, TabKind::Onboarding) {
            row(
                i.t("tabbar.tab_color"),
                "lucide/circle.svg",
                Choice::Submenu(SubmenuKind::Color),
                false,
                self.color.is_some(),
            );
        }

        let mut first_middle = true;
        let session_items = self.session_items(i);
        if session_items.len() == 1 {
            let item = &session_items[0];
            row(
                item.label.clone(),
                item.icon.unwrap_or("lucide/terminal.svg"),
                Choice::Run(item.command),
                first_middle,
                item.active,
            );
            first_middle = false;
        } else if session_items.len() > 1 {
            row(
                i.t("tabbar.session_submenu"),
                "lucide/server.svg",
                Choice::Submenu(SubmenuKind::Session),
                first_middle,
                false,
            );
            first_middle = false;
        }

        let layout_items = self.layout_items(i);
        if layout_items.len() == 1 {
            let item = &layout_items[0];
            row(
                item.label.clone(),
                item.icon.unwrap_or("lucide/square-split-horizontal.svg"),
                Choice::Run(item.command),
                first_middle,
                item.active,
            );
            first_middle = false;
        } else if layout_items.len() > 1 {
            row(
                i.t("tabbar.layout_submenu"),
                "lucide/square-split-horizontal.svg",
                Choice::Submenu(SubmenuKind::Layout),
                first_middle,
                false,
            );
            first_middle = false;
        }

        if self.needs_multi_target_merge() {
            for (dir, icon, key) in [
                (
                    SplitDirection::Horizontal,
                    "lucide/square-split-horizontal.svg",
                    "tabbar.merge_side_by_side_into",
                ),
                (
                    SplitDirection::Vertical,
                    "lucide/square-split-vertical.svg",
                    "tabbar.merge_stacked_into",
                ),
            ] {
                row(
                    i.t(key),
                    icon,
                    Choice::Submenu(SubmenuKind::Merge(dir)),
                    first_middle,
                    false,
                );
                first_middle = false;
            }
        }

        if self.actions.contains(&Sidebar) {
            row(
                i.t("tabbar.switch_to_sidebar"),
                "lucide/panel-left.svg",
                Choice::Run(Sidebar),
                first_middle,
                false,
            );
        }

        let mut close_section_separated = true;
        if self.actions.contains(&Disconnect) {
            row(
                i.t("sessions.tree.actions.disconnect"),
                "lucide/wifi-off.svg",
                Choice::Run(Disconnect),
                close_section_separated,
                false,
            );
            close_section_separated = false;
        }

        row(
            i.t("tabbar.close_tab"),
            "lucide/x.svg",
            Choice::Run(Close),
            close_section_separated,
            false,
        );

        let close_more = self.close_more_items(tab, i);
        if close_more.len() == 1 {
            let item = &close_more[0];
            row(
                item.label.clone(),
                item.icon.unwrap_or("lucide/x.svg"),
                Choice::Run(item.command),
                false,
                false,
            );
        } else if close_more.len() > 1 {
            row(
                i.t("tabbar.close_more_submenu"),
                "lucide/x.svg",
                Choice::Submenu(SubmenuKind::CloseMore),
                false,
                false,
            );
        }

        if let Some(first) = rows.first_mut() {
            first.separator = false;
        }
        rows
    }

    fn contains_command(&self, tab: TabId, i: &I18n, cmd: Command) -> bool {
        let rows = self.rows(tab, i);
        rows.iter().any(|row| match row.choice {
            Choice::Run(run_cmd) => run_cmd == cmd,
            Choice::Submenu(kind) => self
                .submenu_items(kind, tab, i)
                .iter()
                .any(|item| item.command == cmd),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{BrowserOverlayPlacement, CONTEXT_SUBMENU_OVERLAP, place_context_submenu};

    #[test]
    fn tab_context_merge_submenu_placement_flips_left_and_clamps_bottom() {
        let normal = place_context_submenu(
            BrowserOverlayPlacement { x: 120.0, y: 80.0 },
            228.0,
            64.0,
            200.0,
            120.0,
            1200.0,
            800.0,
            8.0,
        );
        assert_eq!(normal.x, 120.0 + 228.0 - CONTEXT_SUBMENU_OVERLAP);
        assert_eq!(normal.y, 144.0);

        // Near the right and bottom viewport edges, flip to the left of the
        // parent menu and clamp vertically within the viewport margin.
        let flipped = place_context_submenu(
            BrowserOverlayPlacement { x: 940.0, y: 680.0 },
            228.0,
            96.0,
            200.0,
            160.0,
            1200.0,
            800.0,
            8.0,
        );
        assert_eq!(flipped.x, 940.0 - 200.0 + CONTEXT_SUBMENU_OVERLAP);
        assert_eq!(flipped.y, 800.0 - 160.0 - 8.0);
    }
}

type Dispatch = Rc<dyn Fn(Option<Command>, Modifiers, &mut Window, &mut App)>;

pub struct TabMenu {
    tab: TabId,
    position: Point<Pixels>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    selected: usize,
    sub: Option<(SubmenuKind, usize)>,
    scroll: ScrollHandle,
    sub_scroll: ScrollHandle,
    dispatch: Dispatch,
    frame: Rc<dyn Fn(&App) -> Option<(ThemeTokens, I18n, Options)>>,
}

impl TabMenu {
    pub fn open(
        tab: TabId,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut App,
        frame: impl Fn(&App) -> Option<(ThemeTokens, I18n, Options)> + 'static,
        dispatch: impl Fn(Option<Command>, Modifiers, &mut Window, &mut App) + 'static,
    ) -> Entity<Self> {
        let previous = w.focused(cx);
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        cx.new(|_| Self {
            tab,
            position,
            focus,
            previous,
            selected: 0,
            sub: None,
            scroll: ScrollHandle::new(),
            sub_scroll: ScrollHandle::new(),
            dispatch: Rc::new(dispatch),
            frame: Rc::new(frame),
        })
    }

    fn finish(&self, cmd: Option<Command>, mods: Modifiers, w: &mut Window, cx: &mut App) {
        if let Some(previous) = &self.previous {
            w.focus(previous, cx);
        }
        let cmd = cmd.filter(|cmd| {
            (self.frame)(cx).is_some_and(|(_, i, opts)| opts.contains_command(self.tab, &i, *cmd))
        });
        (self.dispatch)(cmd, mods, w, cx);
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        w.prevent_default();
        let Some((_, i, opts)) = (self.frame)(cx) else {
            self.finish(None, e.keystroke.modifiers, w, cx);
            return;
        };
        let rows = opts.rows(self.tab, &i);
        let key = e.keystroke.key.as_str();
        if let Some((kind, index)) = self.sub {
            let items = opts.submenu_items(kind, self.tab, &i);
            let n = items.len();
            let index = index.min(n.saturating_sub(1));
            match key {
                "left" | "arrowleft" | "escape" => self.sub = None,
                "enter" | "space" | " " => {
                    if let Some(item) = items.get(index) {
                        self.finish(Some(item.command), e.keystroke.modifiers, w, cx);
                        return;
                    }
                }
                "tab" => {
                    self.finish(None, e.keystroke.modifiers, w, cx);
                    return;
                }
                _ => {
                    if let Some(next) = step(key, index, n) {
                        self.sub = Some((kind, next));
                        self.sub_scroll.scroll_to_item(next);
                    }
                }
            }
        } else {
            self.selected = self.selected.min(rows.len().saturating_sub(1));
            match key {
                "escape" | "tab" => {
                    self.finish(None, e.keystroke.modifiers, w, cx);
                    return;
                }
                "right" | "arrowright" | "enter" | "space" | " " => {
                    if let Some(r) = rows.get(self.selected) {
                        match r.choice {
                            Choice::Run(cmd) if !matches!(key, "right" | "arrowright") => {
                                self.finish(Some(cmd), e.keystroke.modifiers, w, cx);
                                return;
                            }
                            Choice::Submenu(kind) => {
                                self.sub = Some((kind, 0));
                                self.sub_scroll.scroll_to_item(0);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {
                    if let Some(next) = step(key, self.selected, rows.len()) {
                        self.selected = next;
                        self.scroll.scroll_to_item(next);
                    }
                }
            }
        }
        cx.notify();
    }
}

fn step(key: &str, index: usize, n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match key {
        "up" | "arrowup" => (index + n - 1) % n,
        "down" | "arrowdown" => (index + 1) % n,
        "home" => 0,
        "end" => n - 1,
        _ => return None,
    })
}

impl Render for TabMenu {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((t, i, opts)) = (self.frame)(cx) else {
            return div().into_any_element();
        };
        let rows = opts.rows(self.tab, &i);
        let viewport = w.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let margin = 8.;
        let max_h = (vh - 2. * margin).max(1.);
        let width = oxideterm_gpui_ui::estimate_menu_width(
            &t,
            212.,
            340.,
            true,
            rows.iter().map(|r| r.label.as_str()),
        )
        .min((vw - 2. * margin).max(1.));
        let rh = context_menu_item_height_estimate(&t);
        let sep = context_menu_separator_height_estimate(&t);
        let height = (rows.len() as f32 * rh
            + rows.iter().filter(|r| r.separator).count() as f32 * sep
            + 2. * t.metrics.ui_menu_padding)
            .min(max_h);
        let pos = clamp_context_menu_position(
            f32::from(self.position.x),
            f32::from(self.position.y),
            vw,
            vh,
            width,
            height,
            margin,
        );
        let mut menu = context_menu_content(&t)
            .w(px(width))
            .id("tab-context-menu-content")
            .max_h(px(max_h))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let mut y = t.metrics.ui_menu_padding + f32::from(self.scroll.offset().y);
        let mut submenu = None;
        for (index, r) in rows.into_iter().enumerate() {
            let choice = r.choice;
            if r.separator {
                y += sep;
            }
            if let Choice::Submenu(kind) = choice
                && self.sub.is_some_and(|(s, _)| s == kind)
            {
                submenu = Some((kind, y));
            }
            let owner = cx.weak_entity();
            let danger = matches!(choice, Choice::Run(cmd) if Options::is_danger(cmd));
            let row = context_menu_item_with_icon(&t, r.icon, r.label.clone(), danger, false)
                .id(("tab-context-row", index))
                .role(Role::MenuItem)
                .aria_label(r.label)
                .when_some(Options::debug_selector_for_choice(choice), |row, id| {
                    row.debug_selector(move || id.into())
                })
                .on_a11y_action(AccessibleAction::Click, move |_, w, cx| {
                    let _ = owner.update(cx, |m, cx| match choice {
                        Choice::Run(cmd) => m.finish(Some(cmd), Modifiers::default(), w, cx),
                        Choice::Submenu(kind) => {
                            m.selected = index;
                            m.sub = Some((kind, 0));
                            cx.notify();
                        }
                    });
                })
                .when(index == self.selected, |row| row.bg(rgb(t.ui.bg_hover)))
                .when(r.active, |row| {
                    row.text_color(rgb(t.ui.accent))
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(matches!(choice, Choice::Submenu(_)), |row| {
                    row.child(
                        svg()
                            .path("lucide/chevron-right.svg")
                            .size(px(t.metrics.ui_menu_indicator_size))
                            .flex_none()
                            .text_color(rgb(t.ui.text_muted)),
                    )
                })
                .on_hover(cx.listener(move |m, inside: &bool, _, cx| {
                    if *inside {
                        let sub = match choice {
                            Choice::Submenu(kind) => Some((kind, 0)),
                            _ => None,
                        };
                        if m.selected != index || m.sub.map(|s| s.0) != sub.map(|s| s.0) {
                            m.selected = index;
                            m.sub = sub;
                            m.sub_scroll.scroll_to_item(0);
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        match choice {
                            Choice::Run(cmd) => m.finish(Some(cmd), e.modifiers, w, cx),
                            Choice::Submenu(kind) => {
                                m.selected = index;
                                m.sub = Some((kind, 0));
                                cx.notify();
                            }
                        }
                        cx.stop_propagation();
                    }),
                );
            menu = menu.child(
                div()
                    .when(r.separator, |d| d.child(context_menu_separator(&t)))
                    .child(row),
            );
            y += rh;
        }
        let main = oxideterm_gpui_ui::modal::overlay_content_boundary(context_menu_event_boundary(
            div().relative().child(menu).child(
                oxideterm_gpui_ui::scroll::Scrollbar::new(&self.scroll)
                    .id("tab-context-menu-scrollbar"),
            ),
        ));
        let mut layer = div().child(
            anchored()
                .anchor(Corner::TopLeft)
                .position_mode(AnchoredPositionMode::Window)
                .position(point(px(pos.x), px(pos.y)))
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    &t,
                    ("tab-context-menu-motion", self.tab.0),
                    div().child(main),
                    -4.,
                    point(0., 0.),
                )),
        );
        if let Some((kind, offset)) = submenu {
            let sub_items = opts.submenu_items(kind, self.tab, &i);
            let has_icons = sub_items
                .iter()
                .any(|item| item.icon.is_some() || item.swatch.is_some());
            let width2 = oxideterm_gpui_ui::estimate_menu_width(
                &t,
                if has_icons { 196. } else { 168. },
                320.,
                has_icons,
                sub_items.iter().map(|item| item.label.as_str()),
            )
            .min((vw - 2. * margin).max(1.));
            let height2 = (sub_items.len() as f32 * rh
                + sub_items.iter().filter(|item| item.separator).count() as f32 * sep
                + 2. * t.metrics.ui_menu_padding)
                .min(max_h);
            let p = place_context_submenu(pos, width, offset, width2, height2, vw, vh, margin);
            let sub = context_menu_sub_content(&t)
                .w(px(width2))
                .id("tab-context-submenu-content")
                .max_h(px(max_h))
                .overflow_y_scroll()
                .track_scroll(&self.sub_scroll)
                .children(sub_items.into_iter().enumerate().map(|(index, item)| {
                    let owner = cx.weak_entity();
                    let command = item.command;
                    let danger = Options::is_danger(command);
                    let row = if let Some(swatch) = item.swatch {
                        let hex = swatch.rgb_hex(&t);
                        context_menu_item_row(&t, ContextMenuItemKind::Plain, false, false)
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(14.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .size(px(9.0))
                                            .rounded_full()
                                            .bg(rgb(hex))
                                            .border_1()
                                            .border_color(rgba((hex << 8) | 0x99)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(item.label.clone()),
                            )
                            .when(item.active, |row| {
                                row.child(
                                    svg()
                                        .path("lucide/check.svg")
                                        .size(px(12.0))
                                        .flex_none()
                                        .text_color(rgb(t.ui.accent)),
                                )
                            })
                    } else if let Some(icon) = item.icon {
                        context_menu_item_with_icon(&t, icon, item.label.clone(), danger, false)
                    } else {
                        context_menu_item(
                            &t,
                            item.label.clone(),
                            ContextMenuItemKind::Plain,
                            false,
                            false,
                        )
                    }
                    .id(("tab-context-sub-row", index))
                    .role(Role::MenuItem)
                    .aria_label(item.label)
                    .when_some(Options::debug_selector_for_command(command), |row, id| {
                        row.debug_selector(move || id.into())
                    })
                    .when(self.sub == Some((kind, index)), |r| {
                        r.bg(rgb(t.ui.bg_hover))
                    })
                    .when(item.active, |row| {
                        row.text_color(rgb(t.ui.accent))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .on_a11y_action(AccessibleAction::Click, move |_, w, cx| {
                        let _ = owner.update(cx, |m, cx| {
                            m.finish(Some(command), Modifiers::default(), w, cx)
                        });
                    })
                    .on_hover(cx.listener(move |m, over: &bool, _, cx| {
                        if *over && m.sub != Some((kind, index)) {
                            m.sub = Some((kind, index));
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                            m.finish(Some(command), e.modifiers, w, cx);
                            cx.stop_propagation();
                        }),
                    );
                    div()
                        .when(item.separator, |d| d.child(context_menu_separator(&t)))
                        .child(row)
                }));
            layer = layer.child(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position_mode(AnchoredPositionMode::Window)
                    .position(point(px(p.x), px(p.y)))
                    .child(oxideterm_gpui_ui::modal::overlay_content_boundary(
                        context_menu_event_boundary(
                            div().relative().child(sub).child(
                                oxideterm_gpui_ui::scroll::Scrollbar::new(&self.sub_scroll)
                                    .id("tab-context-submenu-scrollbar"),
                            ),
                        ),
                    )),
            );
        }
        context_menu_backdrop()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|m, e: &MouseDownEvent, w, cx| {
                    m.finish(None, e.modifiers, w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|m, e: &MouseDownEvent, w, cx| {
                    m.finish(None, e.modifiers, w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(deferred(layer).with_priority(TAURI_POPOVER_LAYER_PRIORITY))
            .into_any_element()
    }
}
