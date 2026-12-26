use gpui::{prelude::*, *};
use oxideterm_theme::ThemeTokens;

pub fn select_popup<A: Clone + 'static>(
    tokens: &ThemeTokens,
    id: &'static str,
    anchor: oxideterm_gpui_ui::select::OverlayAnchor,
    highlighted: usize,
    options: impl IntoIterator<Item = (String, bool, A)>,
    hover: impl Fn(usize, &mut App) + Clone + 'static,
    select: impl Fn(A, &mut App) + Clone + 'static,
    dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    use oxideterm_gpui_ui::{
        modal::overlay_content_boundary,
        select::{
            select_option_action, select_option_highlighted,
            select_panel_overlay_popup_with_max_height,
        },
    };
    let width = f32::from(anchor.bounds.size.width).max(tokens.metrics.ui_select_min_width);
    let mut popup = select_panel_overlay_popup_with_max_height(
        tokens,
        width,
        tokens.metrics.ui_select_max_height,
    );
    for (index, (label, selected, action)) in options.into_iter().enumerate() {
        let hover = hover.clone();
        let select = select.clone();
        let row = select_option_highlighted(tokens, label, selected, highlighted == index)
            .on_mouse_move(move |_, _, cx| hover(index, cx));
        popup = popup.child(select_option_action(row, false, false, move |_, _, cx| {
            select(action.clone(), cx);
            cx.stop_propagation();
        }));
    }
    let dismiss = std::rc::Rc::new(dismiss);
    Some(overlay(
        tokens,
        id,
        anchor,
        overlay_content_boundary(popup),
        -4.,
        move |w, cx| dismiss(w, cx),
    ))
}

/// Keep trigger placement and outside-click handling identical for all select menus.
/// The feature owns its options, scroll position and entry motion.
pub(super) fn overlay(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    anchor: oxideterm_gpui_ui::select::OverlayAnchor,
    content: impl IntoElement,
    offset: f32,
    dismiss: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    use oxideterm_gpui_ui::modal::{TAURI_POPOVER_LAYER_PRIORITY, popover_backdrop};
    popover_backdrop()
        .on_mouse_down(MouseButton::Left, {
            let dismiss = dismiss.clone();
            move |_, window, cx| {
                dismiss(window, cx);
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            dismiss(window, cx);
            cx.stop_propagation();
        })
        .child(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(anchor.bounds.bottom_left())
                    .offset(point(
                        px(0.0),
                        px(if tokens.is_modern_shell() {
                            tokens.metrics.settings_select_popup_gap.max(6.0)
                        } else {
                            tokens.metrics.settings_select_popup_gap
                        }),
                    ))
                    .position_mode(AnchoredPositionMode::Window)
                    .when(cfg!(target_family = "wasm"), |popup| {
                        popup.snap_to_window_with_margin(px(8.))
                    })
                    .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                        tokens,
                        id,
                        div().child(content),
                        offset,
                        point(0.5, 0.0),
                    )),
            )
            .with_priority(TAURI_POPOVER_LAYER_PRIORITY),
        )
        .into_any_element()
}
