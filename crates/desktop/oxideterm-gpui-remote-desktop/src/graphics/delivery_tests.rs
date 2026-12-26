// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{AppContext, TestAppContext};

use super::*;
use oxideterm_wsl_graphics::GraphicsSessionMode;

fn test_graphics_session(session_id: &str) -> WslGraphicsSession {
    WslGraphicsSession {
        id: session_id.to_string(),
        vnc_port: 5900,
        distro: "test-distro".to_string(),
        desktop_name: "Test Desktop".to_string(),
        mode: GraphicsSessionMode::Desktop,
    }
}

fn test_graphics_frame(marker: u8) -> GraphicsVncFrame {
    GraphicsVncFrame {
        width: 1,
        height: 1,
        bgra: vec![marker, 0, 0, u8::MAX],
    }
}

#[test]
fn worker_wake_coalesces_bursts_and_stops_explicitly() {
    let wake = GraphicsWorkerWake::default();

    wake.mark();
    wake.mark();

    assert!(wake.take());
    assert!(!wake.take());
    wake.stop();
    assert!(wake.is_stopped());
}

#[test]
fn adjacent_frames_coalesce_without_crossing_lifecycle_boundaries() {
    let session_id = "graphics-session".to_string();
    let results = vec![
        GraphicsWorkerResult::VncEvent(
            0,
            GraphicsVncWorkerEvent::Connected {
                session_id: session_id.clone(),
            },
        ),
        GraphicsWorkerResult::VncEvent(
            0,
            GraphicsVncWorkerEvent::Frame {
                session_id: session_id.clone(),
                frame: GraphicsVncFrame {
                    width: 1,
                    height: 1,
                    bgra: vec![1, 0, 0, 0],
                },
            },
        ),
        GraphicsWorkerResult::VncEvent(
            0,
            GraphicsVncWorkerEvent::Frame {
                session_id: session_id.clone(),
                frame: GraphicsVncFrame {
                    width: 1,
                    height: 1,
                    bgra: vec![2, 0, 0, 0],
                },
            },
        ),
        GraphicsWorkerResult::VncEvent(
            0,
            GraphicsVncWorkerEvent::Disconnected {
                session_id,
                reason: None,
            },
        ),
    ];

    let coalesced = coalesce_adjacent_graphics_frames(results);

    assert_eq!(coalesced.len(), 3);
    assert!(matches!(
        &coalesced[1],
        GraphicsWorkerResult::VncEvent(_, GraphicsVncWorkerEvent::Frame { frame, .. })
            if frame.bgra == vec![2, 0, 0, 0]
    ));
}

#[gpui::test]
fn visible_hidden_frames_resume_only_the_latest_frame(cx: &mut TestAppContext) {
    let runtime = Arc::new(tokio::runtime::Runtime::new().expect("graphics test runtime"));
    let graphics = cx.new(|cx| {
        GraphicsWorkspaceEntity::new(
            Arc::new(oxideterm_wsl_graphics::WslGraphicsState::new()),
            runtime,
            cx,
        )
    });
    let (input_tx, _input_rx) = tokio::sync::mpsc::channel(512);
    let frame = GraphicsVncFrame {
        width: 2,
        height: 2,
        bgra: vec![1, 2, 3, 255, 0, 0, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0],
    };
    let allocation = frame.bgra.as_ptr();
    graphics.update(cx, |graphics, cx| {
        graphics.session = Some(test_graphics_session("graphics-session"));
        graphics.vnc_session_id = Some("graphics-session".to_string());
        graphics.vnc_input = Some(input_tx);
        graphics.set_surface_visible(true, cx);
        graphics
            .worker_delivery
            .send(GraphicsWorkerResult::VncEvent(
                0,
                GraphicsVncWorkerEvent::Frame {
                    session_id: "graphics-session".to_string(),
                    frame,
                },
            ));
        assert!(graphics.worker_delivery.wake.take());
        let _ = graphics.drain_worker_results(cx);
    });
    let visible_image = graphics.read_with(cx, |graphics, _cx| {
        graphics
            .vnc_render_image
            .clone()
            .expect("visible frame image")
    });
    let pixels = visible_image.as_bytes(0).unwrap();
    assert_eq!(
        pixels.as_ptr(),
        allocation,
        "handing off a frame must not duplicate its pixel allocation"
    );
    assert_eq!(
        pixels,
        &[1, 2, 3, 255, 0, 0, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0]
    );

    graphics.update(cx, |graphics, cx| {
        graphics.set_surface_visible(false, cx);
        for marker in [2, 3] {
            graphics
                .worker_delivery
                .send(GraphicsWorkerResult::VncEvent(
                    0,
                    GraphicsVncWorkerEvent::Frame {
                        session_id: "graphics-session".to_string(),
                        frame: test_graphics_frame(marker),
                    },
                ));
        }
        assert!(!graphics.worker_delivery.wake.take());
        assert!(graphics.worker_delivery.frame_slot.has_pending_frame());
        assert_eq!(
            graphics
                .vnc_render_image
                .as_ref()
                .map(|image| image.as_bytes(0).unwrap()[0]),
            Some(1)
        );
        assert!(Arc::ptr_eq(
            graphics
                .vnc_render_image
                .as_ref()
                .expect("retained visible image"),
            &visible_image
        ));

        assert!(graphics.set_surface_visible(true, cx));
        assert!(!graphics.worker_delivery.frame_slot.has_pending_frame());
        assert_eq!(
            graphics
                .vnc_render_image
                .as_ref()
                .map(|image| image.as_bytes(0).unwrap()[0]),
            Some(3)
        );
        assert!(!Arc::ptr_eq(
            graphics
                .vnc_render_image
                .as_ref()
                .expect("resumed frame image"),
            &visible_image
        ));
        assert!(graphics.session.is_some());
        assert!(graphics.vnc_input.is_some());
    });
}

