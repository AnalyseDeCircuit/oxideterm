use super::*;
use crate::{ShellEnvironment, ShellFrameSlots};
use gpui::{TestAppContext, rgb, rgba, size};

#[gpui::test]
fn modern_sheet_clips_the_canvas_at_the_navigation_edge(cx: &mut TestAppContext) {
    let mut tokens = oxideterm_theme::default_tokens();
    tokens.apply_shell_style(oxideterm_theme::UiShellStyle::Modern);
    let chrome = rgba(0x080c2077);
    for (right, flush, shape) in [
        (false, false, gpui::CornerShape::Circular),
        (true, false, gpui::CornerShape::Continuous),
        (false, true, gpui::CornerShape::Circular),
    ] {
        let (_, window) = cx.add_window_view(|_, cx| {
            WorkspaceShell::new(cx.focus_handle(), move |_, _| {
                let rail = || {
                    div()
                        .w(px(40.))
                        .h_full()
                        .flex_none()
                        .bg(chrome)
                        .into_any_element()
                };
                let content = div().size_full().bg(rgba(0xfefefe88)).into_any_element();
                ShellContent::Frame(ShellFrameSlots {
                    environment: ShellEnvironment {
                        swap_sidebars: right,
                        tab_leading_inset: 0.,
                        attention: [false; 2],
                        tokens,
                        i18n: oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En),
                        zen_mode: false,
                        titlebar_visible: true,
                        tabbar_visible: true,
                        chrome_locked: false,
                        chrome_background: chrome,
                        divider: rgb(0),
                        left_divider: rgb(0),
                    },
                    root: div().id("sheet").bg(rgb(0x394166)),
                    background: None,
                    workbench_tint: None,
                    title_row: Some(div().h(px(32.)).flex_none().bg(chrome).into_any_element()),
                    left_rail: (!right).then(rail),
                    left_panel: Default::default(),
                    tab_bar: None,
                    tabs_in_titlebar: true,
                    flush_active_leading_tab: flush,
                    active_titlebar_tab_opening: flush.then(|| {
                        std::rc::Rc::new(|_: &App| Some((41.0_f32, 159.0_f32)))
                            as std::rc::Rc<dyn Fn(&App) -> Option<(f32, f32)>>
                    }),
                    center: oxideterm_gpui_ui::surface::tab_canvas_surface(&tokens, content),
                    right_panel: Default::default(),
                    right_rail: right.then(rail),
                    overlays: Default::default(),
                })
            })
        });
        window.simulate_resize(size(px(800.), px(256.)));
        window.update(|w, app| {
            w.set_corner_shape(shape);
            w.draw(app).clear(app);
            let scene = w.rendered_scene();
            let layers = &scene.filter_boundaries;
            #[cfg(target_os = "macos")]
            {
                use gpui::PlatformHeadlessRenderer;
                let mut renderer =
                    gpui_apple::metal_renderer::MetalHeadlessRenderer::new().unwrap();
                let img = renderer
                    .render_scene_to_image(
                        scene,
                        w.bounds().size.to_device_pixels(w.scale_factor()),
                    )
                    .unwrap();
                let x = |px: u32| if right { img.width() - 1 - px } else { px };
                let rail_x = (40. * w.scale_factor()) as u32;
                let top = (32. * w.scale_factor()) as u32;
                let outer = img.get_pixel(x(rail_x + 2), top);
                let rail = img.get_pixel(x(rail_x - 3), top);
                let inner = img.get_pixel(x(rail_x + 2), top + 64);
                let top_rim = img.get_pixel(x(rail_x + (180. * w.scale_factor()) as u32), top);
                assert_ne!(rail, inner);
                assert_eq!(outer, if flush { inner } else { rail });
                assert_ne!(top_rim, inner);
            }
            if flush {
                assert!(layers.is_empty());
                assert!(scene.shadows.is_empty());
            } else {
                let layer = &layers[0];
                assert!(layer.clip_rounded);
                assert_eq!(layer.corner_radii.top_left.0 > 0., !right);
                assert_eq!(layer.corner_radii.top_right.0 > 0., right);
                let tint = &scene.shadows[0];
                assert_eq!(tint.inset, 1);
                assert_eq!(tint.bounds.top(), layer.bounds.top());
                if right {
                    assert_eq!(tint.bounds.right(), layer.bounds.right());
                    assert_eq!(tint.corner_radii.top_right, layer.corner_radii.top_right);
                } else {
                    assert_eq!(tint.bounds.left(), layer.bounds.left());
                    assert_eq!(tint.corner_radii.top_left, layer.corner_radii.top_left);
                }
            }
        });
    }
}
