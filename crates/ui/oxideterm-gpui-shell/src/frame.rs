use crate::{ShellContent, host::FrameSource};
#[cfg(test)]
mod tests;
use gpui::{
    AnyElement, App, Context, CursorStyle, FocusHandle, Focusable, MouseButton, Window, div,
    prelude::*, px,
};

/// Shared Modern workbench sheet outer border and internal split hairline,
/// smoothly blended across background luminance so light/dark crossfades stay
/// continuous and titlebar tabs match the sheet's vertical edge seamlessly.
pub(crate) fn modern_sheet_border_and_seam(
    tokens: &oxideterm_theme::ThemeTokens,
    solid_chrome: bool,
) -> (gpui::Rgba, gpui::Rgba) {
    let r = ((tokens.ui.bg >> 16) & 0xff) as f32 / 255.0;
    let g = ((tokens.ui.bg >> 8) & 0xff) as f32 / 255.0;
    let b = (tokens.ui.bg & 0xff) as f32 / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let light_t = ((luma - 0.18) / (0.65 - 0.18)).clamp(0.0, 1.0);
    let mix = |dark: gpui::Rgba, light: gpui::Rgba| gpui::Rgba {
        r: dark.r + (light.r - dark.r) * light_t,
        g: dark.g + (light.g - dark.g) * light_t,
        b: dark.b + (light.b - dark.b) * light_t,
        a: dark.a + (light.a - dark.a) * light_t,
    };
    let border = mix(
        gpui::rgba(0xffffff1c),
        gpui::rgba((tokens.ui.border_strong << 8) | 0xb3),
    );
    // Keep the internal split hairline noticeably softer than the outer
    // sheet rim while staying legible when both panes share `theme.bg`.
    let seam = mix(
        gpui::rgba(if solid_chrome { 0xffffff14 } else { 0xffffff0e }),
        gpui::rgba((tokens.ui.border_strong << 8) | if solid_chrome { 0x66 } else { 0x38 }),
    );
    (border, seam)
}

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
        // Split groups keep their strips in the center. Only a merged titlebar
        // already sits outside the overlay's coordinate space.
        let toolbar = if !env.tabbar_visible || slots.tabs_in_titlebar {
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
        let sheet_radius = oxideterm_gpui_ui::surface::modern_workspace_sheet_radius(&env.tokens);
        let title_row = slots.title_row.filter(|_| !env.zen_mode);
        // In Modern mode, dock the context sidebar and its tool rail inside the
        // workbench sheet alongside the main canvas (separated by 1px internal
        // hairlines), while navigation remains on the outer matte chrome.
        let sheet_left_rail = (use_sheet && env.swap_sidebars && !left.floating)
            .then(|| left_rail.take())
            .flatten();
        let sheet_left_drawer = (use_sheet && env.swap_sidebars && !left.floating)
            .then(|| left.drawer.take())
            .flatten();
        let sheet_right_drawer = (use_sheet && !env.swap_sidebars && !right.floating)
            .then(|| right.drawer.take())
            .flatten();
        let sheet_right_rail = (use_sheet && !env.swap_sidebars && !right.floating)
            .then(|| right_rail.take())
            .flatten();
        let nav_on_left = !env.swap_sidebars && (left_rail.is_some() || left.drawer.is_some());
        let nav_on_right = env.swap_sidebars && (right_rail.is_some() || right.drawer.is_some());
        let round_left = nav_on_left && !slots.flush_active_leading_tab;
        let sheet_bg = gpui::rgb(env.tokens.ui.bg);
        let glass_tint = (cfg!(target_os = "macos")
            && oxideterm_gpui_ui::in_app_frosted_glass_enabled())
        .then(|| oxideterm_gpui_ui::surface::in_app_frosted_glass_canvas_background(&env.tokens));
        // Pages and terminal panes own their own base colors, even in mixed splits.
        let tab_bar = match (
            slots.tab_bar,
            glass_tint.filter(|_| slots.background.is_none()),
        ) {
            (Some(bar), Some(tint)) => Some(
                div()
                    .w_full()
                    .flex_none()
                    .bg(tint)
                    .child(bar)
                    .into_any_element(),
            ),
            (bar, _) => bar,
        };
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
            let (sheet_border, internal_seam) =
                modern_sheet_border_and_seam(&env.tokens, solid_chrome);
            // Composite only the exposed hairlines over glass, not the entire sheet.
            let tint_line = |line: gpui::Rgba| {
                let Some(tint) = glass_tint else {
                    return line;
                };
                let base = tint.a * (1.0 - line.a);
                let alpha = line.a + base;
                gpui::Rgba {
                    r: (line.r * line.a + tint.r * base) / alpha,
                    g: (line.g * line.a + tint.g * base) / alpha,
                    b: (line.b * line.a + tint.b * base) / alpha,
                    a: alpha,
                }
            };
            let sheet_border = tint_line(sheet_border);
            let internal_seam = tint_line(internal_seam);
            // Frame the active canvas and docked context panel (AI / Host Tools)
            // inside one cohesive GPU-clipped rounded workbench sheet over the
            // matte outer navigation chrome.
            let main_column = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .children(tab_bar)
                .child(main_content);
            let sheet = div()
                .flex_1()
                .w_full()
                .min_h_0()
                .relative()
                .flex()
                .flex_row()
                .overflow_hidden()
                // Run flush to the window's right and bottom edges; round only
                // the inner corner where the workbench meets docked navigation,
                // unless the active first tab sits flush above it and absorbs
                // that corner into one continuous vertical left edge.
                .when(round_left, |sheet| {
                    sheet
                        .rounded_tl(px(sheet_radius))
                        .clip_rounded()
                        .border_l_1()
                })
                .when(nav_on_left && slots.flush_active_leading_tab, |sheet| {
                    sheet.border_l_1()
                })
                .when(nav_on_right, |sheet| {
                    sheet
                        .rounded_tr(px(sheet_radius))
                        .clip_rounded()
                        .border_r_1()
                })
                .when(solid_chrome, |sheet| sheet.bg(sheet_bg))
                .border_color(sheet_border)
                .when_some(chrome(sheet_left_rail), |sheet, rail| {
                    sheet.child(
                        div()
                            .flex_none()
                            .h_full()
                            .border_r_1()
                            .border_color(internal_seam)
                            .child(rail),
                    )
                })
                .when_some(chrome(sheet_left_drawer), |sheet, drawer| {
                    sheet.child(
                        div()
                            .flex_none()
                            .h_full()
                            .border_r_1()
                            .border_color(internal_seam)
                            .child(drawer),
                    )
                })
                .child(main_column)
                .when_some(chrome(sheet_right_drawer), |sheet, drawer| {
                    sheet.child(
                        div()
                            .flex_none()
                            .h_full()
                            .border_l_1()
                            .border_color(internal_seam)
                            .child(drawer),
                    )
                })
                .when_some(chrome(sheet_right_rail), |sheet, rail| {
                    sheet.child(
                        div()
                            .flex_none()
                            .h_full()
                            .border_l_1()
                            .border_color(internal_seam)
                            .child(rail),
                    )
                });
            div()
                .flex_1()
                .min_w(px(env.tokens.metrics.min_main_width))
                .min_h_0()
                .h_full()
                .relative()
                .flex()
                .flex_col()
                .when(solid_chrome, |gutter| gutter.bg(env.chrome_background))
                .when(
                    !solid_chrome && (round_left || nav_on_right) && sheet_radius > 0.,
                    |gutter| {
                        // Extend the rail tint only outside the clipped sheet. A negative
                        // spread makes a rounded hole; offset it to pin the hole's outer
                        // corner to the sheet, keeping the other three edges out of view.
                        let radius = px(sheet_radius);
                        let dx = if round_left { radius } else { -radius };
                        gutter.child(
                            div()
                                .absolute()
                                .top_0()
                                .when(round_left, |corner| corner.left_0())
                                .when(nav_on_right, |corner| corner.right_0())
                                .size(radius * 2.)
                                .shadow(vec![
                                    gpui::BoxShadow::new(dx, radius, env.chrome_background.into())
                                        .spread_radius(-radius)
                                        .inset(),
                                ]),
                        )
                    },
                )
                .child(sheet)
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .min_w(px(env.tokens.metrics.min_main_width))
                .overflow_hidden()
                .children(tab_bar)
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
                    .when(use_sheet && solid_chrome, |row| {
                        row.bg(env.chrome_background)
                    })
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
