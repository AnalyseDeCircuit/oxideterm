// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native L0/L1 round trips using the actual helper launcher, pipes, worker and
//! frame slot. The child supplies predecoded pixels, not a network protocol.

use std::{
    env,
    io::{self, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use oxideterm_remote_desktop::{
    RemoteDesktopConnectionProfile, RemoteDesktopFrame as Frame, RemoteDesktopFrameDeliverySlot,
    RemoteDesktopFrameFormat as Format, RemoteDesktopFrameUpdate as Update,
    RemoteDesktopFrameUpdateBatch as Batch, RemoteDesktopHelperEvent as Event,
    RemoteDesktopHelperRequest as Request, RemoteDesktopProtocol as Protocol,
    RemoteDesktopRect as Rect, RemoteDesktopSessionId, RemoteDesktopSize as Size,
    RemoteDesktopWorkerConfig, RemoteDesktopWorkerDelivery as Delivery, RemoteDesktopWorkerId,
    builtin_provider_manifest, read_request_line, run_remote_desktop_worker, write_event_line,
};

const CHILD: &str = "--frame-ipc-helper";
const WARMUP: usize = 5;
const SAMPLES: usize = 40;
const TIMEOUT: Duration = Duration::from_secs(15);
const RESIZED: Size = Size {
    width: 641,
    height: 397,
};

fn main() {
    if env::args().nth(1).as_deref() == Some(CHILD) {
        serve();
        return;
    }
    if env::args().nth(1).as_deref() == Some("--verify-helper") {
        let scheme = env::args().nth(2).expect("protocol");
        let protocol = Protocol::from_scheme(&scheme).expect("rdp, vnc or spice");
        let executable = env::args().nth(3).expect("helper executable");
        for shared in [false, true] {
            verify_helper(protocol, &executable, shared);
        }
        return;
    }
    println!(
        "protocol,fixture,width,height,transport,l0_response_bytes,shared_pixels_bytes,samples,p50_us,p95_us"
    );
    for (protocol, width, height) in [
        (Protocol::Rdp, 1920, 1080),
        (Protocol::Vnc, 3840, 2160),
        (Protocol::Spice, 3840, 2160),
    ] {
        for shared in [false, true] {
            measure(protocol, Size { width, height }, shared);
        }
    }
}

fn full(size: Size, format: Format) -> Event {
    let pixels = [19, 37, 61, 255].repeat(Frame::expected_len(size).unwrap() / 4);
    Event::Frame {
        frame: Frame::new(size, format, pixels),
    }
}

fn fixture(protocol: Protocol, size: Size) -> Event {
    match protocol {
        Protocol::Rdp => full(size, Format::Rgba8),
        Protocol::Spice => full(size, Format::Bgra8),
        Protocol::Vnc => Event::FrameUpdateBatch {
            batch: Batch::new(
                (0..8)
                    .map(|i| {
                        Update::new(
                            size,
                            Rect::new(i * 384, i * 192, 128, 64),
                            Format::Bgra8,
                            [i as u8, 37, 61, 255].repeat(128 * 64),
                        )
                    })
                    .collect(),
            ),
        },
    }
}

fn serve() {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut start = read_request_line(&mut input).unwrap().unwrap();
    // SAFETY: this child consumes only the parent's initial startup request.
    let mut frames =
        unsafe { oxideterm_remote_desktop::graphics::SharedFrameWriter::from_start(&mut start) };
    let Request::StartConnect { protocol, size, .. } = start else {
        panic!("expected the normal helper startup request");
    };
    let event = fixture(protocol, size);
    frames
        .write(&mut output, &full(size, Format::Bgra8))
        .unwrap();
    while let Some(request) = read_request_line(&mut input).unwrap() {
        match request {
            Request::RequestFrame => {
                if let Event::Frame { frame } = &event
                    && let Some(staged) = frames.stager().try_stage(
                        frame.size,
                        frame.format,
                        frame.graphics_epoch,
                        frame.trace_id,
                        &[Rect::new(0, 0, size.width, size.height)],
                        &frame.bytes,
                    )
                {
                    frames.write_staged(&mut output, staged).unwrap();
                } else {
                    frames.write(&mut output, &event).unwrap();
                }
            }
            Request::Resize { size, .. } => {
                frames
                    .write(&mut output, &full(size, Format::Bgra8))
                    .unwrap();
            }
            Request::ReleaseAllInputs => {
                let pixels = [12, 34, 56, 0].repeat(641 * 397);
                let stager = frames.stager();
                let stage = || {
                    stager
                        .try_stage(
                            RESIZED,
                            Format::Bgra8,
                            0,
                            Some(123),
                            &[Rect::new(2, 5, 1, 2), Rect::new(640, 396, 1, 1)],
                            &pixels,
                        )
                        .unwrap()
                };
                let pending = stage();
                let superseded = stage();
                // Neither reservation has been published. This full frame must
                // spill to the ordered inline stream without waiting for them.
                frames
                    .write(&mut output, &full(RESIZED, Format::Bgra8))
                    .unwrap();
                drop(superseded);
                assert!(matches!(
                    read_request_line(&mut input).unwrap(),
                    Some(Request::RequestFrame)
                ));
                frames.write_staged(&mut output, pending).unwrap();
            }
            Request::Reconnect => {
                let parts = [
                    (Rect::new(0, 0, 1, 1), &[1u8, 2, 3, 255][..]),
                    (Rect::new(640, 396, 1, 1), &[4u8, 5, 6, 255][..]),
                ];
                let staged = frames
                    .stager()
                    .try_composite(RESIZED, 0, parts.into_iter())
                    .unwrap();
                frames.write_staged(&mut output, staged).unwrap();
            }
            Request::Close => break,
            _ => panic!("unexpected request"),
        }
    }
}

#[derive(Default)]
struct CountBytes(usize);

impl Write for CountBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn config(protocol: Protocol, size: Size, shared: bool) -> RemoteDesktopWorkerConfig {
    let scheme = protocol.provider_id();
    let profile =
        RemoteDesktopConnectionProfile::parse_quick_connect(&format!("{scheme}://fixture.invalid"))
            .unwrap();
    let mut provider = builtin_provider_manifest(Protocol::Rdp).unwrap();
    provider.protocol = protocol;
    provider.capabilities.shared_frames = shared;
    provider.id = format!("frame-ipc-{scheme}");
    provider.entry.command = env::current_exe()
        .unwrap()
        .into_os_string()
        .into_string()
        .unwrap();
    provider.entry.args = vec![CHILD.into()];
    RemoteDesktopWorkerConfig {
        worker_id: RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 1),
        profile,
        provider,
        password_available: false,
        initial_size: size,
        scale_factor: None,
        monitor_layout: Default::default(),
    }
}

fn measure(protocol: Protocol, size: Size, shared: bool) {
    let mut wire = CountBytes::default();
    write_event_line(&mut wire, &fixture(protocol, size)).unwrap();
    let scheme = protocol.provider_id();
    let config = config(protocol, size, shared);
    let slot = RemoteDesktopFrameDeliverySlot::default();
    let (send, requests) = mpsc::channel();
    let (deliver, deliveries) = mpsc::channel();
    let worker_slot = slot.clone();
    let worker = thread::spawn(move || {
        run_remote_desktop_worker(config, worker_slot, requests, deliver);
    });
    let wait = || {
        let delivery = deliveries.recv_timeout(TIMEOUT).expect("helper response");
        assert!(
            matches!(delivery, Delivery::FrameReady { .. }),
            "{delivery:?}"
        );
    };
    wait();
    let Some(Event::Frame { frame: mut surface }) = slot.take_region() else {
        panic!("missing initial base");
    };
    assert!(!slot.complete_delivery());
    let initial_bytes = slot.shared_frame_bytes();
    assert_eq!(
        initial_bytes,
        if shared {
            surface.bytes.len() as u64
        } else {
            0
        }
    );

    let mut samples = Vec::with_capacity(SAMPLES);
    for iteration in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        send.send(Request::RequestFrame).unwrap();
        wait();
        let mut count = 0;
        while let Some(event) = slot.take_region() {
            match event {
                Event::Frame { frame } => {
                    slot.recycle_frame_buffer(std::mem::replace(&mut surface, frame).bytes);
                }
                Event::FrameUpdate { update } => {
                    assert!(surface.apply_update(&update));
                    slot.recycle_frame_buffer(update.bytes);
                }
                _ => panic!("unexpected frame event"),
            }
            count += 1;
        }
        assert!(!slot.complete_delivery());
        let elapsed = start.elapsed();
        assert_eq!(surface.size, size);
        assert_eq!(surface.format, Format::Bgra8);
        assert_eq!(count, if protocol == Protocol::Vnc { 8 } else { 1 });
        match protocol {
            Protocol::Rdp => assert_eq!(&surface.bytes[..4], &[61, 37, 19, 255]),
            Protocol::Spice => assert_eq!(&surface.bytes[..4], &[19, 37, 61, 255]),
            Protocol::Vnc => {
                for i in 0..8 {
                    let offset = (i * 192 * size.width as usize + i * 384) * 4;
                    assert_eq!(&surface.bytes[offset..offset + 4], &[i as u8, 37, 61, 255]);
                }
            }
        }
        if iteration >= WARMUP {
            samples.push(elapsed);
        }
    }
    let shared_bytes = slot.shared_frame_bytes() - initial_bytes;
    let expected = if !shared {
        0
    } else if protocol == Protocol::Vnc {
        8 * 128 * 64 * 4
    } else {
        surface.bytes.len() as u64
    };
    assert_eq!(
        shared_bytes,
        expected * (WARMUP + SAMPLES) as u64,
        "unexpected transport fallback"
    );
    if shared && protocol == Protocol::Vnc {
        // Outside timed samples: exercise a real replacement mapping, inline
        // spill, cancellation, strided rows, trace IDs and uncovered pixels.
        let round_trip = |request| {
            send.send(request).unwrap();
            wait();
            let event = slot.take().unwrap();
            assert!(!slot.complete_delivery());
            event
        };
        let base = round_trip(Request::Resize {
            size: RESIZED,
            scale_factor: None,
        });
        assert_eq!(base, full(RESIZED, Format::Bgra8));
        let before = slot.shared_frame_bytes();
        assert_eq!(round_trip(Request::ReleaseAllInputs), base);
        assert_eq!(slot.shared_frame_bytes(), before);
        let Event::FrameUpdateBatch { batch } = round_trip(Request::RequestFrame) else {
            panic!("missing staged batch");
        };
        assert_eq!(batch.updates[0].trace_id, Some(123));
        assert_eq!(batch.updates[0].bytes, [12, 34, 56, 255].repeat(2));
        assert_eq!(batch.updates[1].rect, Rect::new(640, 396, 1, 1));
        assert_eq!(batch.updates[1].bytes, [12, 34, 56, 255]);
        let Event::Frame { frame } = round_trip(Request::Reconnect) else {
            panic!("missing composite base");
        };
        assert_eq!(&frame.bytes[..8], &[1, 2, 3, 255, 0, 0, 0, 255]);
        assert_eq!(&frame.bytes[frame.bytes.len() - 4..], &[4, 5, 6, 255]);
        assert_eq!(slot.shared_frame_bytes() - before, 12 + 641 * 397 * 4);
    }
    send.send(Request::Close).unwrap();
    worker.join().unwrap();
    samples.sort_unstable();
    let percentile = |p: usize| samples[(p * SAMPLES).div_ceil(100) - 1].as_micros();
    let name = match protocol {
        Protocol::Rdp => "full-rgba",
        Protocol::Vnc => "sparse-8x128x64",
        Protocol::Spice => "full-bgra",
    };
    println!(
        "{scheme},{name},{},{},{},{},{expected},{SAMPLES},{},{}",
        size.width,
        size.height,
        if shared { "L1" } else { "L0" },
        wire.0,
        percentile(50),
        percentile(95)
    );
}

