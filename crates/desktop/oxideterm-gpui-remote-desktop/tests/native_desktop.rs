// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_gpui_remote_desktop::RemoteDesktopViewState;
use oxideterm_remote_desktop::{
    RemoteDesktopConnectionProfile, RemoteDesktopFrame as Frame, RemoteDesktopFrameDeliverySlot,
    RemoteDesktopFrameFormat as Format, RemoteDesktopHelperEvent as Event,
    RemoteDesktopHelperRequest as Request, RemoteDesktopProtocol as Protocol,
    RemoteDesktopRect as Rect, RemoteDesktopSessionId, RemoteDesktopSize as Size,
    RemoteDesktopWorkerConfig, RemoteDesktopWorkerDelivery as Delivery, RemoteDesktopWorkerId,
    builtin_provider_manifest,
    graphics::{Draw, SharedFrameWriter},
    read_request_line, run_remote_desktop_worker,
};
use std::{env, io, sync::mpsc, thread, time::Duration};

const SIZE: Size = Size {
    width: 513,
    height: 512,
};
const HELPER: &str = "--native-desktop-helper";

fn serve() {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut start = read_request_line(&mut input).unwrap().unwrap();
    // SAFETY: the parent worker transferred the channel to this process once.
    let mut writer = unsafe { SharedFrameWriter::from_start(&mut start) };
    for blue in 1..=7 {
        if blue > 1 {
            assert!(matches!(
                read_request_line(&mut input).unwrap(),
                Some(Request::RequestFrame)
            ));
        }
        let mut pixels = [blue, 17, 29, 0].repeat(513 * 512);
        pixels[4] = 99;
        if blue == 3 {
            let mut attempted = false;
            let stager = writer.stager();
            let cancelled = stager.try_stage_gpu(SIZE, 7, None, |_| {
                attempted = true;
                false
            });
            assert!(cancelled.is_none());
            if cfg!(target_os = "macos") {
                assert_eq!(attempted, stager.supports_gpu_canvas());
            }
            assert!(
                stager
                    .try_stage_gpu(SIZE, 6, None, |_| panic!("stale epoch"))
                    .is_none()
            );
            #[cfg(target_os = "macos")]
            if attempted {
                let staged = stager
                    .try_stage_gpu(SIZE, 7, None, |surface| surface.write(&pixels).is_ok())
                    .unwrap();
                writer.write_staged(&mut output, staged).unwrap();
                continue;
            }
        }
        if let Some(frame) =
            writer
                .stager()
                .try_stage_desktop(SIZE, Format::Bgra8, 7, None, &pixels)
        {
            writer.write_staged(&mut output, frame).unwrap();
        } else {
            let frame = Frame::new(SIZE, Format::Bgra8, pixels).with_graphics_epoch(7);
            writer.write(&mut output, &Event::Frame { frame }).unwrap();
        }
    }
    while let Some(request) = read_request_line(&mut input).unwrap() {
        if matches!(request, Request::Close) {
            break;
        }
    }
}

#[cfg(target_os = "macos")]
fn check_metal(state: &RemoteDesktopViewState) {
    use gpui::{
        Context, IntoElement, PlatformHeadlessRenderer, Render, TestAppContext, Window, px, size,
    };
    struct Desktop(RemoteDesktopViewState);
    impl Render for Desktop {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            oxideterm_gpui_remote_desktop::remote_desktop_surface(
                &oxideterm_theme::default_tokens(),
                &self.0,
            )
        }
    }
    let mut cx = TestAppContext::single();
    let (_, window) = cx.add_window_view(|_, _| Desktop(state.clone()));
    window.simulate_resize(size(px(513.), px(512.)));
    window.update(|window, app| {
        window.draw(app).clear(app);
        let scene = window.rendered_scene();
        assert!(matches!(scene.surfaces.as_slice(), [surface] if surface.surface_lease.is_some()));
        let mut renderer = gpui_apple::metal_renderer::MetalHeadlessRenderer::new().unwrap();
        let image = renderer
            .render_scene_to_image(
                scene,
                window.bounds().size.to_device_pixels(window.scale_factor()),
            )
            .unwrap();
        assert_eq!(
            image.get_pixel(image.width() / 2, image.height() / 2).0,
            [29, 17, 3, 255]
        );
    });
    cx.quit();
}

