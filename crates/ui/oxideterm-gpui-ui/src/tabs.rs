use gpui::{
    AnimationExt, AnyElement, Div, ElementId, InteractiveElement, ParentElement, Styled, div,
    prelude::FluentBuilder as _, px, relative, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

pub fn segmented_tabs(tokens: &ThemeTokens) -> Div {
    tabs_list(tokens)
}

pub fn tabs_list(tokens: &ThemeTokens) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .h(px(tokens.metrics.ui_tabs_list_height))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .p(px(if modern { 3.0 } else { 2.0 }))
        .rounded(px(if modern {
            tokens.radii.md.max(8.0)
        } else {
            tokens.radii.md
        }))
        .border_1()
        .border_color(if modern && !tokens.ui.is_light() {
            rgba(0xffffff16)
        } else {
            crate::surface::control_border_color(tokens)
        })
        .bg(crate::surface::control_soft_fill_color(tokens))
        .text_color(rgb(tokens.ui.text_muted))
}

pub fn segmented_tab(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    tabs_trigger(tokens, label, selected)
}

pub fn tabs_trigger(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
    let pill_radius = if modern {
        tokens.radii.sm.max(6.0)
    } else {
        tokens.radii.sm
    };
    let active_pill_bg = if theme.is_light() {
        theme.bg_card
    } else {
        theme.bg_elevated
    };
    let active_pill = selected.then(|| {
        // Exempt the selected pill from enclosing TabSurface tint budgets so
        // segmented controls never dissolve into floating text over wallpapers.
        crate::surface::opaque_control_surface(
            div()
                .absolute()
                .inset_0()
                .rounded(px(pill_radius))
                .border_1()
                .border_color(if modern && !theme.is_light() {
                    rgba(0xffffff22)
                } else {
                    crate::surface::control_border_color(tokens)
                })
                .bg(rgb(active_pill_bg))
                .shadow(if modern {
                    crate::surface::modern_control_shadow(tokens)
                } else {
                    crate::surface::theme_card_shadow(tokens)
                }),
        )
    });
    div()
        .relative()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .cursor_pointer()
        .rounded(px(pill_radius))
        .px(px(tokens.metrics.ui_tabs_trigger_padding_x))
        .py(px(tokens.metrics.ui_tabs_trigger_padding_y))
        .bg(rgba(0x00000000))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(if selected {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(if selected {
            rgb(theme.text_heading)
        } else {
            rgb(theme.text_muted)
        })
        .when(!selected, |trigger| {
            trigger.hover(move |style| style.text_color(rgb(theme.text)))
        })
        .focus_visible(move |style| style.shadow(focus_ring))
        .when_some(active_pill, |trigger, pill| trigger.child(pill))
        .child(div().relative().child(label))
}

pub fn tabs_content(tokens: &ThemeTokens, content: impl gpui::IntoElement) -> Div {
    div().mt(px(tokens.spacing.two)).child(content)
}

/// Computes an equal-cell total width for `spring_tabs_list` so no localized
/// segment label clips while the sliding indicator travels in exact `1 / N` steps.
pub fn spring_tabs_width<'a>(
    tokens: &ThemeTokens,
    min_width: f32,
    max_width: f32,
    labels: impl IntoIterator<Item = &'a str>,
) -> f32 {
    crate::segmented_control::estimate_segmented_control_width(
        tokens,
        min_width,
        max_width,
        false,
        labels.into_iter().map(|label| (label, None)),
    )
}

/// Trigger styled for use inside `spring_tabs_list`, where a single shared pill
/// glides behind the labels via retained GPUI spring physics.
pub fn spring_tabs_trigger(tokens: &ThemeTokens, label: String, selected: bool) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let focus_ring = crate::button::tauri_focus_visible_ring(tokens);
    let pill_radius = if modern {
        tokens.radii.sm.max(6.0)
    } else {
        tokens.radii.sm
    };
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .cursor_pointer()
        .rounded(px(pill_radius))
        .px(px(tokens.metrics.ui_tabs_trigger_padding_x))
        .py(px(tokens.metrics.ui_tabs_trigger_padding_y))
        .bg(rgba(0x00000000))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(if selected {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(if selected {
            rgb(theme.text_heading)
        } else {
            rgb(theme.text_muted)
        })
        .when(!selected, |trigger| {
            trigger.hover(move |style| style.text_color(rgb(theme.text)))
        })
        .focus_visible(move |style| style.shadow(focus_ring))
        .child(div().relative().truncate().child(label))
}

/// Equal-width segmented tab track with a retained spring-driven active pill.
/// GPUI retains spring position and velocity per `id`, so switching options
/// glides smoothly without caller-owned animation state.
pub fn spring_tabs_list(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    active_index: Option<usize>,
    width: f32,
    items: Vec<AnyElement>,
) -> Div {
    spring_tabs_list_inner(tokens, id, active_index, Some(width), items)
}

/// Full-width equal-cell variant of `spring_tabs_list` for panels and forms
/// where the segmented control stretches across its parent container.
pub fn spring_tabs_list_fill(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    active_index: Option<usize>,
    items: Vec<AnyElement>,
) -> Div {
    spring_tabs_list_inner(tokens, id, active_index, None, items)
}

fn spring_tabs_list_inner(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    active_index: Option<usize>,
    width: Option<f32>,
    items: Vec<AnyElement>,
) -> Div {
    let count = items.len().max(1);
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let pill_radius = if modern {
        tokens.radii.sm.max(6.0)
    } else {
        tokens.radii.sm
    };
    let active_pill_bg = if theme.is_light() {
        theme.bg_card
    } else {
        theme.bg_elevated
    };
    let active_pill_border = if modern && !theme.is_light() {
        rgba(0xffffff22)
    } else {
        crate::surface::control_border_color(tokens)
    };
    let active_pill_shadow = if modern {
        crate::surface::modern_control_shadow(tokens)
    } else {
        crate::surface::theme_card_shadow(tokens)
    };
    let item_fraction = 1.0 / count as f32;
    let id = id.into();
    let indicator = active_index.map(|index| {
        let clamped = index.min(count - 1);
        let target_left = clamped as f32 * item_fraction;
        let pill = crate::surface::opaque_control_surface(
            div()
                .size_full()
                .rounded(px(pill_radius))
                .border_1()
                .border_color(active_pill_border)
                .bg(rgb(active_pill_bg))
                .shadow(active_pill_shadow),
        );
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(item_fraction))
            .child(pill)
            .with_spring(
                (id.clone(), "spring-pill"),
                crate::motion::glide_spring(tokens, target_left).with_epsilon(0.0005),
                |element, left| element.left(relative(left)),
            )
    });
    let inner = div()
        .relative()
        .size_full()
        .flex()
        .flex_row()
        .items_center()
        .children(indicator)
        .children(items);
    let track = tabs_list(tokens).gap_0().child(inner);
    match width {
        Some(width) => track.w(px(width)),
        None => track.w_full().min_w_0(),
    }
}
