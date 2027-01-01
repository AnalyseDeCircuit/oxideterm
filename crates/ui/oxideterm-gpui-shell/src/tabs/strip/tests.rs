use super::*;
use gpui::{ScrollDelta, TestAppContext, point, size};
use std::cell::RefCell;

#[gpui::test]
fn leading_edge_notifies_after_wheel_and_scrollbar_updates_release_the_strip(
    cx: &mut TestAppContext,
) {
    let transitions = Rc::new(RefCell::new(Vec::new()));
    let events = transitions.clone();
    let (_, window) = cx.add_window_view(|_, cx: &mut Context<MeasuredTabStrip>| {
        let strip = cx.weak_entity();
        MeasuredTabStrip::new(
            |state, _, _| {
                let mut tokens = oxideterm_theme::default_tokens();
                tokens.apply_shell_style(oxideterm_theme::UiShellStyle::Modern);
                tokens.motion.enabled = false;
                let layout = state.layout(
                    (0..4).map(|n| (TabId(n), 180.)),
                    None,
                    &tokens,
                    web_time::Instant::now(),
                );
                let visuals = (0..4)
                    .map(|i| TabVisual {
                        progress: None,
                        activity: None,
                        title: format!("Tab {i}"),
                        tooltip: None,
                        icon: div().into_any_element(),
                        status: None,
                        env_color: None,
                        bell: false,
                        unread: false,
                        closeable: false,
                        draggable: true,
                        detachable: false,
                    })
                    .collect();
                Some(TabStripFrame {
                    tokens,
                    layout,
                    visuals,
                    active: Some(TabId(0)),
                    supports_detach: false,
                    background: rgb(0),
                    divider: rgb(0),
                    active_background: rgb(0),
                    idle_background: rgb(0),
                    translucent: true,
                    placement: TabStripPlacement::Titlebar,
                    leading_margin: 0.,
                    filler: None,
                    quick_actions: None,
                    quick_actions_width: 0.,
                })
            },
            move |request, _, cx| match request {
                ShellTabRequest::LeadingEdgeChanged => {
                    let settled = strip.upgrade().unwrap().read(cx).leading_edge_settled();
                    events.borrow_mut().push(settled);
                }
                ShellTabRequest::DragChanged => panic!("scrolling must not change a tab drag"),
                _ => {}
            },
        )
    });
    window.simulate_resize(size(px(320.), px(36.)));
    window.update(|w, app| w.draw(app).clear(app));
    let viewport = window
        .debug_bounds("workspace-tab-scroll-viewport")
        .unwrap();
    for dx in [-48., -48., 120.] {
        window.simulate_event(ScrollEvent {
            position: viewport.center(),
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            ..Default::default()
        });
    }
    assert_eq!(*transitions.borrow(), [false, true]);
    let track = point(viewport.right() - px(24.), viewport.bottom() - px(2.));
    window.simulate_mouse_down(track, MouseButton::Left, Default::default());
    let origin = point(viewport.left() + px(8.), track.y);
    window.simulate_mouse_move(origin, MouseButton::Left, Default::default());
    window.simulate_mouse_up(origin, MouseButton::Left, Default::default());
    assert_eq!(*transitions.borrow(), [false, true, false, true]);
}
