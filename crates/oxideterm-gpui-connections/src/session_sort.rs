//! Active-session ordering, independent from the saved-connection catalog.
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    modal::popover_backdrop,
    select::{select_option, select_option_action, select_overlay_popup},
};
use oxideterm_i18n::I18n;
use oxideterm_settings::SessionSortOrder;
use oxideterm_theme::ThemeTokens;

const SESSION_SORT_OPTIONS: [(SessionSortOrder, &str); 4] = [
    (SessionSortOrder::Default, "sidebar.sort.default"),
    (
        SessionSortOrder::NameAscending,
        "sidebar.sort.name_ascending",
    ),
    (
        SessionSortOrder::NameDescending,
        "sidebar.sort.name_descending",
    ),
    (
        SessionSortOrder::ConnectedFirst,
        "sidebar.sort.connected_first",
    ),
];
pub fn menu<H: 'static>(
    tokens: &ThemeTokens,
    i18n: &I18n,
    anchor: Point<Pixels>,
    selected: SessionSortOrder,
    motion_id: impl Into<ElementId>,
    pick: impl Fn(&mut H, Option<SessionSortOrder>, &mut Context<H>) + Copy + 'static,
    cx: &Context<H>,
) -> AnyElement {
    let mut popup = select_overlay_popup(tokens, 220.0);
    for (order, label) in SESSION_SORT_OPTIONS {
        popup = popup.child(select_option_action(
            select_option(tokens, i18n.t(label), order == selected),
            false,
            false,
            cx.listener(move |host, _, _, cx| {
                pick(host, Some(order), cx);
                cx.stop_propagation();
                cx.notify();
            }),
        ));
    }
    let close = move |host: &mut H, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<H>| {
        pick(host, None, cx);
        cx.stop_propagation();
        cx.notify();
    };
    popover_backdrop()
        .on_mouse_down(MouseButton::Left, cx.listener(close))
        .on_mouse_down(MouseButton::Right, cx.listener(close))
        .child(
            deferred(
                anchored()
                    .anchor(Corner::TopRight)
                    .position(anchor)
                    .offset(point(px(0.), px(4.)))
                    .position_mode(AnchoredPositionMode::Window)
                    .when(cfg!(target_family = "wasm"), |popup| {
                        popup.snap_to_window_with_margin(px(8.0))
                    })
                    .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                        tokens,
                        motion_id,
                        div().child(popup),
                        -6.0,
                        point(0.5, 0.0),
                    )),
            )
            .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
        )
        .into_any_element()
}
