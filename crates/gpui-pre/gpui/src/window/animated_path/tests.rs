use super::*;
use crate::{PathBuilder, ScaledPixels, Scene, TestAppContext, canvas, fill, rgb};

fn rectangle(x: f32) -> Path<Pixels> {
    let mut path = PathBuilder::fill();
    path.move_to(point(px(x), px(10.0)));
    path.line_to(point(px(x + 5.0), px(10.0)));
    path.line_to(point(px(x + 5.0), px(20.0)));
    path.line_to(point(px(x), px(20.0)));
    path.close();
    path.build().unwrap()
}

struct AnimatedView {
    renders: Rc<Cell<usize>>,
    updates: Rc<Cell<usize>>,
    show: bool,
}

impl Render for AnimatedView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let updates = self.updates.clone();
        let show = self.show;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.paint_layer(bounds, |window| {
                    window.paint_quad(fill(bounds, rgb(0x0000ff)));
                    if show {
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            window.with_element_opacity(Some(0.5), |window| {
                                let updates = updates.clone();
                                window.paint_animated_path(
                                    rectangle(-10.0),
                                    rgb(0xff0000),
                                    move |_, _| {
                                        let frame = updates.get() + 1;
                                        updates.set(frame);
                                        (frame < 3).then(|| rectangle(10.0 + frame as f32 * 10.0))
                                    },
                                );
                            });
                        });
                    }
                    window.paint_quad(fill(
                        Bounds::new(point(px(20.0), px(10.0)), size(px(10.0), px(10.0))),
                        rgb(0xffffff),
                    ));
                });
            },
        )
        .size(px(100.0))
    }
}

#[gpui::test]
fn animated_path_updates_scene_without_rendering_and_releases_omitted_motion(
    cx: &mut TestAppContext,
) {
    let renders = Rc::new(Cell::new(0));
    let updates = Rc::new(Cell::new(0));
    let (view, cx) = cx.add_window_view(|_, _| AnimatedView {
        renders: renders.clone(),
        updates: updates.clone(),
        show: true,
    });
    cx.simulate_scale_factor_change(1.75);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let before = renders.get();
    cx.update(|window, cx| {
        assert!(
            window.rendered_frame.scene.paths.is_empty(),
            "initial geometry is outside the mask"
        );
        let paint = window
            .rendered_frame
            .scene
            .retained_path_scene_id()
            .unwrap();
        let white = window
            .rendered_frame
            .scene
            .quads
            .iter()
            .find(|quad| quad.background == rgb(0xffffff).into())
            .unwrap()
            .clone();
        assert_eq!(window.simulate_next_frame(cx), 1);
        assert!(
            !window.invalidator.is_dirty(),
            "paint motion must not invalidate the root view"
        );
        assert!(window.needs_present.get());
        assert_eq!(
            window.rendered_frame.scene.retained_path_scene_id(),
            Some(paint)
        );
        let path = &window.rendered_frame.scene.paths[0];
        assert_eq!(
            path.bounds.origin,
            point(ScaledPixels(35.0), ScaledPixels(17.5))
        );
        assert_eq!(path.color, Background::from(rgb(0xff0000)).opacity(0.5));
        assert_eq!(
            path.content_mask.bounds.size,
            size(ScaledPixels(175.0), ScaledPixels(175.0))
        );
        assert!(
            path.order < white.order,
            "later foreground must cover newly occupied path pixels"
        );
        assert_eq!(
            window
                .rendered_frame
                .scene
                .quads
                .iter()
                .find(|quad| quad.background == rgb(0xffffff).into())
                .unwrap()
                .bounds,
            white.bounds
        );
    });
    assert_eq!(renders.get(), before);
    cx.update(|window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 1);
        assert_eq!(
            window.rendered_frame.scene.paths[0].bounds.origin.x,
            ScaledPixels(52.5)
        );
        assert_eq!(window.simulate_next_frame(cx), 1);
        let scene = &window.rendered_frame.scene;
        assert!(
            scene.paths.is_empty(),
            "finished motion leaves no backend path batch"
        );
        let mut replay = Scene::default();
        replay.replay(0..scene.len(), scene);
        replay.finish();
        assert!(
            replay.paths.is_empty(),
            "cached replay must not resurrect finished motion"
        );
        assert_eq!(window.simulate_next_frame(cx), 0);
    });
    updates.set(0);
    view.update(cx, |view, cx| {
        view.show = true;
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.update(cx, |view, cx| {
        view.show = false;
        cx.notify();
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.animated_paths.is_empty());
        window.simulate_next_frame(cx);
        assert_eq!(window.simulate_next_frame(cx), 0);
    });
    assert_eq!(
        updates.get(),
        0,
        "a path omitted by the next draw must never run again"
    );
}

