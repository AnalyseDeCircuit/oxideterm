// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use gpui::{AccessibleAction, App, Role, SharedString, StatefulInteractiveElement, Window};

use crate::{slider::SliderView, text_input::TextInputView};

/// Marks a stateful element as an accessible button and wires both pointer click
/// and AccessKit `Click` activation to the same callback.
pub fn clickable_button_a11y<E: StatefulInteractiveElement>(
    element: E,
    label: impl Into<SharedString>,
    on_activate: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    let on_activate = Rc::new(on_activate);
    let on_click = on_activate.clone();
    element
        .role(Role::Button)
        .aria_label(label)
        .on_click(move |_event, window, cx| {
            on_click(window, cx);
        })
        .on_a11y_action(AccessibleAction::Click, move |_data, window, cx| {
            on_activate(window, cx);
        })
}

/// Attaches `Role::Tab`, selection state, and 1-based set position/size to a stateful tab.
pub fn tab_a11y<E: StatefulInteractiveElement>(
    element: E,
    label: impl Into<SharedString>,
    selected: bool,
    index: usize,
    total: usize,
) -> E {
    let total = total.max(1);
    element
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(selected)
        .aria_position_in_set(index.min(total - 1) + 1)
        .aria_size_of_set(total)
}

/// Attaches `Role::Menu` and an accessible name to a stateful menu container.
pub fn menu_a11y<E: StatefulInteractiveElement>(element: E, label: impl Into<SharedString>) -> E {
    element.role(Role::Menu).aria_label(label)
}

/// Attaches `Role::MenuItem` and optional active-descendant tracking to a stateful menu row.
pub fn menu_item_a11y<E: StatefulInteractiveElement>(
    element: E,
    label: impl Into<SharedString>,
    active_descendant: bool,
) -> E {
    let element = element.role(Role::MenuItem).aria_label(label);
    if active_descendant {
        element.aria_active_descendant()
    } else {
        element
    }
}

/// Attaches `Role::Slider` with current value, bounds, and step to a stateful slider control.
pub fn slider_a11y<E: StatefulInteractiveElement>(
    element: E,
    label: impl Into<SharedString>,
    view: SliderView,
    step: f64,
) -> E {
    element
        .role(Role::Slider)
        .aria_label(label)
        .aria_numeric_value(f64::from(view.value))
        .aria_min_numeric_value(f64::from(view.min))
        .aria_max_numeric_value(f64::from(view.max))
        .aria_numeric_value_step(step)
}

/// Attaches `Role::TextInput` or `Role::PasswordInput` to a stateful single-line text field.
///
/// Security boundary: when `view.secret` is true, this uses `Role::PasswordInput` and never
/// populates `aria_value` so screen readers or AT-SPI clients cannot read secrets in plaintext.
pub fn text_input_a11y<E: StatefulInteractiveElement>(
    element: E,
    label: impl Into<SharedString>,
    view: &TextInputView<'_>,
) -> E {
    let element = element
        .role(if view.secret {
            Role::PasswordInput
        } else {
            Role::TextInput
        })
        .aria_label(label);
    let element = if !view.placeholder.is_empty() {
        element.aria_placeholder(view.placeholder.clone())
    } else {
        element
    };
    if view.secret {
        element
    } else {
        element.aria_value(view.value.to_owned())
    }
}
