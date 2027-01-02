//! Bottom dock geometry and sender chrome shared by native and browser workspaces.
use crate::toolbar::icon;
use crate::{
    TERMINAL_SENDER_MIN_HEIGHT, TERMINAL_SENDER_RESIZE_HOTZONE_HEIGHT, TerminalCommandSenderEntity,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    WORKSPACE_STATUS_BAR_HEIGHT as TERMINAL_SENDER_CLASSIC_COMPACT_HEIGHT, icons::LucideIcon,
};
use oxideterm_theme::ThemeTokens;
use std::{cell::Cell, rc::Rc};
pub const TERMINAL_SENDER_MODERN_COMPACT_HEIGHT: f32 = 38.0;
const TERMINAL_SENDER_CLASSIC_HORIZONTAL_PADDING: f32 = 12.0;
const TERMINAL_SENDER_MODERN_HORIZONTAL_PADDING: f32 = 10.0;
const TERMINAL_DOCK_MODERN_OUTER_INSET_X: f32 = 10.0;
const TERMINAL_DOCK_MODERN_OUTER_INSET_TOP: f32 = 4.0;
const TERMINAL_DOCK_MODERN_OUTER_INSET_BOTTOM: f32 = 10.0;
/// Shared horizontal inset for both the Modern toolbar and floating Modern
/// input row so the collapse chevron and prompt chevron stay vertically aligned.
pub(crate) const TERMINAL_SENDER_MODERN_CONTENT_INSET: f32 =
    TERMINAL_SENDER_MODERN_HORIZONTAL_PADDING;
pub const TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT: f32 = 24.0;
pub const TERMINAL_SENDER_COMPACT_BACKGROUND_ALPHA: u32 = 0xf2;
const TERMINAL_SENDER_COMPACT_BORDER_ALPHA: u32 = 0x36;

/// Outer corner radius for the Modern floating terminal bottom dock card.
pub fn modern_floating_dock_radius(tokens: &ThemeTokens) -> f32 {
    tokens.radii.modern_scaled(14.0, 18.0)
}

/// Surface fill for the Modern floating terminal bottom dock card, balancing
/// separation above the terminal canvas with frosted-glass translucency.
fn modern_floating_dock_background(tokens: &ThemeTokens) -> Rgba {
    let theme = tokens.ui;
    let surface = if theme.is_light() {
        theme.bg_elevated
    } else {
        theme.bg_card
    };
    if oxideterm_gpui_ui::in_app_frosted_glass_enabled() {
        let opacity = (oxideterm_gpui_ui::in_app_frosted_glass_opacity() + 0.10).clamp(0.18, 1.0);
        rgba((surface << 8) | (opacity * 255.0).round() as u32)
    } else if tokens.metrics.panel_vibrancy_alpha < 0.99 {
        let opacity = tokens.metrics.panel_vibrancy_alpha.max(0.80);
        rgba((surface << 8) | (opacity * 255.0).round() as u32)
    } else {
        rgb(surface)
    }
}

/// Soft pill fill for Modern context chips (directory, git, project, latency).
pub fn modern_context_chip_fill(tokens: &ThemeTokens, active: bool) -> Rgba {
    let theme = tokens.ui;
    if active {
        rgba((theme.accent << 8) | if theme.is_light() { 0x1c } else { 0x26 })
    } else {
        rgba((theme.text << 8) | if theme.is_light() { 0x0d } else { 0x12 })
    }
}

/// Subtle neutral hairline used inside the Modern floating bottom dock
/// between stacked rows (quick bar, context toolbar, and command input).
pub(crate) fn modern_dock_hairline(tokens: &ThemeTokens) -> Rgba {
    oxideterm_gpui_ui::hairline_divider_color(tokens, false)
}

pub fn compact_sender_height(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        TERMINAL_SENDER_MODERN_COMPACT_HEIGHT
    } else {
        TERMINAL_SENDER_CLASSIC_COMPACT_HEIGHT
    }
}

