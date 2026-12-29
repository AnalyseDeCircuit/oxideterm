use gpui::{
    BoxShadow, CursorStyle, Div, ElementId, InteractiveElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, point, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_theme::ThemeTokens;

const CHECKBOX_UNCHECKED_BG_ALPHA: u32 = 0x00; // Tauri unchecked root has no background class.
const CHECKBOX_CHECKED_BG_ALPHA: u32 = 0xff; // Tauri data-[state=checked]:bg-theme-accent.
const CHECKBOX_DISABLED_OPACITY: f32 = 0.5; // Tauri disabled:opacity-50.
const CHECKBOX_ENABLED_OPACITY: f32 = 1.0;
const CHECKBOX_FOCUS_RING_ALPHA: u32 = 0xb3; // Tauri focus-visible:ring-theme-accent/70.
const CHECKBOX_FOCUS_RING_WIDTH: f32 = 2.0; // Tauri focus-visible:ring-2.
const CHECKBOX_FOCUS_RING_OFFSET: f32 = 1.0; // Tauri focus-visible:ring-offset-1.
const CHECKBOX_UNCHECKED_BORDER_ALPHA: u32 = 0xe6;
const CHECKBOX_ICON_PATH: &str = "lucide/check.svg";
const CHECKBOX_INDETERMINATE_MARK_WIDTH: f32 = 8.0;
const CHECKBOX_INDETERMINATE_MARK_HEIGHT: f32 = 2.0;

/// Visual mark state for binary and group-level checkbox controls.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CheckboxState {
    #[default]
    Unchecked,
    Checked,
    Indeterminate,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CheckboxOptions {
    pub focused: bool,
    pub disabled: bool,
}

pub fn checkbox(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    label: String,
    checked: bool,
) -> Stateful<Div> {
    checkbox_with(tokens, id, label, checked, CheckboxOptions::default())
}

pub fn checkbox_with(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    label: String,
    checked: bool,
    options: CheckboxOptions,
) -> Stateful<Div> {
    checkbox_with_state(
        tokens,
        id,
        label,
        if checked {
            CheckboxState::Checked
        } else {
            CheckboxState::Unchecked
        },
        options,
    )
}

/// Renders a checkbox that can communicate a partially selected group.
pub fn checkbox_with_state(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    label: String,
    state: CheckboxState,
    options: CheckboxOptions,
) -> Stateful<Div> {
    let theme = tokens.ui;
    let has_label = !label.is_empty();
    let selected = state != CheckboxState::Unchecked;
    let id = id.into();
    // Labels can be empty, duplicated, translated, or changed while the control lives.
    let mark_animation_id =
        ElementId::NamedChild(std::sync::Arc::new(id.clone()), "checkbox-mark".into());
    // Derive symmetric insets from the border-inset content box so Taffy snaps the
    // checkmark and indeterminate bar evenly on both sides at fractional DPI scales.
    let inner_box = (tokens.metrics.ui_checkbox_size - 2.0).max(0.0);
    let check_inset = ((inner_box - tokens.metrics.ui_checkbox_icon_size) / 2.0).max(0.0);
    let indeterminate_inset_y = ((inner_box - CHECKBOX_INDETERMINATE_MARK_HEIGHT) / 2.0).max(0.0);
    let mark = match state {
        CheckboxState::Indeterminate => div()
            .size_full()
            .py(px(indeterminate_inset_y))
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(CHECKBOX_INDETERMINATE_MARK_WIDTH))
                    .h_full()
                    .rounded_full()
                    .bg(rgb(theme.accent_text)),
            )
            .into_any_element(),
        CheckboxState::Checked | CheckboxState::Unchecked => {
            // Keep the check mounted so both checking and unchecking can
            // animate without delaying the input state transition.
            div()
                .size_full()
                .p(px(check_inset))
                .child(crate::motion::animated_checkmark(
                    tokens,
                    mark_animation_id,
                    svg()
                        .path(CHECKBOX_ICON_PATH)
                        .size_full()
                        .text_color(rgb(theme.accent_text)),
                    state == CheckboxState::Checked,
                ))
                .into_any_element()
        }
    };
    let toggled = match state {
        CheckboxState::Unchecked => gpui::Toggled::False,
        CheckboxState::Checked => gpui::Toggled::True,
        CheckboxState::Indeterminate => gpui::Toggled::Mixed,
    };
    let modern = tokens.is_modern_shell();
    let unchecked_border = if modern {
        if theme.is_light() {
            crate::surface::color_with_alpha(theme.border_strong, 0x85)
        } else {
            rgba(0xffffff3d)
        }
    } else {
        // Derive a high-contrast boundary from theme text instead of passive dividers.
        rgba((theme.text << 8) | CHECKBOX_UNCHECKED_BORDER_ALPHA)
    };
    let checkbox = div()
        .id(id)
        .role(gpui::Role::CheckBox)
        .aria_toggled(toggled)
        .flex()
        .flex_row()
        .items_center()
        .cursor(if options.disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        })
        .opacity(if options.disabled {
            CHECKBOX_DISABLED_OPACITY
        } else {
            CHECKBOX_ENABLED_OPACITY
        })
        .child(
            div()
                .size(px(tokens.metrics.ui_checkbox_size))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(if modern {
                    tokens.radii.modern_scaled(5.0, 8.0)
                } else {
                    tokens.radii.xs
                }))
                .border_1()
                .border_color(if selected {
                    rgb(theme.accent)
                } else {
                    unchecked_border
                })
                .bg(if selected {
                    rgba((theme.accent << 8) | CHECKBOX_CHECKED_BG_ALPHA)
                } else if modern {
                    crate::surface::control_field_fill_color(tokens)
                } else {
                    rgba((theme.bg << 8) | CHECKBOX_UNCHECKED_BG_ALPHA)
                })
                .when(options.focused, |box_el| {
                    box_el.shadow(checkbox_focus_ring(tokens))
                })
                .when(!options.focused && modern && selected, |box_el| {
                    box_el.shadow(crate::surface::modern_primary_button_shadow(tokens))
                })
                .child(mark),
        );

    if has_label {
        checkbox.aria_label(label.clone()).gap_2().child(
            div()
                .text_size(px(tokens.metrics.ui_text_sm))
                .text_color(rgb(theme.text))
                .child(label),
        )
    } else {
        checkbox
    }
}

fn checkbox_focus_ring(tokens: &ThemeTokens) -> Vec<BoxShadow> {
    let zero = point(px(0.0), px(0.0));
    vec![
        BoxShadow {
            color: rgb(tokens.ui.bg).into(),
            offset: zero,
            blur_radius: px(0.0),
            spread_radius: px(CHECKBOX_FOCUS_RING_OFFSET),
            inset: false,
        },
        BoxShadow {
            color: rgba((tokens.ui.accent << 8) | CHECKBOX_FOCUS_RING_ALPHA).into(),
            offset: zero,
            blur_radius: px(0.0),
            spread_radius: px(CHECKBOX_FOCUS_RING_OFFSET + CHECKBOX_FOCUS_RING_WIDTH),
            inset: false,
        },
    ]
}
