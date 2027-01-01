use gpui::{
    AnyElement, App, Context, CursorStyle, Decorations, Entity, FocusHandle, Focusable,
    IntoElement, MouseButton, Render, ResizeEdge, Tiling, Window, div, prelude::*, px,
};

use super::*;

use oxideterm_gpui_platform::LINUX_CSD_SHADOW_SIZE;

const CLIENT_WINDOW_RESIZE_EDGE_SIZE: f32 = 6.0;
const CLIENT_WINDOW_RESIZE_CORNER_SIZE: f32 = 12.0;

fn client_window_resize_enabled(
    is_linux: bool,
    decorations: Decorations,
    maximized: bool,
    fullscreen: bool,
) -> bool {
    is_linux && matches!(decorations, Decorations::Client { .. }) && !maximized && !fullscreen
}

fn client_window_resize_edge_enabled(edge: ResizeEdge, tiling: Tiling) -> bool {
    match edge {
        ResizeEdge::Top => !tiling.top,
        ResizeEdge::TopRight => !tiling.top && !tiling.right,
        ResizeEdge::Right => !tiling.right,
        ResizeEdge::BottomRight => !tiling.bottom && !tiling.right,
        ResizeEdge::Bottom => !tiling.bottom,
        ResizeEdge::BottomLeft => !tiling.bottom && !tiling.left,
        ResizeEdge::Left => !tiling.left,
        ResizeEdge::TopLeft => !tiling.top && !tiling.left,
    }
}

fn client_window_resize_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn client_window_resize_tiling(window: &Window) -> Option<Tiling> {
    let decorations @ Decorations::Client { tiling } = window.window_decorations() else {
        return None;
    };
    client_window_resize_enabled(
        cfg!(target_os = "linux"),
        decorations,
        window.is_maximized(),
        window.is_fullscreen(),
    )
    .then_some(tiling)
}

pub(in crate::workspace) fn client_window_top_resize_inset(window: &Window) -> gpui::Pixels {
    // The resize layer sits above workspace content, including hover-only controls.
    if client_window_resize_tiling(window)
        .is_some_and(|tiling| client_window_resize_edge_enabled(ResizeEdge::Top, tiling))
    {
        px(CLIENT_WINDOW_RESIZE_EDGE_SIZE)
    } else {
        px(0.0)
    }
}

