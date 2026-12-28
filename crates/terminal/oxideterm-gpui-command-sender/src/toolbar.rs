use crate::TerminalCommandSenderEntity;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    icons::LucideIcon,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::SplitDirection;

pub const COMMAND_BAR_BG_ALPHA: u32 = 0xf2;
pub const COMMAND_BAR_BORDER_ALPHA: u32 = oxideterm_gpui_ui::CHROME_SEAM_ALPHA;
pub const TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH: f32 = 260.0; // Keep context chips compact beside command-bar actions.
pub const TERMINAL_COMMAND_PROJECT_CHIP_MAX_WIDTH: f32 = 240.0; // Project labels are shorter than cwd/git labels in Tauri.
pub const TERMINAL_COMMAND_TOOLBAR_HEIGHT: f32 = 32.0;
const TOOLBAR_BUTTON_SIZE: f32 = 24.0;
/// Consistent vertical gap between the 32px terminal command bar and popovers anchored above it.
pub const TERMINAL_COMMAND_BAR_POPOVER_GAP: f32 = 4.0;
pub const TERMINAL_COMMAND_BAR_POPOVER_BOTTOM: f32 =
    TERMINAL_COMMAND_TOOLBAR_HEIGHT + TERMINAL_COMMAND_BAR_POPOVER_GAP;
pub(crate) fn icon(glyph: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(glyph.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

#[derive(Clone, Copy)]
pub enum ToolbarAction {
    Customize(Point<Pixels>),
    Visibility,
    Split(SplitDirection),
    Expand,
    QuickCommands,
    Search,
}
pub type Hint<H> = fn(&mut H, &'static str, Option<(String, Point<Pixels>)>, &mut Context<H>);

pub fn action_button<H: 'static>(
    tokens: &ThemeTokens,
    glyph: LucideIcon,
    icon_color: Rgba,
    disabled: bool,
    background: Option<Rgba>,
    tooltip_id: &'static str,
    tooltip_title: String,
    listener: impl Fn(&mut H, &MouseDownEvent, &mut Window, &mut Context<H>) + 'static,
    hint: Hint<H>,
    cx: &Context<H>,
) -> Stateful<Div> {
    let modern = tokens.is_modern_shell();
    let options = IconButtonOptions {
        disabled,
        background,
        hover_background: Some(if modern {
            oxideterm_gpui_ui::control_soft_hover_color(tokens)
        } else {
            rgb(tokens.ui.bg_hover)
        }),
        ..IconButtonOptions::opaque_toolbar(TOOLBAR_BUTTON_SIZE, ButtonRadius::Md)
    };
    let button = icon_button(tokens, icon(glyph, 14., icon_color), options);
    let button = if disabled {
        button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    } else {
        button.on_mouse_down(MouseButton::Left, cx.listener(listener))
    };
    let aria_label = tooltip_title.clone();
    button
        .id(tooltip_id)
        .role(gpui::Role::Button)
        .aria_label(aria_label)
        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            hint(
                this,
                tooltip_id,
                Some((
                    tooltip_title.clone(),
                    event.position + point(px(12.), px(16.)),
                )),
                cx,
            );
        }))
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if !*hovered {
                hint(this, tooltip_id, None, cx);
            }
        }))
}

