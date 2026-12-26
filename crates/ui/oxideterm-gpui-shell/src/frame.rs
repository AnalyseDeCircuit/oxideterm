use crate::{ShellContent, host::FrameSource};
use gpui::{
    AnyElement, App, Context, CursorStyle, FocusHandle, Focusable, MouseButton, Window, div,
    prelude::*, px,
};

pub struct WorkspaceShell {
    focus: FocusHandle,
    frame: Box<FrameSource>,
}

impl WorkspaceShell {
    pub fn new(
        focus: FocusHandle,
        frame: impl Fn(&mut Window, &mut App) -> ShellContent + 'static,
    ) -> Self {
        Self {
            focus,
            frame: Box::new(frame),
        }
    }
}

impl Focusable for WorkspaceShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for WorkspaceShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slots = match (self.frame)(window, cx) {
            ShellContent::Exclusive(screen) => return screen,
            ShellContent::Frame(slots) => slots,
        };
        let env = slots.environment;
        let chrome =
            |slot: Option<AnyElement>| slot.map(|child| lock_chrome(child, env.chrome_locked));
        let mut left = slots.left_panel;
        let mut right = slots.right_panel;
        let mut left_rail = slots.left_rail;
        let mut right_rail = slots.right_rail;
        let mut overlays: [Option<AnyElement>; 2] = [None, None];
        // Split groups render their strips inside the center instead of the tab bar slot.
        let toolbar = if !env.tabbar_visible {
            0.
        } else {
            env.tokens.metrics.tabbar_height
        };
        for (index, (physical_left, rail, panel)) in [
            (true, &mut left_rail, &mut left),
            (false, &mut right_rail, &mut right),
        ]
        .into_iter()
        .enumerate()
        {
            if panel.floating {
                let icons = chrome(rail.take()).map(|icons| {
                    // Separate the floating icon column from the panel header so its
                    // bottom hairline terminates cleanly at a vertical T-junction.
                    div()
                        .w(px(env.tokens.metrics.activity_bar_width))
                        .h_full()
                        .flex_none()
                        .overflow_hidden()
                        .when(physical_left, |col| col.border_r_1())
                        .when(!physical_left, |col| col.border_l_1())
                        .border_color(env.divider)
                        .child(icons)
                        .into_any_element()
                });
                let drawer = chrome(panel.drawer.take()).map(|drawer| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .child(drawer)
                        .into_any_element()
                });
                let surface = oxideterm_gpui_ui::surface::material_surface(
                    &env.tokens,
                    div()
                        .size_full()
                        .when(physical_left, |layer| layer.border_r_1())
                        .when(!physical_left, |layer| layer.border_l_1())
                        .border_color(gpui::rgb(env.tokens.ui.border))
                        .flex()
                        .flex_row()
                        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                            &env.tokens,
                        )),
                    oxideterm_gpui_ui::surface::MaterialRole::Popover,
                )
                .children(
                    if physical_left {
                        [icons, drawer]
                    } else {
                        [drawer, icons]
                    }
                    .into_iter()
                    .flatten(),
                );
                let animated = if let Some((motion, edge)) = panel.overlay_motion.take() {
                    motion.animate_overlay(
                        &env.tokens,
                        if physical_left {
                            "workspace-left-floating-sidebar-motion"
                        } else {
                            "workspace-right-floating-sidebar-motion"
                        },
                        panel.width,
                        edge,
                        surface,
                    )
                } else {
                    surface.into_any_element()
                };
                overlays[index] = Some(
                    div()
                        .absolute()
                        .top(px(toolbar))
                        .bottom_0()
                        .w(px(panel.width))
                        .when(physical_left, |layer| layer.left_0())
                        .when(!physical_left, |layer| layer.right_0())
                        .when(panel.floating_open, |layer| {
                            layer
                                .debug_selector(|| "workspace-sidebar-overlay".into())
                                .occlude()
                        })
                        .child(animated)
                        .into_any_element(),
                );
            }
        }
        let use_sheet = !env.zen_mode && env.tokens.is_modern_shell();
        let solid_chrome = env.chrome_background.a >= 0.99;
        let sheet_radius = env.tokens.radii.lg;
        let has_left_chrome = left_rail.is_some() || left.drawer.is_some();
        let has_right_chrome = right_rail.is_some() || right.drawer.is_some();
        let title_row = slots.title_row.filter(|_| !env.zen_mode);
        let top_gutter = if title_row.is_some() { 0.0 } else { 4.0 };
        let bottom_gutter = 6.0;
        let left_gutter = if has_left_chrome { 2.0 } else { 6.0 };
        let right_gutter = if has_right_chrome { 2.0 } else { 6.0 };
        let main_content = div()
            .flex_1()
            .debug_selector(|| "workspace-main-content".into())
            .relative()
            .overflow_hidden()
            .child(div().absolute().inset_0().child(slots.center))
            // Capture after terminal panes have had first refusal, below the
            // sidebar and its popovers. Ordinary controls still get the press.
            .children(left.content_press.or(right.content_press));
        let center = if use_sheet {
            // Frame the workspace tab strip and active canvas inside one
            // cohesive rounded sheet over the unified matte outer chrome.
            let sheet = div()
                .flex_1()
                .size_full()
                .relative()
                .rounded(px(sheet_radius))
                .when(solid_chrome, |sheet| {
                    sheet
                        .bg(gpui::rgb(env.tokens.ui.bg))
                        .shadow(oxideterm_gpui_ui::surface::theme_card_shadow(&env.tokens))
                })
                .child(
                    div()
                        .size_full()
                        .relative()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .children(slots.tab_bar)
                        .child(main_content)
                        // GPUI clips children to rectangular bounds rather than corner radii;
                        // in solid mode, mask the four outer corner triangles with the exact
                        // chrome fill so square child backgrounds never bleed past the curve.
                        .when(solid_chrome, |clip| {
                            clip.child(
                                div()
                                    .absolute()
                                    .inset(px(-sheet_radius))
                                    .rounded(px(sheet_radius * 2.0))
                                    .border(px(sheet_radius))
                                    .border_color(env.chrome_background),
                            )
                        }),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(sheet_radius))
                        .border_1()
                        .border_color(env.divider),
                );
            div()
                .flex_1()
                .min_w(px(env.tokens.metrics.min_main_width))
                .h_full()
                .flex()
                .flex_col()
                .pt(px(top_gutter))
                .pb(px(bottom_gutter))
                .pl(px(left_gutter))
                .pr(px(right_gutter))
                .when(solid_chrome, |gutter| gutter.bg(env.chrome_background))
                .child(sheet)
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .min_w(px(env.tokens.metrics.min_main_width))
                .overflow_hidden()
                .children(slots.tab_bar)
                .child(main_content)
        };
        slots
            .root
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .children(slots.background)
            .children(title_row)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .relative()
                    .flex_row()
                    .overflow_hidden()
                    .when(use_sheet && solid_chrome, |row| row.bg(env.chrome_background))
                    .children(chrome(left_rail))
                    .children(chrome(left.drawer))
                    .child(center)
                    .children(chrome(right.drawer))
                    .children(chrome(right_rail))
                    .children(overlays.into_iter().flatten()),
            )
            .children(left.handle)
            .children(right.handle)
            .children(slots.overlays.ordered())
            .into_any_element()
    }
}
fn lock_chrome(element: AnyElement, locked: bool) -> AnyElement {
    if !locked {
        return element;
    }
    div()
        .relative()
        .h_full()
        .flex_none()
        .child(div().h_full().opacity(0.42).child(element))
        .child(
            div()
                .absolute()
                .inset_0()
                .cursor(CursorStyle::OperationNotAllowed)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation()),
        )
        .into_any_element()
}