fn render_client_window_resize_handles(window: &Window) -> Option<AnyElement> {
    let tiling = client_window_resize_tiling(window)?;
    // Center each resize band on the visible edge, not the surface edge.
    let offset = |tiled| {
        if tiled {
            px(0.)
        } else {
            px(LINUX_CSD_SHADOW_SIZE - CLIENT_WINDOW_RESIZE_EDGE_SIZE)
        }
    };
    let edge_size = px(CLIENT_WINDOW_RESIZE_EDGE_SIZE * 2.);
    let corner_size = px(CLIENT_WINDOW_RESIZE_CORNER_SIZE);
    let gap = |tiled| if tiled { px(0.) } else { corner_size };
    let handle = |id, edge| {
        div()
            .id(id)
            .absolute()
            .occlude()
            .cursor(client_window_resize_cursor(edge))
            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                window.start_window_resize(edge);
                cx.stop_propagation();
            })
    };

    Some(
        div()
            .id("client-window-resize-handles")
            .absolute()
            .top(offset(tiling.top))
            .left(offset(tiling.left))
            .right(offset(tiling.right))
            .bottom(offset(tiling.bottom))
            .when(
                client_window_resize_edge_enabled(ResizeEdge::Top, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-top", ResizeEdge::Top)
                            .top_0()
                            .left(gap(tiling.left))
                            .right(gap(tiling.right))
                            .h(edge_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::Right, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-right", ResizeEdge::Right)
                            .top(gap(tiling.top))
                            .right_0()
                            .bottom(gap(tiling.bottom))
                            .w(edge_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::Bottom, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-bottom", ResizeEdge::Bottom)
                            .right(gap(tiling.right))
                            .bottom_0()
                            .left(gap(tiling.left))
                            .h(edge_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::Left, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-left", ResizeEdge::Left)
                            .top(gap(tiling.top))
                            .bottom(gap(tiling.bottom))
                            .left_0()
                            .w(edge_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::TopLeft, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-top-left", ResizeEdge::TopLeft)
                            .top_0()
                            .left_0()
                            .size(corner_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::TopRight, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-top-right", ResizeEdge::TopRight)
                            .top_0()
                            .right_0()
                            .size(corner_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::BottomRight, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-bottom-right", ResizeEdge::BottomRight)
                            .right_0()
                            .bottom_0()
                            .size(corner_size),
                    )
                },
            )
            .when(
                client_window_resize_edge_enabled(ResizeEdge::BottomLeft, tiling),
                |handles| {
                    handles.child(
                        handle("client-window-resize-bottom-left", ResizeEdge::BottomLeft)
                            .bottom_0()
                            .left_0()
                            .size(corner_size),
                    )
                },
            )
            .into_any_element(),
    )
}

fn frame_radii(tiling: Tiling, radius: gpui::Pixels) -> gpui::Corners<gpui::Pixels> {
    let corner = |edge| {
        if client_window_resize_edge_enabled(edge, tiling) {
            radius
        } else {
            px(0.)
        }
    };
    gpui::Corners {
        top_left: corner(ResizeEdge::TopLeft),
        top_right: corner(ResizeEdge::TopRight),
        bottom_left: corner(ResizeEdge::BottomLeft),
        bottom_right: corner(ResizeEdge::BottomRight),
    }
}

pub(in crate::workspace) fn render_resizable_window_content(
    content: AnyElement,
    session: &Entity<WorkspaceApp>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    if !cfg!(target_os = "linux") {
        return content;
    }
    let Decorations::Client { tiling } = window.window_decorations() else {
        if window.client_inset().is_some_and(|inset| inset != px(0.)) {
            window.set_client_inset(px(0.));
            window.set_client_corner_radii(Default::default());
        }
        return content;
    };
    // Native geometry suppresses the inset independently on each tiled edge.
    let shadow = px(LINUX_CSD_SHADOW_SIZE);
    window.set_client_inset(shadow);
    if tiling == Tiling::tiled() || window.is_maximized() || window.is_fullscreen() {
        window.set_client_corner_radii(Default::default());
        return content;
    }
    let session = session.read(cx);
    let radius = px(session.tokens.radii.md);
    let radii = frame_radii(tiling, radius);
    window.set_client_corner_radii(radii);
    let frame = div()
        .size_full()
        .overflow_hidden()
        .rounded_tl(radii.top_left)
        .rounded_tr(radii.top_right)
        .rounded_bl(radii.bottom_left)
        .rounded_br(radii.bottom_right)
        .when(radii != gpui::Corners::default(), |frame| {
            frame.clip_rounded()
        })
        .border_color(gpui::rgb(session.tokens.ui.border))
        .when(!tiling.top, |frame| frame.border_t_1())
        .when(!tiling.right, |frame| frame.border_r_1())
        .when(!tiling.bottom, |frame| frame.border_b_1())
        .when(!tiling.left, |frame| frame.border_l_1())
        .when(!tiling.is_tiled(), |frame| {
            let color = gpui::hsla(
                0.,
                0.,
                0.,
                if window.is_window_active() {
                    0.18
                } else {
                    0.12
                },
            );
            frame.shadow(vec![
                gpui::BoxShadow::new(px(0.), px(2.), color)
                    .blur_radius(px(10.))
                    .spread_radius(px(-1.)),
                gpui::BoxShadow::new(px(0.), px(1.), color).blur_radius(px(3.)),
            ])
        })
        .child(content);
    div()
        .size_full()
        .relative()
        .when(!tiling.top, |root| root.pt(shadow))
        .when(!tiling.right, |root| root.pr(shadow))
        .when(!tiling.bottom, |root| root.pb(shadow))
        .when(!tiling.left, |root| root.pl(shadow))
        .child(frame)
        // Keep native resize hit targets above content-owned overlays.
        .children(render_client_window_resize_handles(window))
        .into_any_element()
}

pub(in crate::workspace) fn observe_window_close(
    window: &Window,
    cx: &App,
    on_close: impl FnOnce(gpui::WindowId, &mut App) + 'static,
) -> Subscription {
    let window_id = window.window_handle().window_id();
    let mut on_close = Some(on_close);
    cx.on_window_closed(move |cx, closed_id| {
        if closed_id == window_id
            && let Some(on_close) = on_close.take()
        {
            // The window is already gone, and its session may still be updating.
            // Deliver cleanup after that update without re-entering the dead handle.
            cx.defer(move |cx| on_close(closed_id, cx));
        }
    })
}

/// Owns native-window state while retaining the shared workspace session.
pub(crate) struct WorkspaceWindowShell {
    session: Entity<WorkspaceApp>,
    focus_handle: FocusHandle,
    native_style: WorkspaceWindowNativeStyle,
    frame: Entity<WorkspaceShell>,
    _session_observation: Subscription,
    _background_observation: Subscription,
    _close_subscription: Subscription,
}

impl WorkspaceWindowShell {
    pub(crate) fn session_entity(&self) -> Entity<WorkspaceApp> {
        self.session.clone()
    }
    pub(crate) fn new(
        session: Entity<WorkspaceApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (focus_handle, background_cache_byte_limit) = session.read_with(cx, |session, _cx| {
            (
                session.focus_handle.clone(),
                session.render_policy.image_cache_bytes,
            )
        });
        let native_style = WorkspaceWindowNativeStyle::unapplied();
        let background =
            WorkspaceWindowBackgroundEntity::with_byte_limit(background_cache_byte_limit, cx);
        let session_observation = observe_window_session(&session, cx);
        let background_observation = observe_window_background(&background, cx);
        let window_handle = window.window_handle();
        let window_registration = session.update(cx, |session, _cx| {
            session.reserve_workspace_window(window_registry::WindowRole::Main)
        });
        let window_registered = session.update(cx, |session, cx| {
            let committed = session.commit_workspace_window(window_registration, window_handle, cx);
            if committed {
                session.handle_window_visibility_change(
                    window_handle.window_id(),
                    window.is_visible(),
                    cx,
                );
            }
            committed
        });
        debug_assert!(window_registered, "main window registration must commit");
        let session_on_close = session.clone();
        let close_subscription = observe_window_close(window, cx, move |window_id, cx| {
            session_on_close.update(cx, |session, cx| {
                session.finish_settings_slider_drag(cx);
                session.release_workspace_window(window_registration, window_id, cx);
            });
        });
        let frame = cx.new(|_| {
            let session = session.clone();
            WorkspaceShell::new(focus_handle.clone(), move |window, cx| {
                session.update(cx, |session, cx| {
                    session.render_main_window(&background, window, cx)
                })
            })
        });
        Self {
            session,
            focus_handle,
            native_style,
            frame,
            _session_observation: session_observation,
            _background_observation: background_observation,
            _close_subscription: close_subscription,
        }
    }
}

pub(in crate::workspace) fn observe_window_background<Owner>(
    background: &Entity<WorkspaceWindowBackgroundEntity>,
    cx: &mut Context<Owner>,
) -> Subscription
where
    Owner: 'static,
{
    cx.observe(background, |_owner, _background, cx| {
        // A completed decode repaints only shells that own this cache.
        cx.notify();
    })
}

impl Focusable for WorkspaceWindowShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WorkspaceWindowShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.native_style.apply(&self.session, true, window, cx);
        render_resizable_window_content(
            self.frame.clone().into_any_element(),
            &self.session,
            window,
            cx,
        )
    }
}

pub(in crate::workspace) fn observe_window_session<Owner, Session>(
    session: &Entity<Session>,
    cx: &mut Context<Owner>,
) -> Subscription
where
    Owner: 'static,
    Session: 'static,
{
    cx.observe(session, |_owner, _session, cx| {
        // Session changes repaint every native shell that currently mounts it.
        cx.notify();
    })
}

/// Owns one native window's image cache and its bounded completion task.
pub(in crate::workspace) struct WorkspaceWindowBackgroundEntity {
    pub(in crate::workspace) cache: BackgroundImageRenderCache,
    pub(in crate::workspace) decode_completion_task: Option<Task<()>>,
}

impl WorkspaceWindowBackgroundEntity {
    pub(in crate::workspace) fn with_byte_limit<Owner>(
        byte_limit: usize,
        cx: &mut Context<Owner>,
    ) -> Entity<Self>
    where
        Owner: 'static,
    {
        cx.new(move |cx| {
            cx.on_release(|window_background: &mut Self, cx| {
                let images = window_background.cache.suspend();
                if !images.is_empty() {
                    cx.defer(move |cx| {
                        for image in images {
                            cx.drop_image(image, None);
                        }
                    });
                }
            })
            .detach();
            let mut cache = BackgroundImageRenderCache::default();
            cache.set_byte_limit(byte_limit);
            Self {
                cache,
                decode_completion_task: None,
            }
        })
    }
}

/// Tracks values already applied to one native window.
pub(in crate::workspace) struct WorkspaceWindowNativeStyle {
    appearance_subscription: Option<Subscription>,
    applied_vibrancy: Option<(NativeVibrancyMode, bool)>,
    applied_vibrancy_blur_radius: Option<f32>,
    #[cfg(target_os = "linux")]
    x11_backdrop_request: Option<Task<()>>,
    applied_window_opacity: Option<f32>,
    applied_window_decorations: Option<gpui::WindowDecorations>,
    #[cfg(target_os = "macos")]
    applied_traffic_light_position: Option<(f32, f32)>,
    applied_screen_capture_protection: Option<bool>,
}

fn next_linux_window_decoration_request(
    is_linux: bool,
    applied: Option<gpui::WindowDecorations>,
    desired: gpui::WindowDecorations,
    actual: Decorations,
) -> Option<gpui::WindowDecorations> {
    if !is_linux {
        return None;
    }
    match applied {
        None => {
            // Startup WindowOptions already requested the initial mode. Avoid
            // re-requesting Client on frame 1 so compositors that enforce SSD
            // (e.g. DDE/UOS or non-composited X11) are never fought after setup.
            if desired == gpui::WindowDecorations::Server && !matches!(actual, Decorations::Server)
            {
                Some(gpui::WindowDecorations::Server)
            } else {
                None
            }
        }
        Some(previous) if previous != desired => Some(desired),
        Some(_) => None,
    }
}

impl WorkspaceWindowNativeStyle {
    pub(in crate::workspace) fn unapplied() -> Self {
        Self {
            appearance_subscription: None,
            applied_vibrancy: None,
            applied_vibrancy_blur_radius: None,
            #[cfg(target_os = "linux")]
            x11_backdrop_request: None,
            // A new Win32 window already has full opacity. Only restore its
            // layered style after an explicit whole-window fade.
            applied_window_opacity: cfg!(target_os = "windows").then_some(1.0),
            applied_window_decorations: None,
            #[cfg(target_os = "macos")]
            applied_traffic_light_position: None,
            applied_screen_capture_protection: None,
        }
    }

    pub(in crate::workspace) fn apply<Owner>(
        &mut self,
        session: &Entity<WorkspaceApp>,
        main_window: bool,
        window: &mut Window,
        cx: &mut Context<Owner>,
    ) {
        if self.appearance_subscription.is_none() {
            let session = session.downgrade();
            self.appearance_subscription =
                Some(window.observe_window_appearance(move |window, cx| {
                    let _ = session.update(cx, |session, cx| {
                        session.sync_system_appearance(window.appearance(), cx)
                    });
                    // Linux Wayland/X11 decoration mode transitions notify via
                    // appearance_changed without toggling light/dark polarity.
                    #[cfg(target_os = "linux")]
                    window.refresh();
                }));
        }
        let (
            vibrancy_mode,
            in_app_glass,
            vibrancy_blur_strength,
            allow_background_blur,
            window_opacity,
            corner_style,
            use_system_titlebar,
            traffic_light_pos,
            screen_capture_protection,
        ) = session.read_with(cx, |session, _cx| {
            let settings = session.settings_store.settings();
            (
                session.effective_vibrancy_mode(),
                settings.appearance.in_app_frosted_glass,
                settings.appearance.in_app_frosted_glass_blur_strength as f32,
                session.render_policy.allow_background_blur,
                normalized_window_opacity(settings.appearance.window_opacity),
                settings.appearance.corner_style,
                settings.appearance.use_system_titlebar,
                (
                    session.tokens.metrics.traffic_light_x,
                    session.tokens.metrics.traffic_light_y,
                ),
                settings.privacy.screen_capture_protection,
            )
        });
        #[cfg(target_os = "macos")]
        if self.applied_traffic_light_position != Some(traffic_light_pos) {
            window.set_traffic_light_position(gpui::point(
                px(traffic_light_pos.0),
                px(traffic_light_pos.1),
            ));
            self.applied_traffic_light_position = Some(traffic_light_pos);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = traffic_light_pos;
        let desired_decorations =
            oxideterm_gpui_platform::linux_window_decorations(use_system_titlebar);
        if let Some(requested) = next_linux_window_decoration_request(
            cfg!(target_os = "linux"),
            self.applied_window_decorations,
            desired_decorations,
            window.window_decorations(),
        ) {
            window.request_decorations(requested);
        }
        self.applied_window_decorations = Some(desired_decorations);
        window.set_corner_shape(match corner_style {
            oxideterm_settings::CornerStyle::Circular => gpui::CornerShape::Circular,
            oxideterm_settings::CornerStyle::Continuous => gpui::CornerShape::Continuous,
        });
        if self.applied_window_opacity != Some(window_opacity) {
            let _ = apply_window_opacity(window, window_opacity as f64);
            self.applied_window_opacity = Some(window_opacity);
        }
        if self.applied_screen_capture_protection != Some(screen_capture_protection) {
            let _ = apply_screen_capture_protection(window, screen_capture_protection);
            self.applied_screen_capture_protection = Some(screen_capture_protection);
        }
        // A Wayland compositor can override the requested decorations asynchronously.
        let client_frame = cfg!(target_os = "linux")
            && matches!(window.window_decorations(), Decorations::Client { .. });
        let vibrancy_mode = if !main_window && cfg!(any(target_os = "windows", target_os = "linux"))
        {
            NativeVibrancyMode::Off
        } else {
            vibrancy_mode
        };
        let vibrancy = (vibrancy_mode, client_frame);
        // Radius is computed and owned per window shell, never shared between windows.
        let vibrancy_blur_radius = if vibrancy_mode == NativeVibrancyMode::Off {
            0.0
        } else if cfg!(target_os = "macos") {
            oxideterm_gpui_platform::vibrancy::native_vibrancy_blur_radius(
                vibrancy_blur_strength,
                in_app_glass,
                allow_background_blur,
            )
        } else if allow_background_blur
            && (!in_app_glass
                || !vibrancy_blur_strength.is_finite()
                || vibrancy_blur_strength > 0.0)
        {
            // Desktop compositors own the radius. Only transitions across zero
            // require a native update while the strength slider is dragged.
            oxideterm_gpui_platform::vibrancy::STANDARD_NATIVE_BLUR_RADIUS
        } else {
            0.0
        };
        if self.applied_vibrancy != Some(vibrancy)
            || self.applied_vibrancy_blur_radius != Some(vibrancy_blur_radius)
        {
            let support = apply_window_vibrancy(window, vibrancy_mode, vibrancy_blur_radius);
            #[cfg(target_os = "linux")]
            if main_window
                && (vibrancy_mode != NativeVibrancyMode::Off
                    || self
                        .applied_vibrancy
                        .is_some_and(|(mode, _)| mode != NativeVibrancyMode::Off))
            {
                let session = session.downgrade();
                self.x11_backdrop_request = oxideterm_gpui_platform::vibrancy::request_x11_backdrop(
                    window,
                    cx,
                    vibrancy_mode,
                    vibrancy_blur_radius,
                    move |cx| {
                        let _ = session.update(cx, |session, cx| {
                            session.vibrancy_support = VibrancySupport::Unsupported {
                                reason: "X11 window alpha compositing is unavailable",
                            };
                            cx.notify();
                        });
                    },
                );
            }
            if main_window {
                session.update(cx, |session, _cx| {
                    session.vibrancy_support = support;
                });
            }
            self.applied_vibrancy = Some(vibrancy);
            self.applied_vibrancy_blur_radius = Some(vibrancy_blur_radius);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use gpui::TestAppContext;

    use super::*;

    #[test]
    fn client_resize_requires_linux_client_decorations_in_windowed_state() {
        let decorations = Decorations::Client {
            tiling: Tiling::default(),
        };

        assert!(client_window_resize_enabled(
            true,
            decorations,
            false,
            false
        ));
        assert!(!client_window_resize_enabled(
            false,
            decorations,
            false,
            false
        ));
        assert!(!client_window_resize_enabled(
            true,
            Decorations::Server,
            false,
            false
        ));
        assert!(!client_window_resize_enabled(
            true,
            decorations,
            true,
            false
        ));
        assert!(!client_window_resize_enabled(
            true,
            decorations,
            false,
            true
        ));
    }

    #[test]
    fn client_resize_omits_tiled_edges_and_their_corners() {
        let tiling = Tiling {
            top: true,
            left: false,
            right: false,
            bottom: false,
        };

        assert!(!client_window_resize_edge_enabled(ResizeEdge::Top, tiling));
        assert!(!client_window_resize_edge_enabled(
            ResizeEdge::TopLeft,
            tiling
        ));
        assert!(client_window_resize_edge_enabled(ResizeEdge::Left, tiling));
        assert!(client_window_resize_edge_enabled(
            ResizeEdge::BottomLeft,
            tiling
        ));
        let corners = frame_radii(tiling, px(8.));
        assert_eq!(corners.top_left, px(0.));
        assert_eq!(corners.top_right, px(0.));
        assert_eq!(corners.bottom_left, px(8.));
        assert_eq!(corners.bottom_right, px(8.));
    }

    struct NotificationSource;

    struct ObservingWindowRoot {
        render_count: Arc<AtomicUsize>,
        _session_observation: Subscription,
        _background_observation: Subscription,
    }

    impl ObservingWindowRoot {
        fn new(
            session: &Entity<NotificationSource>,
            background: &Entity<WorkspaceWindowBackgroundEntity>,
            render_count: Arc<AtomicUsize>,
            cx: &mut Context<Self>,
        ) -> Self {
            Self {
                render_count,
                _session_observation: observe_window_session(session, cx),
                _background_observation: observe_window_background(background, cx),
            }
        }
    }

    impl Render for ObservingWindowRoot {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.render_count.fetch_add(1, Ordering::AcqRel);
            div()
        }
    }

    #[gpui::test]
    fn session_and_background_notifications_repaint_each_observing_window(cx: &mut TestAppContext) {
        let session = cx.new(|_| NotificationSource);
        let background = cx.new(|_| WorkspaceWindowBackgroundEntity {
            cache: BackgroundImageRenderCache::default(),
            decode_completion_task: None,
        });
        let render_count = Arc::new(AtomicUsize::new(0));
        let (_, cx) = cx.add_window_view({
            let session = session.clone();
            let background = background.clone();
            let render_count = render_count.clone();
            move |_window, cx| ObservingWindowRoot::new(&session, &background, render_count, cx)
        });
        let initial_render_count = render_count.load(Ordering::Acquire);

        session.update(cx, |_session, cx| cx.notify());
        cx.run_until_parked();
        let after_session_notification = render_count.load(Ordering::Acquire);
        assert!(after_session_notification > initial_render_count);

        background.update(cx, |_background, cx| cx.notify());
        cx.run_until_parked();
        assert!(render_count.load(Ordering::Acquire) > after_session_notification);
    }

    #[gpui::test]
    fn releasing_window_background_cancels_its_pending_decode_completion(cx: &mut TestAppContext) {
        let (release_sender, release_receiver) = tokio::sync::oneshot::channel();
        let background = cx.new(|cx| WorkspaceWindowBackgroundEntity {
            cache: BackgroundImageRenderCache::default(),
            decode_completion_task: Some(cx.spawn(async move |_, _| {
                let _ = release_receiver.await;
            })),
        });
        cx.run_until_parked();

        drop(background);
        cx.update(|_| {});
        cx.run_until_parked();

        assert!(release_sender.send(()).is_err());
    }

    #[test]
    fn linux_window_decoration_request_preserves_startup_negotiation_and_hot_switches() {
        let client_actual = Decorations::Client {
            tiling: Tiling::default(),
        };
        let server_actual = Decorations::Server;

        // Default startup must not re-request Client even when the compositor enforced Server
        // (e.g. DDE/UOS or non-composited X11).
        assert_eq!(
            next_linux_window_decoration_request(
                true,
                None,
                gpui::WindowDecorations::Client,
                server_actual,
            ),
            None,
        );
        // Startup with Server already granted avoids duplicate decoration requests.
        assert_eq!(
            next_linux_window_decoration_request(
                true,
                None,
                gpui::WindowDecorations::Server,
                server_actual,
            ),
            None,
        );
        // Startup wanting Server when the window opened with Client (e.g. bootstrap handoff)
        // upgrades to Server.
        assert_eq!(
            next_linux_window_decoration_request(
                true,
                None,
                gpui::WindowDecorations::Server,
                client_actual,
            ),
            Some(gpui::WindowDecorations::Server),
        );
        // Runtime toggles hot-switch in both directions and stay idempotent when unchanged.
        assert_eq!(
            next_linux_window_decoration_request(
                true,
                Some(gpui::WindowDecorations::Client),
                gpui::WindowDecorations::Server,
                client_actual,
            ),
            Some(gpui::WindowDecorations::Server),
        );
        assert_eq!(
            next_linux_window_decoration_request(
                true,
                Some(gpui::WindowDecorations::Server),
                gpui::WindowDecorations::Server,
                client_actual,
            ),
            None,
        );
        assert_eq!(
            next_linux_window_decoration_request(
                true,
                Some(gpui::WindowDecorations::Server),
                gpui::WindowDecorations::Client,
                server_actual,
            ),
            Some(gpui::WindowDecorations::Client),
        );
        // Non-Linux platforms never issue Linux decoration requests.
        assert_eq!(
            next_linux_window_decoration_request(
                false,
                Some(gpui::WindowDecorations::Client),
                gpui::WindowDecorations::Server,
                client_actual,
            ),
            None,
        );
    }
}