pub fn toolbar_base(background: Rgba, border: Rgba) -> Div {
    div()
        .relative()
        .flex_none()
        .border_t_1()
        .border_color(border)
        .bg(background)
        .px(px(12.0))
        .py(px(4.0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BarButton {
    Sender,
    Directory,
    Git,
    Project,
    QuickMonitor,
    Horizontal,
    Vertical,
    Expand,
    Quick,
    Broadcast,
    Search,
    Options,
    Capture,
}

impl BarButton {
    pub const ALL: [Self; 13] = [
        Self::Sender,
        Self::Directory,
        Self::Git,
        Self::Project,
        Self::QuickMonitor,
        Self::Horizontal,
        Self::Vertical,
        Self::Expand,
        Self::Quick,
        Self::Broadcast,
        Self::Search,
        Self::Options,
        Self::Capture,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Directory => "directory",
            Self::Git => "git",
            Self::Project => "project",
            Self::QuickMonitor => "quick_monitor",
            Self::Horizontal => "split_horizontal",
            Self::Vertical => "split_vertical",
            Self::Expand => "expand",
            Self::Quick => "quick_commands",
            Self::Broadcast => "broadcast",
            Self::Search => "search",
            Self::Options => "options",
            Self::Capture => "capture",
        }
    }

    pub fn label(self, i18n: &I18n) -> String {
        i18n.t(match self {
            Self::Sender => "terminal.toolbar_customize.sender_toggle",
            Self::Directory => "terminal.toolbar_customize.directory",
            Self::Git => "terminal.toolbar_customize.git",
            Self::Project => "terminal.toolbar_customize.project",
            Self::QuickMonitor => "settings_view.connections.host_tools.quick_monitor",
            Self::Horizontal => "command_palette.cmd_split_horizontal",
            Self::Vertical => "command_palette.cmd_split_vertical",
            Self::Expand => "terminal.toolbar_customize.sender_expand",
            Self::Quick => "terminal.quick_commands.title",
            Self::Broadcast => "terminal.broadcast.select_targets",
            Self::Search => "terminal.toolbar_customize.search",
            Self::Options => "terminal.view_menu.title",
            Self::Capture => "terminal.recording.title",
        })
    }

    /// Logical menu groups for the terminal bottom bar customization menu.
    pub const MENU_GROUPS: &'static [&'static [Self]] = &[
        &[
            Self::Directory,
            Self::Git,
            Self::Project,
            #[cfg(not(target_family = "wasm"))]
            Self::QuickMonitor,
        ],
        &[Self::Sender, Self::Expand, Self::Horizontal, Self::Vertical],
        &[
            Self::Quick,
            Self::Broadcast,
            Self::Search,
            Self::Options,
            Self::Capture,
        ],
    ];
}

/// Keep the frame snapshot independent of the host settings borrow.
#[derive(Clone, Copy)]
pub struct Buttons(u16);

impl Buttons {
    pub fn new(hidden: &std::collections::BTreeSet<String>) -> Self {
        let mut bits = 0;
        if !hidden.is_empty() {
            for button in BarButton::ALL {
                if hidden.contains(button.id()) {
                    bits |= 1 << button as u8;
                }
            }
        }
        Self(bits)
    }
    pub fn shows(self, button: BarButton) -> bool {
        self.0 & (1 << button as u8) == 0
    }
}

pub fn program_context_chip(tokens: &ThemeTokens, label: String) -> Stateful<Div> {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let bg = if modern {
        crate::dock::modern_context_chip_fill(tokens, false)
    } else {
        rgba((theme.accent << 8) | 0x16)
    };
    let border = rgba((theme.accent << 8) | if modern { 0x38 } else { 0x40 });
    let chip = oxideterm_gpui_ui::button::context_chip(
        tokens,
        oxideterm_gpui_ui::button::ContextChipOptions::new()
            .height(if modern { 22.0 } else { 20.0 })
            .padding_x(if modern { 8.0 } else { 6.0 })
            .max_width(TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH)
            .radius(ButtonRadius::Sm)
            .border_color(border)
            .background_color(bg)
            .text_color(rgb(theme.text))
            .hover_background_color(bg),
        Some(icon(LucideIcon::Layers, 12.0, rgb(theme.accent))),
        div()
            .min_w(px(0.0))
            .truncate()
            .child(label)
            .into_any_element(),
        Vec::new(),
    );
    chip.cursor_default()
        .when(modern, |chip| {
            chip.rounded(px(tokens.radii.modern_capsule(22.0)))
        })
        .id("terminal-context-chip")
}

pub struct Toolbar<'a> {
    pub buttons: Buttons,
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub divider: Rgba,
    pub context: Option<AnyElement>,
    pub directory: Option<AnyElement>,
    pub git: Option<AnyElement>,
    pub project: Option<AnyElement>,
    pub quick_monitor: Option<AnyElement>,
    pub split: Option<bool>,
    pub quick: Option<bool>,
    pub broadcast: Option<AnyElement>,
    pub search: Option<bool>,
}
impl Toolbar<'_> {
    fn chip(&self, max_width: f32, with_divider: bool, chip: AnyElement) -> AnyElement {
        let show_divider = with_divider && !self.tokens.is_modern_shell();
        // Context chips should measure to their content, then shrink only when
        // the command bar is too narrow to keep action buttons visible.
        div()
            .min_w(px(0.0))
            .max_w(px(max_width))
            .flex_initial()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.one))
            .when(show_divider, |row| {
                row.child(div().w(px(1.0)).h(px(12.0)).flex_none().bg(self.divider))
            })
            .child(div().min_w(px(0.0)).overflow_hidden().child(chip))
            .into_any_element()
    }

    pub fn render<H: 'static>(
        mut self,
        bar: Div,
        model: &Entity<TerminalCommandSenderEntity>,
        cx: &mut Context<H>,
        dispatch: fn(&mut H, ToolbarAction, &mut Window, &mut Context<H>),
        hint: Hint<H>,
        trailing: Option<impl FnOnce(Div, &mut Context<H>) -> Div>,
    ) -> Div {
        let theme = self.tokens.ui;
        let sender = model.read(cx);
        let command_sender_visible = sender.is_visible();
        let command_sender_expanded = sender.is_expanded();
        let command_sender_running_count = sender.running_count();
        let buttons = self.buttons;
        let quick_commands_enabled =
            self.quick.is_some() && (buttons.shows(BarButton::Quick) || self.quick == Some(true));
        let quick_commands_open = self.quick == Some(true);
        let show_quick =
            quick_commands_enabled && (!command_sender_visible || command_sender_expanded);
        let show_expand = buttons.shows(BarButton::Expand)
            || command_sender_expanded
            || command_sender_running_count > 0;
        let show_search = self.search.is_some()
            && (buttons.shows(BarButton::Search) || self.search == Some(true));
        let has_actions = show_expand || show_quick || self.broadcast.is_some() || show_search;
        let has_split = self.split.is_some()
            && (buttons.shows(BarButton::Horizontal) || buttons.shows(BarButton::Vertical));
        let has_left_group = has_split;
        let button = |icon, color, disabled, background, id, title, action| {
            action_button(
                self.tokens,
                icon,
                color,
                disabled,
                background,
                id,
                title,
                move |this, _, window, cx| {
                    dispatch(this, action, window, cx);
                    cx.stop_propagation();
                },
                hint,
                cx,
            )
        };
        let modern = self.tokens.is_modern_shell();
        let divider = self.divider;
        let group_divider = move || {
            div()
                .w(px(1.0))
                .h(px(12.0))
                .mx(px(4.0))
                .flex_none()
                .bg(divider)
        };
        let mut has_left_item = buttons.shows(BarButton::Sender);
        let reserve_sender = self.quick_monitor.is_some() && has_left_item;
        let mut left = div()
            .flex()
            .items_center()
            .gap(px(if modern { 6.0 } else { 4.0 }))
            .flex_1()
            .min_w(px(0.0))
            .when(reserve_sender, |row| row.min_w(px(TOOLBAR_BUTTON_SIZE)))
            .overflow_hidden()
            .when(buttons.shows(BarButton::Sender), |row| {
                row.child(
                    button(
                        if command_sender_visible {
                            LucideIcon::ChevronDown
                        } else {
                            LucideIcon::ChevronRight
                        },
                        rgb(theme.text_muted),
                        false,
                        Some(if command_sender_visible {
                            rgba(0x00000000)
                        } else {
                            rgba((theme.bg_hover << 8) | 0x99)
                        }),
                        "terminal-command-sender-visibility",
                        if command_sender_visible {
                            self.i18n.t("terminal.sender.hide")
                        } else {
                            self.i18n.t("terminal.sender.show")
                        },
                        ToolbarAction::Visibility,
                    )
                    .when(reserve_sender, |button| button.flex_none()),
                )
            });
        for (max_width, chip) in [
            (TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH, self.context.take()),
            (
                TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH,
                self.directory.take(),
            ),
            (TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH, self.git.take()),
            (TERMINAL_COMMAND_PROJECT_CHIP_MAX_WIDTH, self.project.take()),
        ] {
            if let Some(chip) = chip {
                left = left.child(self.chip(max_width, has_left_item, chip));
                has_left_item = true;
            }
        }
        let actions = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .when_some(self.split.filter(|_| has_split), |actions, can_split| {
                // Transport readiness controls the disabled state; keeping SSH
                // actions visible makes their placement match local terminals.
                actions
                    .when(buttons.shows(BarButton::Horizontal), |row| {
                        row.child(button(
                            LucideIcon::SplitSquareHorizontal,
                            rgb(theme.text_muted),
                            !can_split,
                            None,
                            "terminal-command-split-horizontal",
                            self.i18n.t("command_palette.cmd_split_horizontal"),
                            ToolbarAction::Split(SplitDirection::Horizontal),
                        ))
                    })
                    .when(buttons.shows(BarButton::Vertical), |row| {
                        row.child(button(
                            LucideIcon::SplitSquareVertical,
                            rgb(theme.text_muted),
                            !can_split,
                            None,
                            "terminal-command-split-vertical",
                            self.i18n.t("command_palette.cmd_split_vertical"),
                            ToolbarAction::Split(SplitDirection::Vertical),
                        ))
                    })
                    .when(has_actions && !modern, |row| row.child(group_divider()))
            })
            .when(show_expand, |row| {
                row.child(button(
                    LucideIcon::ListChecks,
                    if command_sender_expanded {
                        rgb(theme.accent)
                    } else if command_sender_running_count > 0 {
                        rgb(theme.warning)
                    } else {
                        rgb(theme.text_muted)
                    },
                    false,
                    Some(if command_sender_expanded {
                        rgba((theme.accent << 8) | 0x26)
                    } else {
                        rgba(0x00000000)
                    }),
                    "terminal-command-sender-toggle",
                    if command_sender_expanded {
                        self.i18n.t("terminal.sender.collapse")
                    } else if command_sender_running_count > 0 {
                        format!(
                            "{} ({})",
                            self.i18n.t("terminal.sender.running"),
                            command_sender_running_count
                        )
                    } else {
                        self.i18n.t("terminal.sender.expand")
                    },
                    ToolbarAction::Expand,
                ))
            })
            .when(command_sender_running_count > 0, |actions| {
                actions.child(
                    div()
                        .h(px(20.0))
                        .min_w(px(20.0))
                        .px(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgba((theme.warning << 8) | 0x24))
                        .text_size(px(10.0))
                        .text_color(rgb(theme.warning))
                        .child(command_sender_running_count.to_string()),
                )
            })
            .when(show_quick, |actions| {
                actions.child(button(
                    LucideIcon::Zap,
                    if quick_commands_open {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text_muted)
                    },
                    false,
                    Some(if quick_commands_open {
                        rgba((theme.accent << 8) | 0x26)
                    } else {
                        rgba(0x00000000)
                    }),
                    "terminal-command-quick-commands",
                    self.i18n.t("terminal.quick_commands.title"),
                    ToolbarAction::QuickCommands,
                ))
            })
            .children(self.broadcast)
            .when_some(
                self.search.filter(|_| show_search),
                |actions, search_visible| {
                    actions.child(button(
                        LucideIcon::Search,
                        if search_visible {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text_muted)
                        },
                        false,
                        Some(if search_visible {
                            rgba((theme.accent << 8) | 0x26)
                        } else {
                            rgba(0x00000000)
                        }),
                        "terminal-command-search",
                        self.i18n.t("search.placeholder"),
                        ToolbarAction::Search,
                    ))
                },
            );
        let actions = if let Some(append) = trailing {
            append(
                actions.when((has_left_group || has_actions) && !modern, |row| {
                    row.child(group_divider())
                }),
                cx,
            )
        } else {
            actions
        };
        let bar = if modern {
            bar.px(px(crate::dock::TERMINAL_SENDER_MODERN_CONTENT_INSET))
                .py(px(4.0))
                .border_t_0()
                .bg(rgba(0x00000000))
        } else {
            bar
        };
        bar.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                dispatch(this, ToolbarAction::Customize(event.position), window, cx);
                cx.stop_propagation();
            }),
        )
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .min_h(px(24.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(left)
                .children(self.quick_monitor)
                .child(actions),
        )
    }
}
