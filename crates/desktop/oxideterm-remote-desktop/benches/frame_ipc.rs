// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native L0 round trips using the actual helper launcher, pipes, worker and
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

fn main() {
    if env::args().nth(1).as_deref() == Some(CHILD) {
        serve();
        return;
    }
    println!("protocol,fixture,width,height,response_bytes,samples,p50_us,p95_us");
    for (protocol, width, height) in [
        (Protocol::Rdp, 1920, 1080),
        (Protocol::Vnc, 3840, 2160),
        (Protocol::Spice, 3840, 2160),
    ] {
        measure(protocol, Size { width, height });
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
    let Some(Request::StartConnect { protocol, size, .. }) = read_request_line(&mut input).unwrap()
    else {
        panic!("expected the normal helper startup request");
    };
    let event = fixture(protocol, size);
    write_event_line(&mut output, &full(size, Format::Bgra8)).unwrap();
    while let Some(request) = read_request_line(&mut input).unwrap() {
        match request {
            Request::RequestFrame => write_event_line(&mut output, &event).unwrap(),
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

fn measure(protocol: Protocol, size: Size) {
    let mut wire = CountBytes::default();
    write_event_line(&mut wire, &fixture(protocol, size)).unwrap();
    let scheme = protocol.provider_id();
    let profile =
        RemoteDesktopConnectionProfile::parse_quick_connect(&format!("{scheme}://fixture.invalid"))
            .unwrap();
    let mut provider = builtin_provider_manifest(Protocol::Rdp).unwrap();
    provider.protocol = protocol;
    provider.id = format!("frame-ipc-{scheme}");
    provider.entry.command = env::current_exe()
        .unwrap()
        .into_os_string()
        .into_string()
        .unwrap();
    provider.entry.args = vec![CHILD.into()];
    let config = RemoteDesktopWorkerConfig {
        worker_id: RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 1),
        profile,
        provider,
        password_available: false,
        initial_size: size,
        scale_factor: None,
        monitor_layout: Default::default(),
    };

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
        "{scheme},{name},{},{},{},{SAMPLES},{},{}",
        size.width,
        size.height,
        wire.0,
        percentile(50),
        percentile(95)
    );
}
