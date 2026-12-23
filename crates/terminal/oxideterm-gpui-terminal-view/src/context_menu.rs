//! Ordered actions and the window-space portal are shared. Hosts supply only supported actions.
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    context_menu::*,
    modal::{TAURI_POPOVER_LAYER_PRIORITY, overlay_content_boundary},
};
use oxideterm_theme::ThemeTokens;
pub const WIDTH: f32 = 228.;
pub struct MenuBody {
    pub link: Option<AnyElement>,
    pub copy: AnyElement,
    pub paste: AnyElement,
    pub select_all: AnyElement,
    pub edit: Option<AnyElement>,
    pub ai: Option<AnyElement>,
    pub find: AnyElement,
    pub commands: Option<AnyElement>,
    pub session: Option<AnyElement>,
    pub encoding: Option<AnyElement>,
    pub clear: AnyElement,
}
impl MenuBody {
    pub fn render(self, tokens: &ThemeTokens, width: f32) -> Div {
        context_menu_event_boundary(
            context_menu_content(tokens)
                .w(px(width))
                .when_some(self.link, |menu, link| {
                    menu.child(link).child(context_menu_separator(tokens))
                })
                .child(self.copy)
                .child(self.paste)
                .child(self.select_all)
                .children(self.edit)
                .child(context_menu_separator(tokens))
                .children(self.ai)
                .child(self.find)
                .children(self.commands)
                .children(self.session)
                .children(self.encoding)
                .child(context_menu_separator(tokens))
                .child(self.clear),
        )
    }
}
pub fn portal<H: 'static>(
    tokens: &ThemeTokens,
    main_anchor: Point<Pixels>,
    popup: Div,
    submenu_overlay: Option<AnyElement>,
    menu_visible: bool,
    dismiss: fn(&mut H, &mut Context<H>),
    cx: &Context<H>,
) -> AnyElement {
    deferred(
        context_menu_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    dismiss(this, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    dismiss(this, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(main_anchor)
                    .position_mode(AnchoredPositionMode::Window)
                    .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                        tokens,
                        "terminal-context-menu-presence",
                        div().child(overlay_content_boundary(popup)),
                        0.0,
                        0.95,
                        gpui::point(0.0, 0.0),
                        oxideterm_gpui_ui::motion::MotionDuration::Micro,
                        menu_visible,
                    )),
            )
            .children(submenu_overlay),
    )
    .with_priority(TAURI_POPOVER_LAYER_PRIORITY)
    .into_any_element()
}

pub fn submenu_trigger<H: 'static>(
    tokens: &ThemeTokens,
    id: &'static str,
    icon_path: &'static str,
    label: String,
    open: bool,
    exiting: bool,
    show: impl Fn(&mut H, &mut Context<H>) + Copy + 'static,
    cx: &Context<H>,
) -> AnyElement {
    context_menu_item_with_icon(tokens, icon_path, label, false, exiting)
        .id(id)
        .w_full()
        .when(open, |row| row.bg(rgb(tokens.ui.bg_hover)))
        .child(
            gpui::svg()
                .path("lucide/chevron-right.svg")
                .size(px(tokens.metrics.ui_menu_indicator_size))
                .text_color(rgb(tokens.ui.text_muted)),
        )
        .on_hover(cx.listener(move |this, inside: &bool, _window, cx| {
            if *inside && !exiting {
                show(this, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                window.prevent_default();
                if !exiting {
                    show(this, cx);
                }
                cx.stop_propagation();
            }),
        )
        .into_any_element()
}