/// Rounded Enter/Send action button placed at the trailing edge of the Modern
/// compact command row. Stays quiet while the draft is empty and lights up to
/// high contrast once input is present or a command is running.
pub fn compact_submit_button(
    tokens: &ThemeTokens,
    emphasized: bool,
    running: bool,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let light = theme.is_light();
    let (bg, hover_bg, fg) = if running {
        (
            rgb(theme.error),
            rgba((theme.error << 8) | 0xd9),
            rgb(theme.accent_text),
        )
    } else if emphasized {
        let fg_hex = if light { theme.bg_card } else { theme.bg_panel };
        (
            rgb(theme.text_heading),
            rgba((theme.text_heading << 8) | 0xd9),
            rgb(fg_hex),
        )
    } else {
        (
            rgba((theme.text << 8) | if light { 0x12 } else { 0x16 }),
            rgba((theme.text << 8) | if light { 0x1f } else { 0x24 }),
            rgb(theme.text_muted),
        )
    };
    div()
        .id("terminal-command-submit-compact")
        .flex_none()
        .size(px(26.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if tokens.is_modern_shell() {
            tokens.radii.modern_row()
        } else {
            tokens.radii.md
        }))
        .cursor_pointer()
        .bg(bg)
        .hover(move |style| style.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, on_press)
        .child(icon(
            if running {
                LucideIcon::Square
            } else {
                LucideIcon::CornerDownLeft
            },
            if running { 11.0 } else { 14.0 },
            fg,
        ))
        .into_any_element()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DockGutterBackdrop {
    Opaque,
    Wallpaper,
    FrostedGlass,
    Transparent,
}

#[derive(Clone)]
pub struct DockMeasurements {
    panel_available_height: Rc<Cell<f32>>,
    sender_available_height: Rc<Cell<f32>>,
    panel_own_height: Rc<Cell<f32>>,
    sender_own_height: Rc<Cell<f32>>,
}

impl DockMeasurements {
    pub fn new(
        panel_available_height: Rc<Cell<f32>>,
        sender_available_height: Rc<Cell<f32>>,
    ) -> Self {
        Self {
            panel_available_height,
            sender_available_height,
            panel_own_height: Default::default(),
            sender_own_height: Default::default(),
        }
    }

    pub fn stack(
        &self,
        tokens: &ThemeTokens,
        backdrop: DockGutterBackdrop,
        quick_bar: Option<AnyElement>,
        toolbar: AnyElement,
        drawer: AnyElement,
        sender: AnyElement,
    ) -> Div {
        let panel_own_height_writer = self.panel_own_height.clone();
        let sender_own_height_writer = self.sender_own_height.clone();
        let modern = tokens.is_modern_shell();
        // Composite the bottom dock stack behind one backdrop_blur pass instead of
        // emitting separate full-pass-breaking blurs for the command bar and sender.
        // Never clip overflow on this container so upward-anchored popovers and
        // autocomplete menus stay visible above the floating card.
        let card = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .when(modern, |card| {
                card.rounded(px(modern_floating_dock_radius(tokens)))
                    .border_1()
                    .border_color(oxideterm_gpui_ui::surface::modern_popover_border_color(
                        tokens,
                    ))
                    .bg(modern_floating_dock_background(tokens))
                    .shadow(oxideterm_gpui_ui::surface::modern_sheet_shadow(tokens))
            })
            .when_some(
                oxideterm_gpui_ui::in_app_frosted_glass_blur(14.0),
                |dock, radius| dock.backdrop_blur(radius),
            )
            .when_some(quick_bar, |surface, quick_bar| {
                let quick_bar = if modern {
                    div()
                        .flex_none()
                        .border_b_1()
                        .border_color(modern_dock_hairline(tokens))
                        .child(quick_bar)
                } else {
                    div().flex_none().child(quick_bar)
                };
                surface.child(oxideterm_gpui_ui::motion::slide_fade_in_y(
                    tokens,
                    "terminal-quick-bar-enter",
                    quick_bar,
                    6.0,
                    oxideterm_gpui_ui::motion::MotionDuration::Micro,
                ))
            })
            .child(oxideterm_gpui_ui::motion::slide_fade_in_y(
                tokens,
                "terminal-command-bar-enter",
                div().flex_none().child(toolbar),
                8.0,
                oxideterm_gpui_ui::motion::MotionDuration::Micro,
            ))
            .child(drawer)
            // The toolbar is the sender header. Hidden, compact, and expanded
            // layouts all retain the same document and running jobs below it.
            .child(sender)
            .on_children_prepainted(move |bounds, _, _| {
                if bounds.len() >= 2 {
                    panel_own_height_writer.set(f32::from(bounds[bounds.len() - 2].size.height));
                    sender_own_height_writer.set(f32::from(bounds[bounds.len() - 1].size.height));
                }
            });
        if modern {
            // Match the terminal canvas background across wallpaper scrims,
            // frosted glass, and native vibrancy so no opaque seam appears
            // between the terminal viewport and the floating dock gutter.
            let gutter_bg: Hsla = match backdrop {
                DockGutterBackdrop::Wallpaper => {
                    let alpha = (tokens.metrics.sidebar_vibrancy_alpha.clamp(0.0, 1.0) * 255.0)
                        .round() as u32;
                    rgba((tokens.terminal.background << 8) | alpha).into()
                }
                DockGutterBackdrop::FrostedGlass => oxideterm_gpui_ui::surface::glass_canvas_tint(
                    tokens,
                    tokens.terminal.background,
                )
                .into(),
                DockGutterBackdrop::Transparent => rgba(0x00000000).into(),
                DockGutterBackdrop::Opaque => rgb(tokens.terminal.background).into(),
            };
            div()
                .w_full()
                .flex_none()
                .bg(gutter_bg)
                .px(px(TERMINAL_DOCK_MODERN_OUTER_INSET_X))
                .pt(px(TERMINAL_DOCK_MODERN_OUTER_INSET_TOP))
                .pb(px(TERMINAL_DOCK_MODERN_OUTER_INSET_BOTTOM))
                .child(card)
        } else {
            card
        }
    }

    pub fn wrap(
        self,
        terminal: impl IntoElement,
        bottom_dock: impl IntoElement,
        overlays: impl FnOnce(Div) -> Div,
    ) -> AnyElement {
        let Self {
            panel_available_height,
            sender_available_height,
            panel_own_height,
            sender_own_height,
        } = self;
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(overlays(
                div().relative().flex_1().min_h(px(0.0)).child(terminal),
            ))
            .child(bottom_dock)
            // Measure the parent budget even when fixed-height children overflow it.
            .child(div().absolute().inset_0())
            .on_children_prepainted(move |bounds, window, _| {
                if bounds.len() >= 3 {
                    let surface_height = f32::from(bounds.last().unwrap().size.height);
                    let fixed_height = f32::from(bounds[1].size.height);
                    for (budget, own_height) in [
                        (&panel_available_height, panel_own_height.get()),
                        (&sender_available_height, sender_own_height.get()),
                    ] {
                        let available = (surface_height - fixed_height + own_height).max(0.0);
                        if (budget.get() - available).abs() > 0.5 {
                            budget.set(available);
                            window.refresh();
                        }
                    }
                }
            })
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
pub struct SenderLayout {
    pub expanded: bool,
    visible: bool,
    height: f32,
    available_height: f32,
    resizing: bool,
}
impl SenderLayout {
    pub fn read(model: &TerminalCommandSenderEntity) -> Self {
        Self {
            expanded: model.is_expanded(),
            visible: model.is_visible(),
            height: model.panel_height(),
            available_height: model.available_height.get(),
            resizing: model.is_resizing(),
        }
    }
    pub fn reveal(self, mut tokens: ThemeTokens, content: AnyElement) -> AnyElement {
        let compact_height = compact_sender_height(&tokens);
        let target_height = if !self.visible {
            0.0
        } else if self.expanded {
            self.height
        } else {
            compact_height.min(self.available_height.max(0.0))
        };
        if self.resizing {
            tokens.motion.spatial_enabled = false;
        }
        let allow_overflow = target_height
            >= if self.expanded {
                TERMINAL_SENDER_MIN_HEIGHT
            } else {
                compact_height
            };
        let reveal = oxideterm_gpui_ui::motion::auto_height(
            &tokens,
            "terminal-command-sender-height",
            Some(content),
        )
        .target_height(target_height);
        if allow_overflow {
            reveal.overflow_when_settled().into_any_element()
        } else {
            reveal.into_any_element()
        }
    }

    pub fn expanded_panel(
        self,
        tokens: &ThemeTokens,
        divider: Rgba,
        has_background: bool,
        model: Entity<TerminalCommandSenderEntity>,
        content: AnyElement,
        on_move: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
        on_up: impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let inner_radius =
            oxideterm_theme::UiRadii::modern_concentric(modern_floating_dock_radius(tokens), 1.0);
        let panel_height = self.height;
        let sender_is_resizing = self.resizing;
        let panel = div()
            .relative()
            .when(
                modern || panel_height < TERMINAL_SENDER_MIN_HEIGHT,
                |panel| panel.overflow_hidden(),
            )
            .when(modern, |panel| {
                panel.rounded_b(px(inner_radius)).clip_rounded()
            })
            .flex_none()
            .h(px(panel_height))
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(if modern {
                modern_dock_hairline(tokens)
            } else {
                divider
            })
            .bg(if modern {
                rgba(0x00000000)
            } else if has_background {
                rgba(
                    (theme.bg << 8)
                        | oxideterm_gpui_ui::surface::theme_glass_card_background_alpha(tokens),
                )
            } else {
                rgb(theme.bg)
            })
            .on_mouse_move(on_move)
            .on_mouse_up(MouseButton::Left, on_up)
            .child(
                div()
                    .id("terminal-command-sender-resize")
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(TERMINAL_SENDER_RESIZE_HOTZONE_HEIGHT))
                    .flex()
                    .items_start()
                    .justify_center()
                    .pt(px(2.0))
                    .cursor(CursorStyle::ResizeRow)
                    .occlude()
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(2.0))
                            .rounded_full()
                            .bg(rgba((theme.text_muted << 8) | 0x38)),
                    )
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        model.update(cx, |sender, cx| {
                            if event.click_count >= 2 {
                                sender.reset_height(cx);
                            } else {
                                sender.start_resize(event.position.y, cx);
                            }
                        });
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
            )
            .when(sender_is_resizing, |panel| {
                // Keep pointer capture inside the sender surface while its divider moves.
                panel.cursor(CursorStyle::ResizeRow)
            })
            .child(content)
            .into_any_element();
        if has_background {
            oxideterm_gpui_ui::surface::tab_surface(tokens, panel)
        } else {
            panel
        }
    }
}