#[gpui::test]
fn repaint_owns_the_step_even_when_a_later_frame_callback_invalidates(cx: &mut TestAppContext) {
    let renders = Rc::new(Cell::new(0));
    let updates = Rc::new(Cell::new(0));
    let handle = cx.add_window(|_, _| AnimatedView {
        renders: renders.clone(),
        updates: updates.clone(),
        show: true,
    });
    let handle: crate::AnyWindowHandle = handle.into();
    let native = cx.test_window(handle);
    handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.on_next_frame(|window, _| window.refresh());
        })
        .unwrap();
    let before = renders.get();
    let frame = || {
        native.simulate_frame_request(crate::RequestFrameOptions {
            require_presentation: true,
            ..Default::default()
        })
    };
    frame();
    assert_eq!(renders.get(), before + 1);
    assert_eq!(
        updates.get(),
        0,
        "the superseded target must not consume this frame"
    );
    frame();
    assert_eq!(renders.get(), before + 1);
    assert_eq!(updates.get(), 1);
}

#[test]
fn animated_path_replay_preserves_transform_order_and_bounded_operations() {
    let mut ids = SlotMap::<AnimatedPathId, ()>::with_key();
    let animation = ids.insert(());
    let mut path = rectangle(10.0).scale(1.0);
    path.content_mask = ContentMask {
        bounds: Bounds::new(
            point(ScaledPixels(0.0), ScaledPixels(0.0)),
            size(ScaledPixels(100.0), ScaledPixels(100.0)),
        ),
    };
    let mask = path.content_mask;
    let mut scene = Scene::default();
    scene.push_scale(2.0, point(ScaledPixels(0.0), ScaledPixels(0.0)));
    assert!(scene.insert_animated_path(animation, path));
    scene.pop_scale();
    let mut distant = rectangle(500.0).scale(1.0);
    distant.content_mask = ContentMask {
        bounds: Bounds::new(
            point(ScaledPixels(0.0), ScaledPixels(0.0)),
            size(ScaledPixels(1000.0), ScaledPixels(1000.0)),
        ),
    };
    scene.insert_primitive(distant);
    scene.finish();
    let mut next_path = rectangle(20.0).scale(1.0);
    next_path.content_mask = mask;
    scene.update_animated_path(0, Some(next_path));
    assert_eq!(
        scene
            .paths
            .iter()
            .find(|path| path.id == crate::PathId(0))
            .unwrap()
            .bounds
            .origin
            .x,
        ScaledPixels(40.0)
    );
    let mut clipped = rectangle(-20.0).scale(1.0);
    clipped.content_mask = mask;
    scene.update_animated_path(0, Some(clipped));
    for frame in 0..5 {
        let mut next = Scene::default();
        next.push_scale(3.0, point(ScaledPixels(0.0), ScaledPixels(0.0)));
        next.replay(0..scene.len(), &scene);
        next.pop_scale();
        next.finish();
        if frame == 0 {
            assert_eq!(next.paths.len(), 1);
            assert_eq!(next.paths[0].bounds.origin.x, ScaledPixels(1500.0));
            let mut visible = rectangle(20.0).scale(1.0);
            visible.content_mask = mask;
            next.update_animated_path(0, Some(visible));
        }
        let animated = next
            .paths
            .iter()
            .find(|path| path.id == crate::PathId(0))
            .unwrap();
        assert_eq!(animated.bounds.origin.x, ScaledPixels(60.0));
        assert_eq!(animated.content_mask.bounds.size.width, ScaledPixels(300.0));
        assert_eq!(
            next.len(),
            2,
            "cached replay must not grow nested reservations"
        );
        scene = next;
    }
}