fn exercise(native: bool) {
    let profile =
        RemoteDesktopConnectionProfile::parse_quick_connect("rdp://fixture.invalid").unwrap();
    let mut provider = builtin_provider_manifest(Protocol::Rdp).unwrap();
    provider.id = "native-desktop-fixture".into();
    provider.capabilities.shared_frames = true;
    provider.capabilities.binary_frames = true;
    provider.capabilities.native_surfaces = native;
    provider.entry.command = env::current_exe().unwrap().to_str().unwrap().into();
    provider.entry.args = vec![HELPER.into()];
    let config = RemoteDesktopWorkerConfig {
        worker_id: RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 1),
        profile,
        provider,
        password_available: false,
        initial_size: SIZE,
        scale_factor: None,
        monitor_layout: Default::default(),
    };
    let slot = RemoteDesktopFrameDeliverySlot::new();
    let (tx, rx) = mpsc::channel();
    let (send, deliveries) = mpsc::channel();
    let worker_slot = slot.clone();
    let worker = thread::spawn(move || run_remote_desktop_worker(config, worker_slot, rx, send));
    let next = |index| {
        if index > 1 {
            tx.send(Request::RequestFrame).unwrap();
        }
        let response = deliveries.recv_timeout(Duration::from_secs(15)).unwrap();
        assert!(
            matches!(response, Delivery::FrameReady { .. }),
            "{response:?}"
        );
        let Some(Event::Frame { frame }) = slot.take_region() else {
            panic!("missing base {index}");
        };
        assert!(!slot.complete_delivery());
        assert_eq!((frame.graphics_epoch, frame.size), (7, SIZE));
        frame
    };
    for index in 1..=2 {
        let base = next(index);
        assert_eq!(&base.bytes[..4], &[index, 17, 29, 255]);
    }
    let third = next(3);
    if cfg!(target_os = "macos") || !native {
        assert_eq!(third.native.is_some(), native);
    }
    let held = third.native.clone();
    #[cfg(target_os = "macos")]
    assert_eq!(
        held.as_ref().is_some_and(|ticket| ticket.gpu_produced()),
        native
    );
    let mut state = RemoteDesktopViewState::new("VM", Protocol::Rdp);
    state.apply_frame_events([Event::Frame { frame: third }]);
    #[cfg(target_os = "macos")]
    if native {
        check_metal(&state);
    }
    let before = state.frame_snapshot().unwrap();
    assert_eq!(
        &before.bgra_bytes[before.bgra_bytes.len() - 4..],
        &[3, 17, 29, 255]
    );
    let fourth = next(4);
    assert_eq!(fourth.native.is_some(), held.is_some());
    // With both tickets pinned a new image must spill without overwriting either.
    let spill = next(5);
    assert_eq!(&spill.bytes[..4], &[5, 17, 29, 255]);
    assert_eq!(state.frame_snapshot().unwrap(), before);
    let copy = Draw::CopyRect { x: 1, y: 0 }
        .update(SIZE, Rect::new(0, 0, 1, 1))
        .with_graphics_epoch(7);
    state.apply_frame_events([Event::FrameUpdate { update: copy }]);
    let after = state.frame_snapshot().unwrap();
    assert_eq!(
        &after.bgra_bytes[..12],
        &[99, 17, 29, 255, 99, 17, 29, 255, 3, 17, 29, 255]
    );
    assert_eq!(after.graphics_epoch, 7);
    assert!(after.generation > before.generation);
    drop(fourth);
    let sixth = next(6);
    if let Some(ticket) = &held {
        assert_eq!(&ticket.pixels().unwrap()[..4], &[3, 17, 29, 255]);
        sixth.native.as_ref().unwrap().disable_pool();
    }
    state.apply_frame_events([Event::Frame { frame: sixth }]);
    assert_eq!(
        &state.frame_snapshot().unwrap().bgra_bytes[..4],
        &[6, 17, 29, 255]
    );
    assert_eq!(&next(7).bytes[..4], &[7, 17, 29, 255]);
    tx.send(Request::Close).unwrap();
    worker.join().unwrap();
    if let Some(ticket) = held {
        assert_eq!(&ticket.pixels().unwrap()[..4], &[3, 17, 29, 255]);
    }
}

fn main() {
    if env::args().nth(1).as_deref() == Some(HELPER) {
        serve();
    } else {
        exercise(false);
        exercise(true);
    }
}
