use gpui::{
    AnyElement, App, BoxShadow, CursorStyle, Div, MouseButton, MouseDownEvent, ParentElement, Rgba,
    Styled, Window, div, point, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_theme::ThemeTokens;

use crate::surface::{color_for_background, color_for_background_or_alpha, color_with_alpha};

const BUTTON_FOCUS_RING_ALPHA: u32 = 0xb3; // Tauri focus-visible:ring-theme-accent/70
const BUTTON_FOCUS_RING_WIDTH: f32 = 2.0; // Tauri focus-visible:ring-2
const BUTTON_ACTIVE_BACKGROUND_ALPHA: u32 = 0x66; // Tauri [data-bg-active] color-mix(... 40%, transparent)
const BUTTON_ACTIVE_HOVER_ALPHA: u32 = 0x80; // Tauri [data-bg-active] hover color-mix(... 50%, transparent)
const BUTTON_ACTIVE_BORDER_ALPHA: u32 = 0xbf; // Tauri [data-bg-active] border color-mix(... 75%, transparent)
/// How far a filled button's hover colour moves toward the panel surface.
/// Mixing opaque channels keeps the hover independent of what renders behind a
/// translucent dialog or a background image; an alpha tint would composite with
/// that background and change contrast per theme.
const BUTTON_FILLED_HOVER_MIX: f32 = 0.12;
/// Destructive buttons paint a translucent error fill, so their hover tint must
/// carry the same alpha; otherwise hovering changes how the fill composites
/// over a translucent dialog or a background image.
const BUTTON_DESTRUCTIVE_FILL_ALPHA: u32 = 0xe6;
const TOOLBAR_BUTTON_ICON_GAP: f32 = 6.0; // Tauri toolbar gap-1.5
const ICON_BUTTON_DISABLED_OPACITY: f32 = 0.35; // Tauri disabled icon button opacity
const ICON_BUTTON_IDLE_OPACITY: f32 = 0.5; // Tauri muted toolbar icon opacity

/// An icon control with a native tooltip and isolated click handling.
pub fn icon_button_with_tooltip(
    tokens: &ThemeTokens,
    icon_path: &'static str,
    icon_size: f32,
    icon_color: Rgba,
    options: IconButtonOptions,
    tooltip: String,
    element_id_prefix: &'static str,
    flex_none: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let actionable = !(options.disabled || options.loading);
    let tooltip_label = tooltip.clone();
    let aria_label = tooltip.clone();
    let tooltip_tokens = *tokens;

    icon_button(
        tokens,
        svg()
            .path(icon_path)
            .size(px(icon_size))
            .text_color(icon_color)
            .into_any_element(),
        options,
    )
    .id((gpui::ElementId::from(element_id_prefix), tooltip))
    .role(gpui::Role::Button)
    .aria_label(aria_label)
    .tooltip(move |_window, cx| {
        crate::tooltip::tooltip_view(tooltip_tokens, tooltip_label.clone(), None, cx)
    })
    .when(actionable, |button| {
        button.on_mouse_down(MouseButton::Left, listener)
    })
    .when(!actionable, |button| {
        // Disabled and loading buttons still consume the click so parent rows
        // cannot treat an unavailable action as a selection request.
        button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
    })
    .when(flex_none, |button| button.flex_none())
    .into_any_element()
}

pub fn tauri_focus_visible_ring(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    // Browser :focus-visible is keyboard-owned and shared across shadcn buttons,
    // select triggers, and dialog footer actions. GPUI callers pass the owner
    // state explicitly, but the visual ring must stay centralized.
    vec![BoxShadow {
        color: rgba((tokens.ui.accent << 8) | BUTTON_FOCUS_RING_ALPHA).into(),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(BUTTON_FOCUS_RING_WIDTH),
        inset: false,
    }]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonTone {
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonVariant {
    Default,
    Secondary,
    Outline,
    Ghost,
    Destructive,
    Link,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonSize {
    Default,
    Sm,
    Lg,
    Icon,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonRadius {
    None,
    Sm,
    Md,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionChipTextTone {
    Primary,
    Muted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActionChipOptions {
    pub active: bool,
    pub disabled: bool,
    pub height: f32,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub padding_x: f32,
    pub font_size: f32,
    pub radius: ButtonRadius,
    pub icon_gap: f32,
    pub idle_text_tone: ActionChipTextTone,
    pub hover_text_tone: Option<ActionChipTextTone>,
    pub hover_border_accent: bool,
}

impl ActionChipOptions {
    pub const fn new() -> Self {
        Self {
            active: false,
            disabled: false,
            height: 28.0,
            min_width: None,
            max_width: None,
            padding_x: 8.0,
            font_size: 11.0,
            radius: ButtonRadius::Md,
            icon_gap: 6.0,
            idle_text_tone: ActionChipTextTone::Muted,
            hover_text_tone: None,
            hover_border_accent: false,
        }
    }

    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub const fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub const fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = Some(min_width);
        self
    }

    pub const fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }

    pub const fn padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = padding_x;
        self
    }

    pub const fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    pub const fn radius(mut self, radius: ButtonRadius) -> Self {
        self.radius = radius;
        self
    }

    pub const fn icon_gap(mut self, icon_gap: f32) -> Self {
        self.icon_gap = icon_gap;
        self
    }

    pub const fn idle_text_tone(mut self, tone: ActionChipTextTone) -> Self {
        self.idle_text_tone = tone;
        self
    }

    pub const fn hover_text_tone(mut self, tone: ActionChipTextTone) -> Self {
        self.hover_text_tone = Some(tone);
        self
    }

    pub const fn hover_border_accent(mut self, enabled: bool) -> Self {
        self.hover_border_accent = enabled;
        self
    }
}

impl Default for ActionChipOptions {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextChipOptions {
    pub disabled: bool,
    pub height: f32,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub padding_x: f32,
    pub font_size: f32,
    pub radius: ButtonRadius,
    pub gap: f32,
    pub border_color: Option<Rgba>,
    pub background_color: Option<Rgba>,
    pub text_color: Option<Rgba>,
    pub hover_background_color: Option<Rgba>,
}

impl ContextChipOptions {
    pub const fn new() -> Self {
        Self {
            disabled: false,
            height: 20.0,
            min_width: None,
            max_width: None,
            padding_x: 6.0,
            font_size: 11.0,
            radius: ButtonRadius::Md,
            gap: 4.0,
            border_color: None,
            background_color: None,
            text_color: None,
            hover_background_color: None,
        }
    }

    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub const fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub const fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = Some(min_width);
        self
    }

    pub const fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }

    pub const fn padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = padding_x;
        self
    }

    pub const fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    pub const fn radius(mut self, radius: ButtonRadius) -> Self {
        self.radius = radius;
        self
    }

    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn border_color(mut self, color: Rgba) -> Self {
        self.border_color = Some(color);
        self
    }

    pub fn background_color(mut self, color: Rgba) -> Self {
        self.background_color = Some(color);
        self
    }

    pub fn text_color(mut self, color: Rgba) -> Self {
        self.text_color = Some(color);
        self
    }

    pub fn hover_background_color(mut self, color: Rgba) -> Self {
        self.hover_background_color = Some(color);
        self
    }
}

impl Default for ContextChipOptions {
    fn default() -> Self {
        Self::new()
    }
}

pub fn button(tokens: &ThemeTokens, label: String, tone: ButtonTone) -> Div {
    button_with(
        tokens,
        label,
        ButtonOptions {
            variant: if tone == ButtonTone::Primary {
                ButtonVariant::Default
            } else {
                ButtonVariant::Secondary
            },
            size: ButtonSize::Default,
            radius: ButtonRadius::Md,
            disabled: false,
        },
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ButtonOptions {
    pub variant: ButtonVariant,
    pub size: ButtonSize,
    pub radius: ButtonRadius,
    pub disabled: bool,
}

impl Default for ButtonOptions {
    fn default() -> Self {
        Self {
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Default,
            radius: ButtonRadius::Md,
            disabled: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolbarButtonIconPosition {
    Leading,
    Trailing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarButtonOptions {
    pub button: ButtonOptions,
    pub has_background: bool,
    pub show_label: bool,
    pub loading: bool,
    pub icon_position: ToolbarButtonIconPosition,
    pub icon_gap: Option<f32>,
    pub background: Option<Rgba>,
    pub border: Option<Rgba>,
    pub text_color: Option<Rgba>,
    pub hover_background: Option<Rgba>,
    pub hover_border: Option<Rgba>,
    pub hover_text_color: Option<Rgba>,
    pub hover_opacity: Option<f32>,
    pub height: Option<f32>,
    pub min_width: Option<f32>,
    pub padding_x: Option<f32>,
    pub font_size: Option<f32>,
    pub focus_visible: bool,
}

impl Default for ToolbarButtonOptions {
    fn default() -> Self {
        Self {
            button: ButtonOptions {
                size: ButtonSize::Sm,
                ..ButtonOptions::default()
            },
            has_background: false,
            show_label: true,
            loading: false,
            icon_position: ToolbarButtonIconPosition::Leading,
            icon_gap: None,
            background: None,
            border: None,
            text_color: None,
            hover_background: None,
            hover_border: None,
            hover_text_color: None,
            hover_opacity: None,
            height: None,
            min_width: None,
            padding_x: None,
            font_size: None,
            focus_visible: false,
        }
    }
}

impl ToolbarButtonOptions {
    pub fn compact_text(
        variant: ButtonVariant,
        radius: ButtonRadius,
        height: f32,
        padding_x: f32,
        font_size: f32,
    ) -> Self {
        // Tauri preview toolbars use small text buttons with explicit h/px/text-xs
        // classes. Keep that browser button shape in the shared primitive so
        // FileManager/SFTP previews do not reimplement local div-style buttons.
        Self {
            button: ButtonOptions {
                variant,
                size: ButtonSize::Sm,
                radius,
                disabled: false,
            },
            show_label: true,
            height: Some(height),
            padding_x: Some(padding_x),
            font_size: Some(font_size),
            ..Self::default()
        }
    }

    pub fn compact_text_min_width(
        variant: ButtonVariant,
        radius: ButtonRadius,
        height: f32,
        min_width: f32,
        padding_x: f32,
        font_size: f32,
    ) -> Self {
        let mut options = Self::compact_text(variant, radius, height, padding_x, font_size);
        options.min_width = Some(min_width);
        options
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconButtonOptions {
    pub size: f32,
    pub radius: ButtonRadius,
    pub disabled: bool,
    pub loading: bool,
    pub has_background: bool,
    pub background: Option<Rgba>,
    pub border: Option<Rgba>,
    pub hover_background: Option<Rgba>,
    pub hover_opacity: Option<f32>,
    pub focus_visible: bool,
    pub idle_opacity: f32,
    pub disabled_opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitFooterButtonOptions {
    pub text_color: Rgba,
    pub hover_text_color: Rgba,
    pub hover_background: Rgba,
    pub font_weight: gpui::FontWeight,
    pub focus_visible: bool,
    pub right_separator: bool,
    pub separator_color: Option<Rgba>,
    pub disabled: bool,
    pub loading: bool,
    pub height: Option<f32>,
    pub padding_y: Option<f32>,
    pub font_size: Option<f32>,
    pub edge: SplitFooterButtonEdge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitFooterButtonEdge {
    None,
    Left,
    Right,
}

impl IconButtonOptions {
    pub fn compact(size: f32) -> Self {
        Self {
            size,
            radius: ButtonRadius::Sm,
            disabled: false,
            loading: false,
            has_background: false,
            background: None,
            border: None,
            hover_background: None,
            hover_opacity: None,
            focus_visible: false,
            idle_opacity: ICON_BUTTON_IDLE_OPACITY,
            disabled_opacity: ICON_BUTTON_DISABLED_OPACITY,
        }
    }

    pub fn opaque_toolbar(size: f32, radius: ButtonRadius) -> Self {
        // Tauri toolbar icon buttons are often normal-opacity buttons whose
        // disabled state fades, unlike muted icon-only affordances. Keep that
        // option bundle in the shared primitive so feature toolbars do not copy
        // the same opacity and radius defaults.
        Self {
            radius,
            idle_opacity: 1.0,
            disabled_opacity: ICON_BUTTON_DISABLED_OPACITY,
            ..Self::compact(size)
        }
    }
}

pub fn button_with(tokens: &ThemeTokens, label: String, options: ButtonOptions) -> Div {
    button_base(tokens, options, false).child(label)
}

pub fn action_chip(
    tokens: &ThemeTokens,
    label: String,
    icon: Option<AnyElement>,
    options: ActionChipOptions,
) -> Div {
    let modern = tokens.is_modern_shell();
    let foreground = action_chip_foreground(tokens, options);
    let border = if options.active {
        rgba((tokens.ui.accent << 8) | if modern { 0x70 } else { 0x88 })
    } else if modern {
        crate::surface::control_border_color(tokens)
    } else {
        rgba((tokens.ui.border << 8) | 0x66)
    };
    let background = if options.active {
        let active_alpha = if modern {
            if tokens.ui.is_light() { 0x16 } else { 0x24 }
        } else {
            0x20
        };
        rgba((tokens.ui.accent << 8) | active_alpha)
    } else if modern {
        crate::surface::control_soft_fill_color(tokens)
    } else {
        rgba(0x00000000)
    };
    let hover_background = if modern {
        crate::surface::control_soft_hover_color(tokens)
    } else {
        rgb(tokens.ui.bg_hover)
    };
    let hover_border = rgba((tokens.ui.accent << 8) | 0x66);
    let hover_text_color = options
        .hover_text_tone
        .map(|tone| action_chip_text_tone_color(tokens, tone));
    let radius = if modern {
        match options.radius {
            ButtonRadius::None => 0.0,
            ButtonRadius::Sm => tokens.radii.sm.max(6.0),
            ButtonRadius::Md => tokens.radii.md.max(7.0),
        }
    } else {
        button_radius_px(tokens, options.radius)
    };

    // Action chips are compact command-popover controls. They centralize the
    // pill shape without owning business actions or text measurement.
    let chip = div()
        .flex_none()
        .h(px(options.height))
        .when_some(options.min_width, |chip, min_width| {
            chip.min_w(px(min_width))
        })
        .when_some(options.max_width, |chip, max_width| {
            chip.max_w(px(max_width))
        })
        .px(px(options.padding_x))
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .bg(background)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(options.icon_gap))
        .whitespace_nowrap()
        .text_size(px(options.font_size))
        .text_color(foreground)
        .cursor(if options.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .hover(move |chip| {
            if options.disabled {
                chip
            } else {
                let chip = chip.bg(hover_background);
                let chip = if options.hover_border_accent {
                    chip.border_color(hover_border)
                } else {
                    chip
                };
                if let Some(color) = hover_text_color {
                    chip.text_color(color)
                } else {
                    chip
                }
            }
        });

    let label = if options.max_width.is_some() {
        div().min_w_0().truncate().child(label).into_any_element()
    } else {
        label.into_any_element()
    };
    match icon {
        Some(icon) => chip.child(div().flex_none().child(icon)).child(label),
        None => chip.child(label),
    }
}

pub fn action_chip_foreground(tokens: &ThemeTokens, options: ActionChipOptions) -> Rgba {
    if options.active {
        rgb(tokens.ui.accent)
    } else {
        action_chip_text_tone_color(tokens, options.idle_text_tone)
    }
}

fn action_chip_text_tone_color(tokens: &ThemeTokens, tone: ActionChipTextTone) -> Rgba {
    match tone {
        ActionChipTextTone::Primary => rgb(tokens.ui.text),
        ActionChipTextTone::Muted => rgb(tokens.ui.text_muted),
    }
}

pub fn context_chip(
    tokens: &ThemeTokens,
    options: ContextChipOptions,
    leading: Option<AnyElement>,
    body: AnyElement,
    trailing: Vec<AnyElement>,
) -> Div {
    let border = options
        .border_color
        .unwrap_or_else(|| rgba((tokens.ui.border << 8) | 0x66));
    let background = options.background_color.unwrap_or_else(|| rgba(0x00000000));
    let foreground = options
        .text_color
        .unwrap_or_else(|| rgb(tokens.ui.text_muted));
    let hover_background = options
        .hover_background_color
        .unwrap_or_else(|| rgb(tokens.ui.bg_hover));

    // Context chips are command-bar state triggers. The shell owns chrome,
    // while callers keep label measurement and domain badges explicit.
    let mut chip = div()
        .h(px(options.height))
        .flex_none()
        .when_some(options.min_width, |chip, width| chip.min_w(px(width)))
        .when_some(options.max_width, |chip, width| chip.max_w(px(width)))
        .px(px(options.padding_x))
        .flex()
        .items_center()
        .gap(px(options.gap))
        .rounded(px(button_radius_px(tokens, options.radius)))
        .border_1()
        .border_color(border)
        .bg(background)
        .text_size(px(options.font_size))
        .text_color(foreground)
        .cursor(if options.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .hover(move |chip| {
            if options.disabled {
                chip
            } else {
                chip.bg(hover_background)
            }
        });

    if let Some(leading) = leading {
        chip = chip.child(leading);
    }
    chip = chip.child(body);
    for element in trailing {
        chip = chip.child(element);
    }
    chip
}

pub fn toolbar_action_button(
    tokens: &ThemeTokens,
    label: String,
    icon: Option<AnyElement>,
    options: ToolbarButtonOptions,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let actionable = !(options.button.disabled || options.loading);
    toolbar_button(tokens, label, icon, options)
        .when(actionable, |button| {
            button.on_mouse_down(MouseButton::Left, listener)
        })
        .when(!actionable, |button| {
            button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
        })
}

pub fn toolbar_button(
    tokens: &ThemeTokens,
    label: String,
    icon: Option<AnyElement>,
    options: ToolbarButtonOptions,
) -> Div {
    let disabled = options.button.disabled || options.loading;
    let hover_bg = toolbar_hover_background(
        tokens,
        options.button.variant,
        options.has_background,
        options.hover_background,
    );
    let button_options = ButtonOptions {
        disabled,
        ..options.button
    };
    let button = button_base(tokens, button_options, options.has_background)
        .gap(px(options.icon_gap.unwrap_or(TOOLBAR_BUTTON_ICON_GAP)))
        .when_some(options.height, |button, height| button.h(px(height)))
        .when_some(options.min_width, |button, min_width| {
            button.min_w(px(min_width))
        })
        .when_some(options.padding_x, |button, padding_x| {
            button.px(px(padding_x))
        })
        .when_some(options.font_size, |button, font_size| {
            button.text_size(px(font_size))
        })
        .when_some(options.background, |button, background| {
            button.bg(background)
        })
        .when_some(options.border, |button, border| button.border_color(border))
        .when_some(options.text_color, |button, text_color| {
            button.text_color(text_color)
        })
        .hover(move |button| {
            if disabled {
                button
            } else {
                let button = button.bg(hover_bg);
                let button = if let Some(hover_border) = options.hover_border {
                    button.border_color(hover_border)
                } else {
                    button
                };
                let button = if let Some(hover_text_color) = options.hover_text_color {
                    button.text_color(hover_text_color)
                } else {
                    button
                };
                if let Some(hover_opacity) = options.hover_opacity {
                    button.opacity(hover_opacity)
                } else {
                    button
                }
            }
        });
    let button = match (icon, options.icon_position) {
        (Some(icon), ToolbarButtonIconPosition::Leading) => button
            .child(icon)
            .when(options.show_label, |button| button.child(label)),
        (Some(icon), ToolbarButtonIconPosition::Trailing) => button
            .when(options.show_label, |button| button.child(label))
            .child(icon),
        (None, _) => button.when(options.show_label, |button| button.child(label)),
    };
    button_focus_visible(tokens, button, options.focus_visible)
}

/// Hover background for a toolbar button that did not pass an explicit color.
///
/// Primary and destructive buttons paint an inverse/error background in
/// [`button_base`]; hovering them with the neutral `bg_hover` turned the label
/// unreadable and looked disabled. Keep the neutral tint for the outline-family
/// variants, and mute the variant's own background for filled ones.
fn toolbar_hover_background(
    tokens: &ThemeTokens,
    variant: ButtonVariant,
    has_background: bool,
    explicit: Option<Rgba>,
) -> Rgba {
    if let Some(explicit) = explicit {
        return explicit;
    }
    match variant {
        ButtonVariant::Default => rgb(mix_toward(
            tokens.ui.text,
            tokens.ui.bg_panel,
            BUTTON_FILLED_HOVER_MIX,
        )),
        ButtonVariant::Destructive => color_with_alpha(
            mix_toward(tokens.ui.error, tokens.ui.bg_panel, BUTTON_FILLED_HOVER_MIX),
            BUTTON_DESTRUCTIVE_FILL_ALPHA,
        ),
        ButtonVariant::Secondary => crate::surface::control_soft_hover_color(tokens),
        _ => color_for_background(
            tokens.ui.bg_hover,
            has_background,
            BUTTON_ACTIVE_HOVER_ALPHA,
        ),
    }
}

/// Mixes two opaque colours channel by channel: `amount` weights `toward`
/// (`0.0` returns `base`, `1.0` returns `toward`).
fn mix_toward(base: u32, toward: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let base = ((base >> shift) & 0xff) as f32;
        let toward = ((toward >> shift) & 0xff) as f32;
        (base * (1.0 - amount) + toward * amount)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

pub fn icon_button(tokens: &ThemeTokens, icon: AnyElement, options: IconButtonOptions) -> Div {
    let disabled = options.disabled || options.loading;
    let bg = if let Some(background) = options.background {
        background
    } else if options.has_background {
        color_for_background(
            tokens.ui.bg_panel,
            options.has_background,
            BUTTON_ACTIVE_BACKGROUND_ALPHA,
        )
    } else {
        rgba(0x00000000)
    };
    let opacity = if disabled {
        options.disabled_opacity
    } else {
        options.idle_opacity
    };
    let hover_bg = options.hover_background.unwrap_or_else(|| {
        color_for_background(
            tokens.ui.bg_hover,
            options.has_background,
            BUTTON_ACTIVE_HOVER_ALPHA,
        )
    });
    let button = div()
        .size(px(options.size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(button_radius_px(tokens, options.radius)))
        .bg(bg)
        .when_some(options.border, |button, border| {
            // Some migrated toolbar actions are icon-only but still use the
            // shadcn outline button chrome in Tauri. Keep that border in the
            // shared primitive so feature helpers do not reimplement it.
            button.border_1().border_color(border)
        })
        .opacity(opacity)
        // Icon buttons appear all over toolbars; disabled/loading must be
        // visible at the primitive level even when the caller owns the action.
        .cursor(if disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .hover(move |button| {
            if disabled {
                button
            } else {
                let button = button.bg(hover_bg);
                if let Some(hover_opacity) = options.hover_opacity {
                    button.opacity(hover_opacity)
                } else {
                    button
                }
            }
        })
        .child(icon);
    button_focus_visible(tokens, button, options.focus_visible)
}

pub fn split_footer_button(
    tokens: &ThemeTokens,
    label: impl IntoElement,
    options: SplitFooterButtonOptions,
) -> Div {
    // Tauri confirm-style dialogs sometimes use two equal-width footer cells
    // rather than normal DialogFooter spacing. Keep that split geometry shared
    // while reusing the same focus-visible helper as ordinary buttons.
    let disabled = options.disabled || options.loading;
    let button = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .text_align(gpui::TextAlign::Center)
        .font_weight(options.font_weight)
        .text_color(options.text_color)
        .opacity(if disabled { 0.5 } else { 1.0 })
        .cursor(if disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .when_some(options.height, |button, height| button.h(px(height)))
        .when_some(options.padding_y, |button, padding_y| {
            button.py(px(padding_y))
        })
        .when_some(options.font_size, |button, font_size| {
            button.text_size(px(font_size))
        })
        .hover(move |button| {
            if disabled {
                button
            } else {
                button
                    .bg(options.hover_background)
                    .text_color(options.hover_text_color)
            }
        })
        .when(options.right_separator, |button| {
            button.border_r_1().border_color(
                options
                    .separator_color
                    .unwrap_or_else(|| rgb(tokens.ui.border)),
            )
        })
        .when(options.edge == SplitFooterButtonEdge::Left, |button| {
            button.rounded_bl(px(button_radius_px(tokens, ButtonRadius::Md)))
        })
        .when(options.edge == SplitFooterButtonEdge::Right, |button| {
            button.rounded_br(px(button_radius_px(tokens, ButtonRadius::Md)))
        })
        .child(label);

    button_focus_visible(tokens, button, options.focus_visible)
}

fn button_base(tokens: &ThemeTokens, options: ButtonOptions, has_background: bool) -> Div {
    let theme = tokens.ui;
    let metrics = tokens.metrics;
    let modern = tokens.is_modern_shell();
    let (height, padding_x, width) = match options.size {
        ButtonSize::Default => (
            metrics.ui_button_default_height,
            metrics.ui_button_default_padding_x,
            None,
        ),
        ButtonSize::Sm => (
            metrics.ui_button_sm_height,
            metrics.ui_button_sm_padding_x,
            None,
        ),
        ButtonSize::Lg => (
            metrics.ui_button_lg_height,
            metrics.ui_button_lg_padding_x,
            None,
        ),
        ButtonSize::Icon => (
            metrics.ui_button_icon_size,
            0.0,
            Some(metrics.ui_button_icon_size),
        ),
    };
    let radius = if modern {
        match options.radius {
            ButtonRadius::None => 0.0,
            ButtonRadius::Sm => tokens.radii.sm.max(6.0),
            ButtonRadius::Md => tokens.radii.md.max(8.0),
        }
    } else {
        button_radius_px(tokens, options.radius)
    };
    let (bg, border, text) = match options.variant {
        ButtonVariant::Default => (rgb(theme.text), rgba(0x00000000), rgb(theme.bg)),
        ButtonVariant::Secondary if modern => {
            if theme.is_light() {
                (
                    rgb(theme.bg_card),
                    color_with_alpha(theme.border_strong, 0x5c),
                    rgb(theme.text_heading),
                )
            } else {
                (rgba(0xffffff0f), rgba(0xffffff1c), rgb(theme.text_heading))
            }
        }
        ButtonVariant::Secondary => (
            crate::surface::control_soft_fill_color(tokens),
            crate::surface::control_border_color(tokens),
            rgb(theme.text),
        ),
        ButtonVariant::Outline if modern => (
            rgba(0x00000000),
            if theme.is_light() {
                color_with_alpha(theme.border_strong, 0x66)
            } else {
                rgba(0xffffff1c)
            },
            rgb(theme.text),
        ),
        ButtonVariant::Outline => (
            rgba(0x00000000),
            color_for_background_or_alpha(
                theme.border,
                has_background,
                BUTTON_ACTIVE_BORDER_ALPHA,
                crate::surface::CONTROL_HOVER_BORDER_ALPHA,
            ),
            rgb(theme.text),
        ),
        ButtonVariant::Ghost | ButtonVariant::Link => {
            (rgba(0x00000000), rgba(0x00000000), rgb(theme.text))
        }
        ButtonVariant::Destructive => {
            let r = ((theme.error >> 16) & 0xff) as f32 / 255.0;
            let g = ((theme.error >> 8) & 0xff) as f32 / 255.0;
            let b = (theme.error & 0xff) as f32 / 255.0;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let fg = if luma >= 0.62 {
                rgb(0x111111)
            } else {
                rgb(0xffffff)
            };
            (
                color_with_alpha(theme.error, BUTTON_DESTRUCTIVE_FILL_ALPHA),
                rgba((theme.error << 8) | 0xcc),
                fg,
            )
        }
    };
    let font_size = if options.size == ButtonSize::Sm {
        metrics.ui_text_xs
    } else {
        metrics.ui_text_sm
    };
    let mut button = div()
        .h(px(height))
        .when_some(width, |this, width| this.w(px(width)))
        .px(px(padding_x))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(font_size))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(text)
        .opacity(if options.disabled { 0.5 } else { 1.0 })
        // Tauri/shadcn disabled buttons use opacity plus disabled pointer
        // semantics. Keep the shared primitive from advertising clickability
        // when feature code intentionally omits the mouse handler.
        .cursor(if options.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        });
    if modern && !options.disabled {
        button = match options.variant {
            ButtonVariant::Default | ButtonVariant::Destructive => {
                button.shadow(crate::surface::modern_primary_button_shadow(tokens))
            }
            ButtonVariant::Secondary => {
                button.shadow(crate::surface::modern_control_shadow(tokens))
            }
            ButtonVariant::Outline if !has_background => {
                button.shadow(crate::surface::modern_control_shadow(tokens))
            }
            _ => button,
        };
    }
    button
}

fn button_radius_px(tokens: &ThemeTokens, radius: ButtonRadius) -> f32 {
    match radius {
        ButtonRadius::None => 0.0,
        ButtonRadius::Sm => tokens.radii.sm,
        ButtonRadius::Md => tokens.radii.md,
    }
}

/// Applies zero-animation-frame tactile press dimming via GPUI's native
/// `.active(...)` state while leaving click activation instantaneous.
pub fn button_press_feedback<E: gpui::StatefulInteractiveElement>(button: E, disabled: bool) -> E {
    if disabled {
        button
    } else {
        button.active(|style| style.opacity(0.76))
    }
}

pub fn button_focus_visible<E: Styled>(tokens: &ThemeTokens, button: E, focused: bool) -> E {
    if !focused {
        return button;
    }
    // GPUI buttons are drawn from workspace-owned keyboard focus rather than
    // DOM :focus-visible, so the shared primitive applies the same ring when a
    // caller marks the action as keyboard-focused.
    button.shadow(tauri_focus_visible_ring(tokens))
}