pub fn compact_sender(
    tokens: &ThemeTokens,
    background: Rgba,
    focused: bool,
    quick: Option<bool>,
    suggestions: Option<AnyElement>,
    compact_input: impl IntoElement,
    focus: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    quick_action: impl Fn(crate::toolbar::ToolbarAction, &mut Window, &mut App) + 'static,
    pointer_action: Option<AnyElement>,
) -> AnyElement {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let quick_hover = if modern {
        oxideterm_gpui_ui::control_soft_hover_color(tokens)
    } else {
        rgb(theme.bg_hover)
    };
    let prompt_color = if modern && focused {
        rgb(theme.text)
    } else {
        rgb(theme.text_muted)
    };
    let input_row = div()
        .flex_1()
        .min_w(px(0.0))
        .h(px(TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT))
        .flex()
        .items_center()
        .gap(px(if modern { 6.0 } else { 8.0 }))
        .overflow_hidden()
        .cursor_text()
        .on_mouse_down(MouseButton::Left, focus)
        .child(
            div()
                .flex_none()
                .size(px(TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(
                    LucideIcon::ChevronRight,
                    if modern { 14.0 } else { 16.0 },
                    prompt_color,
                )),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .h(px(TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT))
                .overflow_hidden()
                .child(compact_input),
        );
    let quick_button = quick.map(|quick_commands_open| {
        div()
            .id("terminal-command-quick-commands-compact")
            .flex_none()
            .size(px(if modern {
                26.0
            } else {
                TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT
            }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(if modern {
                tokens.radii.modern_row()
            } else {
                tokens.radii.md
            }))
            .cursor_pointer()
            .bg(if quick_commands_open {
                rgba((theme.accent << 8) | 0x1a)
            } else {
                rgba(0x00000000)
            })
            .hover(move |style| style.bg(quick_hover))
            .on_any_mouse_down(move |event, window, cx| {
                use crate::toolbar::ToolbarAction;
                let action = match event.button {
                    MouseButton::Left => ToolbarAction::QuickCommands,
                    MouseButton::Right => ToolbarAction::Customize(event.position),
                    _ => return,
                };
                quick_action(action, window, cx);
                cx.stop_propagation();
            })
            .child(icon(
                LucideIcon::Zap,
                14.0,
                if quick_commands_open {
                    rgb(theme.accent)
                } else {
                    rgb(theme.text_muted)
                },
            ))
    });
    if modern {
        // Bottom band of the floating Modern dock shares the outer card's
        // single unified surface without focus tint washes or bright inner seams.
        let inner_radius =
            oxideterm_theme::UiRadii::modern_concentric(modern_floating_dock_radius(tokens), 1.0);
        div()
            .relative()
            .flex_none()
            .h(px(TERMINAL_SENDER_MODERN_COMPACT_HEIGHT))
            .px(px(TERMINAL_SENDER_MODERN_HORIZONTAL_PADDING))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded_b(px(inner_radius))
            .border_t_1()
            .border_color(modern_dock_hairline(tokens))
            .children(suggestions)
            .child(input_row)
            .children(quick_button)
            .children(pointer_action)
            .into_any_element()
    } else {
        div()
            .relative()
            .flex_none()
            .h(px(TERMINAL_SENDER_CLASSIC_COMPACT_HEIGHT))
            .px(px(TERMINAL_SENDER_CLASSIC_HORIZONTAL_PADDING))
            .py(px(4.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .border_t_1()
            .border_color(rgba(
                (theme.border << 8) | TERMINAL_SENDER_COMPACT_BORDER_ALPHA,
            ))
            .bg(background)
            .children(suggestions)
            .child(input_row)
            .children(quick_button)
            .children(pointer_action)
            .into_any_element()
    }
}
