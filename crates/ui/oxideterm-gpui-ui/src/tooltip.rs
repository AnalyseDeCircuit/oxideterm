use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Div, ParentElement, Render, Styled, Window, div,
    prelude::*, px, rgb,
};
use oxideterm_theme::ThemeTokens;

struct TooltipView {
    tokens: ThemeTokens,
    label: String,
    shortcut: Option<String>,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl gpui::IntoElement {
        tooltip_content(&self.tokens, self.label.clone(), self.shortcut.clone())
    }
}

pub fn tooltip_view(
    tokens: ThemeTokens,
    label: impl Into<String>,
    shortcut: Option<String>,
    cx: &mut App,
) -> AnyView {
    // GPUI mounts native tooltips at the window layer, keeping them outside
    // scroll masks and other clipped feature subtrees.
    cx.new(|_| TooltipView {
        tokens,
        label: label.into(),
        shortcut,
    })
    .into()
}

pub fn tooltip_content(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    shortcut: Option<String>,
) -> AnyElement {
    let label = label.into();
    let animation_id = "tooltip-enter";
    let tooltip = tooltip_surface(tokens, label, shortcut);
    crate::motion::popover_zoom_enter(tokens, animation_id, tooltip, 4.0, gpui::point(0.5, 0.5))
}

/// Unanimated surface for owners that retain tooltips through an exit transition.
pub fn tooltip_surface(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    shortcut: Option<String>,
) -> Div {
    let modern = tokens.is_modern_shell();
    let label = label.into();
    let border_color = if modern && !tokens.ui.is_light() {
        gpui::rgba(0xffffff22)
    } else if modern {
        crate::surface::control_border_color(tokens)
    } else {
        rgb(tokens.ui.border)
    };
    crate::surface::material_surface(tokens, div(), crate::surface::MaterialRole::Popover)
        .rounded(px(if modern {
            tokens.radii.md.max(8.0)
        } else {
            tokens.radii.sm
        }))
        .border_1()
        .border_color(border_color)
        .px(px(tokens.metrics.ui_tooltip_padding_x))
        .py(px(tokens.metrics.ui_tooltip_padding_y))
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(tokens.ui.text))
        .shadow(crate::surface::theme_overlay_shadow(tokens))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(tokens.spacing.two))
                .child(label)
                .when_some(shortcut, |row, shortcut| {
                    row.child(
                        div()
                            .ml_auto()
                            .rounded(px(if modern {
                                tokens.radii.xs.max(4.0)
                            } else {
                                tokens.radii.xs
                            }))
                            .border_1()
                            .border_color(if modern {
                                crate::surface::control_border_color(tokens)
                            } else {
                                rgb(tokens.ui.border)
                            })
                            .bg(if modern {
                                crate::surface::control_soft_fill_color(tokens)
                            } else {
                                rgb(tokens.ui.bg)
                            })
                            .px(px(tokens.spacing.one))
                            .py(px(tokens.spacing.one / 2.0))
                            .text_size(px(tokens.metrics.ui_tooltip_shortcut_font_size))
                            .text_color(rgb(tokens.ui.text_muted))
                            .child(shortcut),
                    )
                }),
        )
}