// Exercise the actual installed helper without a server or credentials. A
// missing binary must fail rather than triggering the worker's preview fallback.
fn verify_helper(protocol: Protocol, path: &str, shared: bool) {
    let first = Size {
        width: 800,
        height: 600,
    };
    let second = Size {
        width: 641,
        height: 397,
    };
    let mut config = config(protocol, first, shared);
    let executable = std::fs::canonicalize(path).expect("existing helper binary");
    assert!(executable.is_file());
    config.provider.entry.command = executable.to_str().unwrap().to_owned();
    config.provider.entry.args = vec!["--stdio".into(), "--fake".into()];
    let slot = RemoteDesktopFrameDeliverySlot::default();
    let (send, requests) = mpsc::channel();
    let (deliver, deliveries) = mpsc::channel();
    let worker_slot = slot.clone();
    let worker =
        thread::spawn(move || run_remote_desktop_worker(config, worker_slot, requests, deliver));
    let mut transferred = 0;
    for size in [first, second, first] {
        if transferred != 0 {
            send.send(Request::Resize {
                size,
                scale_factor: None,
            })
            .unwrap();
        }
        loop {
            match deliveries.recv_timeout(TIMEOUT).unwrap() {
                Delivery::FrameReady { .. } => break,
                Delivery::Event {
                    event: Event::Connected { .. } | Event::Status { .. },
                    ..
                } => {}
                other => panic!("unexpected helper response: {other:?}"),
            }
        }
        let Some(Event::Frame { frame }) = slot.take_region() else {
            panic!("expected a base frame")
        };
        assert_eq!(frame.size, size);
        let bias = match protocol {
            Protocol::Rdp => 0x30,
            Protocol::Vnc => 0x80,
            Protocol::Spice => 0x40,
        };
        assert_eq!(
            frame.bytes.len(),
            size.width as usize * size.height as usize * 4
        );
        for (y, row) in frame
            .bytes
            .chunks_exact(size.width as usize * 4)
            .enumerate()
        {
            let stripe = (y % 255) as u8;
            assert!(
                row.chunks_exact(4)
                    .all(|pixel| pixel == [255 - stripe, stripe, bias, 255])
            );
        }
        transferred += frame.bytes.len() as u64;
        assert_eq!(
            slot.shared_frame_bytes(),
            if shared { transferred } else { 0 }
        );
        assert!(!slot.complete_delivery());
    }
    send.send(Request::Close).unwrap();
    worker.join().unwrap();
    println!(
        "{} shared={shared}: startup and both resizes matched",
        protocol.provider_id()
    );
}