#[gpui::test]
fn hidden_surface_delivery_and_release_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
    let runtime = Arc::new(tokio::runtime::Runtime::new().expect("graphics test runtime"));
    let graphics = cx.new(|cx| {
        GraphicsWorkspaceEntity::new(
            Arc::new(oxideterm_wsl_graphics::WslGraphicsState::new()),
            runtime,
            cx,
        )
    });
    let _subscription = graphics.update(cx, |_, cx| {
        cx.subscribe(
            &graphics,
            |graphics, _, event: &GraphicsWorkspaceEvent, cx| match event {
                GraphicsWorkspaceEvent::WorkerResultsReady => {
                    let _ = graphics.drain_worker_results(cx);
                }
            },
        )
    });
    let wake = graphics.update(cx, |graphics, _cx| graphics.worker_delivery.wake.clone());
    graphics.update(cx, |graphics, _cx| {
        graphics.generation = 9;
        graphics.worker_delivery.send(GraphicsWorkerResult::Start {
            generation: 9,
            result: Err("test graphics failure".to_string()),
        });
    });

    // No graphics page is rendered; the entity still applies reliable completion.
    cx.run_until_parked();
    graphics.read_with(cx, |graphics, _cx| {
        assert_eq!(graphics.status, GraphicsStatus::Error);
        assert_eq!(graphics.error.as_deref(), Some("test graphics failure"));
    });

    let (input_tx, mut input_rx) = tokio::sync::mpsc::channel(512);
    graphics.update(cx, |graphics, cx| {
        graphics.session = Some(test_graphics_session("hidden-session"));
        graphics.vnc_session_id = Some("hidden-session".to_string());
        graphics.vnc_input = Some(input_tx);
        graphics.status = GraphicsStatus::Starting;
        graphics.set_surface_visible(false, cx);
        graphics
            .worker_delivery
            .send(GraphicsWorkerResult::VncEvent(
                0,
                GraphicsVncWorkerEvent::Connected {
                    session_id: "hidden-session".to_string(),
                },
            ));
    });
    cx.run_until_parked();
    graphics.update(cx, |graphics, _cx| {
        assert_eq!(graphics.status, GraphicsStatus::Active);
        assert!(graphics.send_vnc_input(GraphicsVncInput::Key {
            keysym: 0x61,
            down: true,
        }));
        graphics
            .worker_delivery
            .send(GraphicsWorkerResult::VncEvent(
                0,
                GraphicsVncWorkerEvent::Frame {
                    session_id: "hidden-session".to_string(),
                    frame: test_graphics_frame(7),
                },
            ));
        assert!(!graphics.worker_delivery.wake.take());
        assert!(graphics.worker_delivery.frame_slot.has_pending_frame());
        graphics
            .worker_delivery
            .send(GraphicsWorkerResult::VncEvent(
                0,
                GraphicsVncWorkerEvent::Disconnected {
                    session_id: "hidden-session".to_string(),
                    reason: Some("test disconnect".to_string()),
                },
            ));
    });
    assert!(matches!(
        input_rx.try_recv(),
        Ok(GraphicsVncInput::Key {
            keysym: 0x61,
            down: true
        })
    ));
    cx.run_until_parked();
    graphics.update(cx, |graphics, _cx| {
        // Rendering the surface again must not launch another localhost connection.
        graphics.ensure_vnc_worker();
        assert_eq!(graphics.status, GraphicsStatus::Error);
        assert_eq!(graphics.error.as_deref(), Some("test disconnect"));
        assert!(graphics.session.is_some());
        assert!(graphics.vnc_input.is_none());
        assert!(graphics.vnc_render_image.is_none());
        assert!(!graphics.worker_delivery.frame_slot.has_pending_frame());
        let stale = graphics.worker_delivery.clone();
        graphics.vnc_session_id = Some("hidden-session".to_owned());
        graphics.reset_vnc_viewer(true);
        graphics.status = GraphicsStatus::Disconnected;
        stale.send(GraphicsWorkerResult::VncEvent(
            stale.epoch,
            GraphicsVncWorkerEvent::Connected {
                session_id: "hidden-session".to_owned(),
            },
        ));
        stale.send(GraphicsWorkerResult::VncEvent(
            stale.epoch,
            GraphicsVncWorkerEvent::Frame {
                session_id: "hidden-session".to_owned(),
                frame: test_graphics_frame(8),
            },
        ));
        let _ = graphics.drain_worker_results(_cx);
        assert_eq!(graphics.status, GraphicsStatus::Disconnected);
        assert!(!graphics.worker_delivery.frame_slot.has_pending_frame());
        assert!(!wake.is_stopped());
    });

    drop(graphics);
    cx.update(|_cx| {});
    assert!(wake.is_stopped());
}
