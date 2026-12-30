use super::*;
use crate::TerminalColor;
use oxideterm_modem_transfer::ModemIo;
use russh::{ChannelId, server};
#[path = "../../tests/support/ssh_peer.rs"]
mod ssh_peer;

struct Fixture<T: TerminalSessionBackend = SshPtySession> {
    runtime: Arc<Runtime>,
    server: ssh_peer::SshPeer,
    peer: server::Handle,
    channel: ChannelId,
    input: crossbeam_channel::Receiver<(Vec<u8>, Instant)>,
    terminal: T,
    wait_shutdown: fn(&T),
    registry: SshConnectionRegistry,
}
impl<T: TerminalSessionBackend> Fixture<T> {
    fn with_backend(create: impl FnOnce(SshSessionConfig) -> T, wait_shutdown: fn(&T)) -> Self {
        let mut server = ssh_peer::SshPeer::new();
        let runtime = server.runtime.clone();
        let registry = server.registry.clone();
        let input = server.input.clone();
        let config = server.config.take().unwrap();
        let mut terminal = create(
            SshSessionConfig::from(config)
                .with_runtime(runtime.clone())
                .with_registry(
                    registry.clone(),
                    ConnectionConsumer::Terminal("fixture".into()),
                )
                .with_trzsz_policy(Some(TrzszTransferPolicy::default())),
        );
        let (peer, channel) = server
            .ready
            .recv_timeout(Duration::from_secs(10))
            .expect("SSH shell startup");
        wait_until(|| {
            terminal.read_pending();
            terminal.is_interactive()
        });
        Self {
            runtime,
            server,
            peer,
            channel,
            input,
            terminal,
            registry,
            wait_shutdown,
        }
    }
    fn send(&self, bytes: &[u8]) {
        self.runtime
            .block_on(self.peer.data(self.channel, bytes.to_vec()))
            .unwrap();
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with_graphics(GraphicsOptions::default())
    }

    fn with_graphics(graphics: GraphicsOptions) -> Self {
        Self::with_backend(
            |config| SshPtySession::new(config, 80, 24, graphics, TerminalEncoding::Utf8, 1000),
            |terminal| wait_until(|| terminal.shared.finished.load(Ordering::Acquire)),
        )
    }
    fn barrier(&self) {
        let done = Arc::new(AtomicBool::new(false));
        let applied = done.clone();
        self.terminal
            .enqueue(0, move |_| {
                applied.store(true, Ordering::Release);
                Ok(())
            })
            .unwrap();
        wait_until(|| done.load(Ordering::Acquire));
    }
}
impl<T: TerminalSessionBackend> Drop for Fixture<T> {
    fn drop(&mut self) {
        self.terminal.shutdown();
        (self.wait_shutdown)(&self.terminal);
        self.server.stop();
    }
}
fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "SSH worker condition timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn public_mcp_observed_ssh_input_cannot_follow_a_tui_back_to_the_shell() {
    let mut fixture = Fixture::new();
    fixture.send(b"\x1b[?1049hEditor");
    wait_until(|| fixture.terminal.mode().contains(TermMode::ALT_SCREEN));
    let screen = || {
        fixture
            .terminal
            .search_source()
            .unwrap()
            .history_identity_and_switches()
    };
    let cancellation = tokio_util::sync::CancellationToken::new();
    let (id, editor_switch) = screen();
    fixture.send(b"\x1b[?1049lshell> ");
    wait_until(|| fixture.terminal.buffer_text().contains("shell>"));
    let (current_id, shell_switch) = screen();
    let input_version = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let stale = fixture
        .terminal
        .write_observed_input(
            b"\x03",
            false,
            (0, id, editor_switch),
            input_version.clone(),
            cancellation.clone(),
        )
        .unwrap();
    assert_eq!(
        stale.blocking_recv().unwrap(),
        crate::ObservedInputOutcome::Rejected
    );
    fixture.send(b"\r\n[sudo] password for fixture: ");
    wait_until(|| {
        fixture
            .terminal
            .buffer_text()
            .contains("password for fixture:")
    });
    let stale = fixture
        .terminal
        .write_observed_input(
            b"stale",
            true,
            (0, current_id, shell_switch),
            input_version.clone(),
            cancellation.clone(),
        )
        .unwrap();
    assert_eq!(
        stale.blocking_recv().unwrap(),
        crate::ObservedInputOutcome::Rejected
    );
    let version = fixture.terminal.automatic_input_count();
    // Stall the ordered writer so revocation happens after the second message is queued.
    let (blocked, wait) = std::sync::mpsc::sync_channel(0);
    let (release, resume) = std::sync::mpsc::sync_channel(0);
    fixture
        .terminal
        .shared
        .core
        .lock()
        .parser_state
        .send_command(SshTransportCommand::TrackedData {
            bytes: Zeroizing::new(b"barrier".to_vec()),
            require_idle_output: false,
            guard: None,
            completed: Box::new(move |_| {
                blocked.send(()).unwrap();
                resume.recv().unwrap();
            }),
        })
        .unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    let cancelled = fixture
        .terminal
        .write_observed_input(
            b"revoked",
            true,
            (version, current_id, shell_switch),
            input_version.clone(),
            cancellation.clone(),
        )
        .unwrap();
    cancellation.cancel();
    release.send(()).unwrap();
    assert_eq!(
        cancelled.blocking_recv().unwrap(),
        crate::ObservedInputOutcome::Rejected
    );
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"barrier"
    );
    let receipt = fixture
        .terminal
        .write_observed_input(
            b"current",
            true,
            (version, current_id, shell_switch),
            input_version.clone(),
            Default::default(),
        )
        .unwrap();
    assert_eq!(
        receipt.blocking_recv().unwrap(),
        crate::ObservedInputOutcome::Accepted
    );
    // SSH orders channel input. An incorrectly retained interrupt would arrive
    // first or share this delivery with the valid input.
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"current"
    );
}

#[test]
fn closed_shell_reconnect_preserves_output_and_shared_transport_after_failure() {
    let graphics = GraphicsOptions::default();
    let control = graphics.kitty_file_transmission.clone();
    let mut fixture = Fixture::with_graphics(graphics);
    let old_prompt = control.authorization_prompt().unwrap();
    assert!(old_prompt.resolve(true).unwrap());
    let connection = fixture.terminal.ssh_connection_handle().unwrap();
    let connection_id = connection.connection_id().to_string();
    let _runtime_guard = fixture.runtime.enter();
    let mut forward = fixture
        .runtime
        .block_on(connection.open_direct_tcpip("echo.test", 9000, "127.0.0.1", 0))
        .unwrap();
    fixture.send(b"previous output\r\n\x1b[?1049h\x1b[?2004h\x1b[?1000h");
    wait_until(|| fixture.terminal.mode().contains(TermMode::ALT_SCREEN));
    fixture
        .runtime
        .block_on(fixture.peer.eof(fixture.channel))
        .unwrap();
    fixture
        .runtime
        .block_on(fixture.peer.close(fixture.channel))
        .unwrap();
    wait_until(|| !fixture.terminal.lifecycle().is_running());
    assert!(control.authorization_prompt().is_none());
    fixture
        .terminal
        .reconnect_ssh(
            SshSessionConfig::for_existing_connection(
                "missing-connection",
                "fixture",
                22,
                "parser-test",
            )
            .with_registry(
                fixture.registry.clone(),
                ConnectionConsumer::Terminal("fixture".into()),
            )
            .with_runtime(fixture.runtime.clone()),
        )
        .unwrap();
    fixture.barrier();
    wait_until(|| {
        fixture
            .terminal
            .take_events()
            .iter()
            .any(|event| matches!(event, TerminalEvent::StartupFailed))
    });
    assert!(fixture.terminal.buffer_text().contains("previous output"));
    assert!(
        !fixture
            .terminal
            .mode()
            .intersects(TermMode::ALT_SCREEN | TermMode::BRACKETED_PASTE | TermMode::MOUSE_MODE)
    );
    fixture
        .terminal
        .reconnect_ssh(
            SshSessionConfig::for_existing_connection(&connection_id, "fixture", 22, "parser-test")
                .with_deferred_pty(true)
                .with_registry(
                    fixture.registry.clone(),
                    ConnectionConsumer::Terminal("fixture".into()),
                )
                .with_runtime(fixture.runtime.clone()),
        )
        .unwrap();
    fixture
        .terminal
        .resize_with_cell_size(TerminalResize::new(100, 30, 0, 0))
        .unwrap();
    let (peer, channel) = fixture
        .server
        .ready
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    fixture.peer = peer;
    fixture.channel = channel;
    wait_until(|| fixture.terminal.is_interactive());
    control.request_authorization();
    assert!(!old_prompt.resolve(true).unwrap());
    assert!(control.pending_authorization_prompt().is_some());
    fixture.send(b"\x1b[Hnew output\r\n");
    wait_until(|| fixture.terminal.buffer_text().contains("new output"));
    assert!(fixture.terminal.buffer_text().contains("previous output"));
    assert_eq!(
        fixture
            .terminal
            .ssh_connection_handle()
            .unwrap()
            .connection_id(),
        connection_id
    );
    fixture.terminal.write_text("new input").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"new input"
    );
    fixture.runtime.block_on(async {
        forward.write_all(b"still shared").await.unwrap();
        let mut reply = [0; 12];
        tokio::time::timeout(Duration::from_secs(5), forward.read_exact(&mut reply))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&reply, b"still shared");
    });
}

#[test]
fn ssh_worker_keeps_trigger_before_prompt_and_log_after_unlocking() {
    let mut fixture = Fixture::new();
    fixture
        .terminal
        .set_trigger_rules(crate::session::tests::ready_trigger_rules());
    fixture.terminal.set_output_capture(crate::OutputCapture {
        raw: false,
        printable: true,
        magic: false,
    });
    fixture.barrier();
    fixture.terminal.take_events();
    fixture.send(b"READY\r\nPassword:");
    let mut order = Vec::new();
    let mut visible = Vec::new();
    wait_until(|| {
        for event in fixture.terminal.take_events() {
            match event {
                TerminalEvent::TriggerMatched(m) => {
                    assert_eq!(m.trigger_id(), "ready");
                    order.push("trigger");
                }
                TerminalEvent::PrivilegePrompt(_) => order.push("prompt"),
                TerminalEvent::PrintableOutput(bytes) => {
                    visible.extend(bytes);
                    if visible.ends_with(b"Password:") {
                        order.push("log");
                    }
                }
                _ => {}
            }
        }
        visible.ends_with(b"Password:")
    });
    assert_eq!(visible, b"READY\r\nPassword:");
    assert_eq!(order, ["trigger", "prompt", "log"]);
}

#[test]
fn ssh_parses_and_sends_replies_without_ui_drains() {
    let mut fixture = Fixture::new();
    fixture.send(b"abc\x1b[6n");
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"\x1b[1;4R"
    );
    assert!(fixture.terminal.buffer_text().contains("abc"));
    fixture.terminal.write_text("input").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"input"
    );
    fixture.send("\r\n中文 🦀 final\r\n".as_bytes());
    wait_until(|| fixture.terminal.buffer_text().contains("中文 🦀 final"));
    assert!(fixture.terminal.read_pending());

    // No end marker, UI drain, or subsequent packet can wake this hidden pane.
    fixture.terminal.set_background_output(true);
    fixture.send(b"\x1b[?2026hquiet\x1b[6n");
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"\x1b[3;6R"
    );
    fixture.terminal.set_background_output(false);
    assert_eq!(
        fixture.terminal.snapshot().lines[2].text().trim_end(),
        "quiet"
    );
}

#[test]
fn ssh_palette_changes_rebuild_rows_and_answer_color_and_size_queries() {
    let mut fixture = Fixture::new();
    // Leave the cursor on the next row; the cursor row is always reported as damaged.
    fixture.send(b"\x1b[41mAB\x1b[0m\r\n");
    wait_until(|| fixture.terminal.buffer_text().contains("AB"));
    // Consume pending damage so only the palette change can invalidate the settled rows.
    let settled = fixture
        .terminal
        .snapshot_incremental(&fixture.terminal.snapshot());
    let settled = fixture.terminal.snapshot_incremental(&settled);
    assert_eq!(
        settled.lines[0].cells[0].bg,
        TerminalColor::rgb(0xff, 0x5c, 0x5c)
    );

    let mut ansi = [TerminalColor::rgb(0, 0, 0); 16];
    ansi[1] = TerminalColor::rgb(0xdc, 0x32, 0x2f);
    let light = TerminalPalette::new(
        TerminalColor::rgb(0x65, 0x7b, 0x83),
        TerminalColor::rgb(0xfd, 0xf6, 0xe3),
        TerminalColor::rgb(0x58, 0x6e, 0x75),
        ansi,
    );
    fixture.barrier();
    fixture.terminal.read_pending();
    let activity = fixture.terminal.activity_receiver();
    while fixture.runtime.block_on(async {
        tokio::time::timeout(Duration::from_millis(2), activity.notified())
            .await
            .unwrap_or(false)
    }) {}
    fixture.terminal.set_palette(light);
    assert!(fixture.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), activity.notified())
            .await
            .expect("palette application did not wake the UI")
    }));
    assert!(fixture.terminal.read_pending());
    let themed = fixture.terminal.snapshot_incremental(&settled);
    let row = &themed.lines[0].cells;
    assert_eq!(
        (row[0].bg, row[1].bg, row[2].bg),
        (
            TerminalColor::rgb(0xdc, 0x32, 0x2f),
            TerminalColor::rgb(0xdc, 0x32, 0x2f),
            TerminalColor::rgb(0xfd, 0xf6, 0xe3),
        )
    );

    fixture.send(b"\x1b]11;?\x07");
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"\x1b]11;rgb:fdfd/f6f6/e3e3\x07"
    );

    fixture
        .terminal
        .resize_with_cell_size(TerminalResize::new(80, 24, 20, 40))
        .unwrap();
    fixture.barrier();
    fixture.send(b"\x1b[14t");
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"\x1b[4;960;1600t"
    );
    fixture.send(b"\x1b[16t\x1b[?2048h\x1b[?2048h");
    for reply in [
        b"\x1b[6;40;20t".as_slice(),
        b"\x1b[48;24;80;960;1600t",
        b"\x1b[48;24;80;960;1600t",
    ] {
        assert_eq!(
            fixture
                .input
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .0,
            reply
        );
    }
    fixture
        .terminal
        .resize_with_cell_size(TerminalResize::new(80, 24, 10, 20))
        .unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"\x1b[48;24;80;480;800t"
    );
    for (pitch, expected) in [
        (8.25, b"\x1b[48;24;80;480;660t"),
        (8.5, b"\x1b[48;24;80;480;680t"),
    ] {
        fixture
            .terminal
            .resize_with_cell_size(TerminalResize::measured(80, 24, pitch, 20.))
            .unwrap();
        assert_eq!(
            fixture
                .input
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .0,
            expected
        );
    }
    fixture.send(b"\x1b[?2048l\x1b[?2048$p");
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"\x1b[?2048;2$y"
    );
}

#[test]
fn ssh_color_scheme_reports_follow_theme_changes_only_while_subscribed() {
    let mut fixture = Fixture::new();
    let input = fixture.input.clone();
    let expect_reply = |expected: &[u8]| {
        let mut actual = Vec::new();
        while actual.len() < expected.len() {
            actual.extend(input.recv_timeout(Duration::from_secs(5)).unwrap().0);
        }
        assert_eq!(actual, expected);
    };
    fixture.send(b"\x1b[?2031$p\x1b[?996n");
    expect_reply(b"\x1b[?2031;2$y\x1b[?997;1n");

    fixture.send(b"\x1b[?2031h\x1b[?2031$p");
    expect_reply(b"\x1b[?2031;1$y");
    let mut light = TerminalPalette::default();
    light.background = TerminalColor::rgb(0xfd, 0xf6, 0xe3);
    fixture.terminal.set_palette(light);
    expect_reply(b"\x1b[?997;2n");

    fixture.terminal.set_palette(TerminalPalette::default());
    expect_reply(b"\x1b[?997;1n");
    // An application-owned OSC change must not masquerade as a host theme change.
    fixture.send(b"\x1b]11;#ffffff\x07\x1b[?996n\x1b[5n");
    expect_reply(b"\x1b[?997;1n\x1b[0n");
    fixture.send(b"\x1b[?2031l\x1b[?2031$p");
    expect_reply(b"\x1b[?2031;2$y");
    fixture.terminal.set_palette(light);
    fixture.barrier();
    fixture.send(b"\x1b[5n");
    expect_reply(b"\x1b[0n");
    fixture.send(b"\x1b[?2031h\x1bc\x1b[?2031$p");
    expect_reply(b"\x1b[?2031;2$y");
}

#[test]
fn ssh_control_boundary_preserves_recording_encoding_resize_and_clear_order() {
    let mut fixture = Fixture::new();
    fixture.terminal.set_output_events_enabled(true);
    fixture.barrier();
    fixture.terminal.take_events();
    let manual = oxideterm_terminal_recording::TerminalRecorder::try_live(
        80,
        24,
        oxideterm_terminal_recording::TerminalRecordingOptions {
            capture_input: false,
            title: None,
            theme: None,
        },
    )
    .unwrap();
    fixture
        .terminal
        .set_manual_recording(Some(manual.feed()))
        .unwrap();
    fixture.barrier();
    let before = "before 中文\r\n".repeat(200);
    {
        let shared = fixture.terminal.shared.clone();
        let core = shared.core.lock();
        let start = core.handle.as_ref().unwrap().output_rx.published_sequence();
        fixture.send(before.as_bytes());
        wait_until(|| core.handle.as_ref().unwrap().output_rx.published_sequence() > start);
        fixture.terminal.set_manual_recording(None).unwrap();
        fixture.terminal.set_output_events_enabled(false);
        fixture.terminal.set_encoding(TerminalEncoding::Gbk);
        fixture
            .terminal
            .resize_with_cell_size(TerminalResize::new(100, 30, 8, 16))
            .unwrap();
        fixture.terminal.clear_buffer();
        let boundary = core.handle.as_ref().unwrap().output_rx.published_sequence();
        fixture.send(b"late-before-clear\r\n");
        wait_until(|| core.handle.as_ref().unwrap().output_rx.published_sequence() > boundary);
    }
    fixture.barrier();
    let recorded: Vec<u8> = fixture
        .terminal
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            TerminalEvent::Output(bytes) => Some(bytes),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(recorded, before.as_bytes());
    let saved =
        oxideterm_terminal_recording::AsciicastRecording::parse("manual", &manual.stop()).unwrap();
    assert_eq!(
        saved
            .events
            .iter()
            .map(|e| e.data.as_str())
            .collect::<String>(),
        before
    );
    fixture.send(b"\xc4\xe3\xba\xc3 after\r\n");
    wait_until(|| fixture.terminal.buffer_text().contains("你好 after"));
    let snapshot = fixture.terminal.snapshot();
    assert_eq!((snapshot.cols, snapshot.rows), (100, 30));
    assert!(!fixture.terminal.buffer_text().contains("before 中文"));
    assert!(fixture.terminal.buffer_text().contains("late-before-clear"));
    assert!(
        !fixture
            .terminal
            .take_events()
            .iter()
            .any(|event| matches!(event, TerminalEvent::Output(_)))
    );
}

#[test]
fn ssh_idle_releases_conversion_scratch_without_losing_a_split_gbk_character() {
    let mut fixture = Fixture::new();
    fixture.terminal.set_encoding(TerminalEncoding::Gbk);
    fixture.barrier();
    let mut burst = vec![b'x'; 16 * 1024];
    burst.push(0xd6);
    fixture.send(&burst);
    let scratch = || {
        fixture
            .terminal
            .shared
            .core
            .lock()
            .parser_state
            .scratch_capacity()
    };
    wait_until(|| scratch() >= 16 * 1024);
    fixture.barrier();
    wait_until(|| scratch() == 0);
    fixture.send(&[0xd0, b'!']);
    wait_until(|| fixture.terminal.buffer_text().contains('!'));
    assert!(fixture.terminal.buffer_text().trim_end().ends_with("中!"));
}

#[test]
fn ssh_stalled_ui_bounds_events_and_close_unblocks_the_producer() {
    let mut fixture = Fixture::new();
    fixture.terminal.set_background_output(true);
    fixture.terminal.set_output_events_enabled(true);
    fixture.barrier();
    fixture.terminal.take_events();
    let peer = fixture.peer.clone();
    let channel = fixture.channel;
    let producer = fixture.runtime.spawn(async move {
        for _ in 0..8192 {
            if peer.data(channel, vec![b'x'; 4096]).await.is_err() {
                break;
            }
        }
    });
    wait_until(|| fixture.terminal.shared.event_bytes.load(Ordering::Acquire) >= EVENT_BYTES);
    let (bytes, sequence) = {
        let core = fixture.terminal.shared.core.lock();
        (
            fixture.terminal.shared.event_bytes.load(Ordering::Acquire),
            core.consumed_sequence,
        )
    };
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        fixture.terminal.shared.core.lock().consumed_sequence,
        sequence
    );
    assert!(
        bytes < EVENT_BYTES + 16 * 1024,
        "one bounded parse turn may cross the delivery watermark"
    );
    // A pending output-ordered operation must not prevent Ctrl-C.
    fixture.terminal.clear_buffer();
    fixture.terminal.write_input(b"\x03").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(3))
            .expect("paused output blocked input")
            .0,
        b"\x03"
    );
    // A routed user key has a destination guard, not a prompt freshness requirement.
    let routed = b"send-keys -H -t %1 03\n";
    fixture
        .terminal
        .shared
        .core
        .lock()
        .parser_state
        .queue_tmux_commands([routed.to_vec()]);
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .0,
        routed.as_slice()
    );
    let (first, more) = fixture
        .terminal
        .take_frame_events(TerminalDrainBudget::new(4096, 1));
    assert!(more);
    assert_eq!(first.len(), 1);
    let mut batch = first;
    batch.extend(fixture.terminal.take_events());
    let captured: Vec<_> = batch
        .into_iter()
        .filter_map(|event| match event {
            TerminalEvent::Output(bytes) => Some(bytes),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(captured.len() >= 4096 && captured.iter().all(|&byte| byte == b'x'));
    // Draining a full queue must restart the producer without a new input edge.
    wait_until(|| fixture.terminal.shared.event_bytes.load(Ordering::Acquire) >= EVENT_BYTES);
    assert!(fixture.terminal.shared.core.lock().consumed_sequence > sequence);
    let started = Instant::now();
    fixture.terminal.shutdown();
    assert!(started.elapsed() < Duration::from_millis(100));
    wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
    assert!(fixture.terminal.take_events().is_empty());
    producer.abort();
}

#[test]
fn ssh_recording_pressure_preserves_output_and_services_input_and_close() {
    let _pressure_guard = crate::recording_test_support::RECORDING_PRESSURE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    use crate::recording_test_support::{AuditTestKeys, PausedFiles};
    use oxideterm_audit::{
        AuditContext, AuditPolicy, AuditService, AuditSource, AuditStore, RecordingState,
        StoredRecordingFrameKind,
    };
    use std::sync::mpsc;

    let corpus = Arc::new(
        (0..600_000)
            .map(|index| format!("{index:08}:0123456789abcdef0123456789abcdef\r\n"))
            .collect::<String>(),
    );
    for cancel in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("audit.db");
        let (entered, waiting) = mpsc::channel();
        let (resume, resumed) = mpsc::channel();
        let service = AuditService::with_recording_files(
            database.clone(),
            AuditTestKeys,
            Arc::new(PausedFiles {
                first: AtomicBool::new(false),
                entered,
                resume: Mutex::new(resumed),
            }),
        )
        .unwrap();
        let client = service.client();
        let runtime = Runtime::new().unwrap();
        runtime
            .block_on(client.set_policy(AuditPolicy {
                enabled: true,
                record_output: true,
                ..Default::default()
            }))
            .unwrap();
        let context = AuditContext::new(client.clone(), AuditSource::User)
            .session("ssh", "recording-fixture")
            .consumer();
        let mut fixture = Fixture::with_backend(
            |config| {
                SshPtySession::new_with_audit(
                    config,
                    Some(context),
                    80,
                    24,
                    Default::default(),
                    TerminalEncoding::Utf8,
                    100,
                    TerminalPalette::default(),
                    crate::UnicodeWidthPolicy::default(),
                )
            },
            |terminal| wait_until(|| terminal.shared.finished.load(Ordering::Acquire)),
        );
        let session_id = fixture
            .terminal
            .shared
            .core
            .lock()
            .handle
            .as_ref()
            .unwrap()
            .session_id
            .clone();
        fixture.send(b"before resize\r\n");
        wait_until(|| fixture.terminal.buffer_text().contains("before resize"));
        fixture
            .terminal
            .resize_with_cell_size(TerminalResize::new(100, 30, 8, 16))
            .unwrap();
        fixture.barrier();
        let peer = fixture.peer.clone();
        let channel = fixture.channel;
        let source = corpus.clone();
        let producer = fixture.runtime.spawn(async move {
            for bytes in source.as_bytes().chunks(16 * 1024) {
                if peer.data(channel, bytes.to_vec()).await.is_err() {
                    return;
                }
            }
            let _ = peer.eof(channel).await;
        });
        waiting
            .recv_timeout(Duration::from_secs(10))
            .expect("recording did not reach file I/O");
        wait_until(|| {
            !fixture
                .terminal
                .shared
                .core
                .lock()
                .parser_state
                .flush_recording()
        });
        let sequence = fixture.terminal.shared.core.lock().consumed_sequence;
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            fixture.terminal.shared.core.lock().consumed_sequence,
            sequence
        );
        assert!(
            fixture.terminal.lifecycle().is_running(),
            "EOF completed before recorded output drained"
        );
        fixture.terminal.clear_buffer();
        fixture.terminal.write_input(b"\x03").unwrap();
        assert_eq!(
            fixture
                .input
                .recv_timeout(Duration::from_secs(3))
                .expect("recording pressure blocked SSH input")
                .0,
            b"\x03"
        );
        if cancel {
            fixture.terminal.shutdown();
            wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
            producer.abort();
        }
        resume.send(()).unwrap();
        if !cancel {
            fixture.runtime.block_on(producer).unwrap();
            wait_until(|| {
                // History trimming emits UI events too. Drain them so this test
                // exercises recording pressure rather than a stalled UI consumer.
                fixture.terminal.take_events();
                !fixture.terminal.lifecycle().is_running()
            });
        }
        wait_until(|| {
            runtime
                .block_on(client.list_recordings(None, 10))
                .unwrap()
                .recordings
                .first()
                .is_some_and(|recording| recording.state != RecordingState::InProgress)
        });
        drop(fixture);
        drop(service);
        let store = AuditStore::open(&database, &AuditTestKeys).unwrap();
        let recording = store
            .list_recordings(None, 10)
            .unwrap()
            .recordings
            .remove(0);
        assert_eq!(
            recording.state,
            if cancel {
                RecordingState::Interrupted
            } else {
                RecordingState::Finished
            }
        );
        let mut actual = Vec::new();
        let mut resizes = Vec::new();
        let mut cursor = None;
        loop {
            let page = store
                .read_recording_page(&recording.id, cursor, None, 16)
                .unwrap();
            for frame in page.chunks.iter().flat_map(|chunk| &chunk.frames) {
                match &frame.kind {
                    StoredRecordingFrameKind::Output(bytes) => actual.extend_from_slice(bytes),
                    StoredRecordingFrameKind::Resize { columns, rows } => {
                        resizes.push((actual.len(), *columns, *rows))
                    }
                    StoredRecordingFrameKind::Gap { .. } => {
                        panic!("retryable SSH recording lost output")
                    }
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        let mut expected = b"before resize\r\n".to_vec();
        expected.extend_from_slice(corpus.as_bytes());
        expected.extend_from_slice(format!("\r\n[ssh session {session_id} closed]\r\n").as_bytes());
        assert_eq!(
            resizes,
            vec![(0, 80, 24), (b"before resize\r\n".len(), 100, 30)]
        );
        if cancel {
            assert!(actual.len() > b"before resize\r\n".len() && actual.len() < expected.len());
            assert_eq!(actual, expected[..actual.len()]);
        } else {
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn ssh_busy_snapshot_retries_after_the_final_output_without_another_packet() {
    let mut fixture = Fixture::new();
    let previous = fixture.terminal.snapshot();
    let (entered_tx, entered_rx) = crossbeam_channel::bounded(1);
    let (release_tx, release_rx) = crossbeam_channel::bounded(1);
    fixture
        .terminal
        .set_output_processor(Some(Arc::new(move |bytes| {
            if bytes == b"frame\r\n" {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            bytes.to_vec()
        })));
    fixture.barrier();
    let activity = fixture.terminal.activity_receiver();
    let notified = |limit| {
        fixture.runtime.block_on(async {
            tokio::time::timeout(limit, activity.notified())
                .await
                .unwrap_or(false)
        })
    };
    {
        // Publish two distinct SSH chunks before the parser can consume either.
        // Blocking the second exposes a premature wake even on a busy CI host.
        let core = fixture.terminal.shared.core.lock();
        while notified(Duration::from_millis(2)) {}
        let output = &core.handle.as_ref().unwrap().output_rx;
        for chunk in [b"last ".as_slice(), b"frame\r\n"] {
            let before = output.published_sequence();
            fixture.send(chunk);
            wait_until(|| output.published_sequence() > before);
        }
    }
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let partial_wake = notified(Duration::from_millis(2));
    assert!(
        fixture.terminal.try_initial_snapshot().is_none(),
        "a remount must not wait for the blocked parser"
    );
    assert!(
        fixture
            .terminal
            .try_render_snapshot(&previous, true)
            .is_none()
    );
    release_tx.send(()).unwrap();
    assert!(!partial_wake, "the first queued fragment woke the UI alone");
    assert!(
        notified(Duration::from_secs(5)),
        "the final fragment did not wake the UI"
    );
    wait_until(|| fixture.terminal.buffer_text().contains("last frame"));
    let (snapshot, _, _) = fixture
        .terminal
        .try_render_snapshot(&previous, false)
        .unwrap();
    assert_eq!(snapshot.lines[0].text().trim_end(), "last frame");
    fixture.terminal.set_focused(false).unwrap();
    fixture.barrier();
    let presented = fixture
        .terminal
        .read_pending_with_budget(TerminalDrainBudget::unlimited());
    assert!(
        presented.output_presented,
        "focus delivery must not reclassify the rendered output as unread"
    );
    assert_eq!(presented.drained_bytes, b"last frame\r\n".len());
    fixture.terminal.set_output_processor(None);
    fixture.barrier();
    fixture.send(b"new output\r\n");
    wait_until(|| fixture.terminal.buffer_text().contains("new output"));
    let unread = fixture
        .terminal
        .read_pending_with_budget(TerminalDrainBudget::unlimited());
    assert!(!unread.output_presented);
    assert_eq!(unread.drained_bytes, b"new output\r\n".len());
}

#[test]
fn stalled_and_closed_ssh_parser_leaves_an_existing_forward_consumer_usable() {
    for injected_runtime in [true, false] {
        let mut fixture = Fixture::with_backend(
            |mut config| {
                if !injected_runtime {
                    config.runtime = None;
                }
                SshPtySession::new(
                    config,
                    80,
                    24,
                    Default::default(),
                    TerminalEncoding::Utf8,
                    1000,
                )
            },
            |terminal| wait_until(|| terminal.shared.finished.load(Ordering::Acquire)),
        );
        let connection = fixture.terminal.ssh_connection_handle().unwrap();
        let consumer = ConnectionConsumer::PortForward("fixture-forward".into());
        let retained = fixture
            .registry
            .acquire_consumer_for_connection(connection.connection_id(), consumer.clone())
            .unwrap();
        let _runtime_guard = fixture.runtime.enter();
        let mut stream = fixture
            .runtime
            .block_on(retained.open_direct_tcpip("echo.test", 9000, "127.0.0.1", 0))
            .unwrap();
        fixture.terminal.set_output_events_enabled(true);
        fixture.barrier();
        fixture.terminal.take_events();
        let peer = fixture.peer.clone();
        let channel = fixture.channel;
        let producer = fixture.runtime.spawn(async move {
            for _ in 0..8192 {
                if peer.data(channel, vec![b'x'; 4096]).await.is_err() {
                    break;
                }
            }
        });
        wait_until(|| fixture.terminal.shared.event_bytes.load(Ordering::Acquire) >= EVENT_BYTES);
        let during_pressure = fixture.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), async {
                stream.write_all(b"forward under pressure").await.unwrap();
                let mut reply = [0; 22];
                stream.read_exact(&mut reply).await.unwrap();
                reply
            })
            .await
        });
        #[cfg(target_os = "macos")]
        {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("shared-channel.txt");
            std::fs::write(&path, b"SFTP remains readable while the terminal is paused").unwrap();
            let bytes = fixture.runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(3), async {
                    let sftp = connection.acquire_sftp().await.unwrap();
                    sftp.lock()
                        .await
                        .read_file_bytes(path.to_str().unwrap())
                        .await
                        .unwrap()
                })
                .await
                .expect("stalled terminal blocked the SFTP subsystem")
            });
            assert_eq!(bytes, b"SFTP remains readable while the terminal is paused");
            fixture.runtime.block_on(connection.clear_sftp());
        }
        producer.abort();
        fixture.terminal.shutdown();
        wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
        assert_eq!(
            during_pressure.expect("stalled terminal blocked a shared forwarding channel"),
            *b"forward under pressure"
        );
        fixture.runtime.block_on(async {
            stream.write_all(b"forward survives").await.unwrap();
            let mut reply = [0; 16];
            tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut reply))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&reply, b"forward survives");
            drop(stream);
        });
        let info = fixture
            .registry
            .list()
            .into_iter()
            .find(|info| info.connection_id == connection.connection_id())
            .unwrap();
        assert_eq!(info.consumers, vec![consumer.clone()]);
        fixture
            .registry
            .release(connection.connection_id(), &consumer);
    }
}

#[test]
fn ssh_controls_make_progress_during_continuous_output() {
    let mut fixture = Fixture::new();
    let stop = Arc::new(AtomicBool::new(false));
    let producer_stop = stop.clone();
    let peer = fixture.peer.clone();
    let channel = fixture.channel;
    let producer = fixture.runtime.spawn(async move {
        while !producer_stop.load(Ordering::Acquire) {
            if peer
                .data(channel, b"continuous output\r\n".repeat(1_024))
                .await
                .is_err()
            {
                break;
            }
        }
    });
    let mut largest = 0;
    wait_until(|| {
        let report = fixture
            .terminal
            .read_pending_with_budget(TerminalDrainBudget::unlimited());
        largest = largest.max(report.max_data_chunk_bytes);
        largest > SSH_OUTPUT_PARSE_SLICE_BYTES
            && fixture.terminal.buffer_text().contains("continuous output")
    });
    assert!(largest <= SSH_OUTPUT_BULK_SLICE_BYTES);
    fixture.terminal.write_text("interactive-input").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"interactive-input"
    );
    assert!(!producer.is_finished());
    stop.store(true, Ordering::Release);
    producer.abort();
}

#[test]
fn ssh_trzsz_transfer_writes_wake_the_parser_without_ui_polling() {
    let mut fixture = Fixture::new();
    fixture
        .terminal
        .set_output_processor(Some(Arc::new(|bytes| bytes.to_ascii_uppercase())));
    fixture.terminal.set_output_events_enabled(true);
    fixture.barrier();
    fixture.terminal.take_events();
    fixture.send(b"::TRZSZ:TRANSFER:R:1.1.6:9\n");
    let mut prompt = false;
    wait_until(|| {
        prompt |= fixture
            .terminal
            .take_events()
            .iter()
            .any(|event| matches!(event, TerminalEvent::TrzszTransferPrompt { .. }));
        prompt
    });
    let mut transfer = fixture.terminal.take_trzsz_transfer().unwrap();
    transfer.send_action(true, false).unwrap();
    let action = fixture
        .input
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .0;
    assert!(action.starts_with(b"#ACT:"));
    fixture.send(b"#CFG:eJyrVkrKzEssqlSySkvMKU7VUUrJLEpNLsmHi9QCANctDJE=\n");
    let cancel = transfer.input_handle();
    let (done_tx, done_rx) = crossbeam_channel::bounded(1);
    let reader = std::thread::spawn(move || {
        let config = transfer.recv_config();
        done_tx.send((transfer, config)).unwrap();
    });
    let received = done_rx.recv_timeout(Duration::from_secs(5));
    if received.is_err() {
        cancel.stop_transferring();
    }
    reader.join().unwrap();
    let (mut transfer, config) = received.unwrap();
    let config = config.unwrap();
    assert_eq!(config["binary"].as_bool(), Some(false));
    assert_eq!(config["directory"].as_bool(), Some(false));
    assert!(
        !fixture
            .terminal
            .take_events()
            .iter()
            .any(|event| matches!(event, TerminalEvent::Output(_)))
    );
    transfer.stop_transferring();
    fixture.terminal.interrupt_trzsz_transfer();
    fixture.barrier();
    fixture.send(b"\r\nafter transfer\r\n");
    wait_until(|| fixture.terminal.buffer_text().contains("AFTER TRANSFER"));
}

#[test]
fn ssh_close_during_authentication_releases_the_startup_consumer() {
    let mut peer = ssh_peer::SshPeer::with_auth_delay(Duration::from_secs(1));
    let config = SshSessionConfig::from(peer.config.take().unwrap())
        .with_runtime(peer.runtime.clone())
        .with_registry(
            peer.registry.clone(),
            ConnectionConsumer::Terminal("cancel-startup".into()),
        );
    let mut terminal = SshPtySession::new(
        config,
        80,
        24,
        Default::default(),
        TerminalEncoding::Utf8,
        100,
    );
    wait_until(|| {
        peer.registry
            .list()
            .iter()
            .any(|info| !info.consumers.is_empty())
    });
    assert!(terminal.lifecycle().is_running());
    assert!(!terminal.is_interactive());
    terminal.shutdown();
    wait_until(|| terminal.shared.finished.load(Ordering::Acquire));
    assert!(
        peer.registry
            .list()
            .iter()
            .all(|info| info.consumers.is_empty())
    );
    assert!(terminal.take_events().is_empty());
    assert!(peer.ready.try_recv().is_err());
}

#[test]
fn public_mcp_ssh_readiness_reports_refused_pty_and_shell() {
    for request in ["pty", "shell"] {
        let mut peer = ssh_peer::SshPeer::with_requests(Duration::ZERO, Some(request));
        let config = SshSessionConfig::from(peer.config.take().unwrap())
            .with_runtime(peer.runtime.clone())
            .with_deferred_pty(true);
        let mut term = SshPtySession::new(
            config,
            80,
            24,
            Default::default(),
            TerminalEncoding::Utf8,
            100,
        );
        let mut readiness = term.ssh_shell_readiness().unwrap();
        wait_until(|| term.is_interactive());
        assert_eq!(*readiness.borrow_and_update(), SshShellReadiness::Opening);
        term.resize_with_cell_size(TerminalResize::new(100, 30, 8, 16))
            .unwrap();
        peer.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), readiness.changed())
                .await
                .unwrap()
                .unwrap();
        });
        assert_eq!(*readiness.borrow(), SshShellReadiness::Closed, "{request}");
        assert!(peer.ready.try_recv().is_err());
        term.shutdown();
        wait_until(|| term.shared.finished.load(Ordering::Acquire));
    }
}

#[test]
fn observed_ssh_write_reports_partial_delivery_and_rejects_an_exhausted_window() {
    use oxideterm_ssh::SshTrackedWriteOutcome;
    // With a one-byte window russh's half-window threshold never grants more credit.
    let mut config = server::Config::default();
    config.window_size = 1;
    let mut peer = ssh_peer::SshPeer::with_server_config(Duration::ZERO, None, config);
    let client = oxideterm_ssh::SshTransportClient::new(peer.config.take().unwrap());
    let handle = peer
        .runtime
        .block_on(client.connect_shell_with_registry(
            peer.registry.clone(),
            ConnectionConsumer::Terminal("one-byte-window".into()),
        ))
        .unwrap();
    let send = |bytes: &[u8], token: tokio_util::sync::CancellationToken| {
        let (reply, received) = std::sync::mpsc::channel();
        handle
            .command_tx
            .try_send(SshTransportCommand::TrackedData {
                bytes: Zeroizing::new(bytes.to_vec()),
                require_idle_output: true,
                guard: Some((
                    token,
                    Box::new(|write| {
                        write();
                        true
                    }),
                )),
                completed: Box::new(move |outcome| {
                    let _ = reply.send(outcome);
                }),
            })
            .unwrap();
        received
    };
    let timeout = Duration::from_secs(5);
    let token = tokio_util::sync::CancellationToken::new();
    let partial = send(b"abc", token.clone());
    assert_eq!(peer.input.recv_timeout(timeout).unwrap().0, b"a");
    token.cancel();
    assert_eq!(
        partial.recv_timeout(timeout).unwrap(),
        SshTrackedWriteOutcome::PartiallyDelivered(1)
    );
    let rejected = send(b"new", Default::default());
    assert_eq!(
        rejected.recv_timeout(timeout).unwrap(),
        SshTrackedWriteOutcome::Rejected
    );
}

#[test]
fn ssh_deferred_consumer_close_during_pty_ack_preserves_the_pooled_shell() {
    let mut fixture = Fixture::new();
    let connection = fixture.terminal.ssh_connection_handle().unwrap();
    fixture.runtime.block_on(async {
        let pending = oxideterm_ssh::SshTransportClient::connect_shell_on_existing_connection(
            fixture.registry.clone(),
            connection.connection_id().to_string(),
            ConnectionConsumer::Terminal("pending".into()),
            0,
            0,
        )
        .await
        .unwrap();
        let (gate, wait) = tokio::sync::oneshot::channel();
        fixture.server.hold_pty.send(gate).unwrap();
        pending
            .command_tx
            .send(SshTransportCommand::Resize { cols: 80, rows: 24 })
            .await
            .unwrap();
        let resume = tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .unwrap()
            .unwrap();
        drop(pending);
        resume.send(()).unwrap();
    });
    // The server processes requests for the abandoned channel before its close.
    let closed = fixture
        .server
        .closed
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert_ne!(closed, fixture.channel);
    assert!(
        fixture.server.ready.is_empty(),
        "the cancelled channel requested a shell"
    );
    fixture.terminal.write_text("survived").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"survived"
    );
}

fn login_fixture(steps: Vec<crate::login::Step>, timeout: Duration) -> Fixture {
    Fixture::with_backend(
        |config| {
            SshPtySession::new(
                config
                    .with_post_connect_command(Some("after-login".into()))
                    .with_login_actions(crate::login::Plan {
                        steps: steps.into(),
                        timeout,
                        i18n: oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En),
                    }),
                80,
                24,
                GraphicsOptions::default(),
                TerminalEncoding::Utf8,
                100,
            )
        },
        |terminal| wait_until(|| terminal.shared.finished.load(Ordering::Acquire)),
    )
}

#[test]
fn ssh_login_actions_answer_only_the_latest_qualified_menu_and_reset_between_steps() {
    use crate::login::{Reply, Step};
    use oxideterm_terminal_triggers::{PreviousMatch, TerminalTriggerMatchMode};
    let mut history = PreviousMatch::default();
    history.matcher.mode = TerminalTriggerMatchMode::Regex;
    history.matcher.pattern = r"^(?P<id>\d+)\. production\z".into();
    let first = Step::with_previous(
        "Choose>",
        false,
        Reply::Template(Zeroizing::new("${prev.id}".into())),
        true,
        Some(&history),
    )
    .unwrap();
    let second = Step::with_previous(
        "Next>",
        false,
        Reply::Text(Zeroizing::new("${HOME}".into())),
        true,
        Some(&history),
    )
    .unwrap();
    let f = login_fixture(vec![first, second], Duration::from_secs(10));
    let send = |data: &[u8]| {
        let before = f.terminal.shared.core.lock().consumed_sequence;
        f.send(data);
        wait_until(|| f.terminal.shared.core.lock().consumed_sequence > before);
    };
    send(b"2. production\r\nChoose>\n3. staging\nChoose>");
    assert!(f.input.is_empty());
    send(b"\n5. production\nChoose>\rRefreshing menu");
    assert!(
        f.input.is_empty(),
        "a rewritten prompt must revoke its reply"
    );
    send(b"\n6. production\nChoose>\x08");
    assert!(
        f.input.is_empty(),
        "an erased delimiter must revoke its reply"
    );
    send(b"\n\x1b[32m12. production\x1b[0m\r\nChoo");
    assert!(f.input.is_empty());
    send(b"se>   ");
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"12\r"
    );
    send(b"Next>");
    assert!(f.input.is_empty());
    send(b"\n4. production\nNext>");
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"${HOME}\r"
    );
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"after-login\r"
    );
}

#[test]
fn ssh_login_actions_require_fresh_prompts_and_separate_credential_approvals() {
    use crate::login::{Credential, Reply, Step};
    let password = |id: &str| {
        Step::new(
            "Password:",
            false,
            Reply::Credential(Credential {
                id: id.into(),
                label: id.into(),
                revision: "1".into(),
                connection_id: "bastion".into(),
            }),
            true,
        )
        .unwrap()
    };
    let mut f = login_fixture(
        vec![
            Step::new(
                r"Select\s*>",
                true,
                Reply::Text(Zeroizing::new("2".into())),
                false,
            )
            .unwrap(),
            password("portal"),
            password("target"),
        ],
        Duration::from_secs(10),
    );
    let next_prompt = |f: &mut Fixture| {
        let mut prompt = None;
        wait_until(|| {
            prompt = f.terminal.take_events().into_iter().find_map(|e| match e {
                TerminalEvent::LoginAction(Some(n)) if n.credential.is_some() => Some(n),
                _ => None,
            });
            prompt.is_some()
        });
        prompt.unwrap()
    };
    // A local control barrier only covers output already published by the
    // transport. Wait for the parser to consume each fragment before testing
    // a device reply or sending the remainder of a masked echo.
    let send_fragment = |f: &Fixture, bytes: &[u8]| {
        let before = f.terminal.shared.core.lock().consumed_sequence;
        f.send(bytes);
        wait_until(|| f.terminal.shared.core.lock().consumed_sequence > before);
    };
    send_fragment(&f, b"\x1b[33mSel");
    assert!(f.terminal.buffer_text().contains("Sel"));
    let cancel = tokio_util::sync::CancellationToken::new();
    let reply = b"\x1b]5522;type=read:status=EPERM\x1b\\";
    let ack = f
        .terminal
        .queue_device_reply(reply, cancel.clone())
        .unwrap();
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        reply
    );
    assert!(ack.blocking_recv().unwrap());
    cancel.cancel();
    let rejected = f.terminal.queue_device_reply(b"cancelled", cancel).unwrap();
    assert!(!rejected.blocking_recv().unwrap());
    f.send(b"ect >\x1b[0m Password:");
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"2"
    );
    f.barrier();
    assert!(
        !f.terminal
            .take_events()
            .iter()
            .any(|e| matches!(e, TerminalEvent::LoginAction(Some(n)) if n.credential.is_some()))
    );
    f.send(b"\r\nPassword:");
    let first = next_prompt(&mut f);
    assert_eq!(first.credential.as_ref().unwrap().id, "portal");
    assert!(f.input.is_empty());
    first.approve(Zeroizing::new("fixture-one".into()));
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"fixture-one\r"
    );
    send_fragment(&f, b"fixt");
    assert!(!f.terminal.buffer_text().contains("fixt"));
    f.send(b"ure-one\r\nPassword:");
    let second = next_prompt(&mut f);
    assert_eq!(second.credential.as_ref().unwrap().id, "target");
    assert!(!f.terminal.buffer_text().contains("fixture-one"));
    first.approve(Zeroizing::new("stale".into()));
    second.approve(Zeroizing::new("fixture-two".into()));
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"fixture-two\r"
    );
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"after-login\r"
    );
    f.send(b"\r\nPassword:");
    f.terminal.write_input(b"manual").unwrap();
    assert_eq!(
        f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"manual"
    );
}

#[test]
fn ssh_login_actions_stop_on_timeout_cancel_or_manual_takeover_without_startup_input() {
    use crate::login::{Reply, Step};
    for stop in ["timeout", "cancel", "manual"] {
        let timeout = if stop == "timeout" {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(10)
        };
        let mut f = login_fixture(
            vec![
                Step::new(
                    "Select>",
                    false,
                    Reply::Text(Zeroizing::new("5".into())),
                    true,
                )
                .unwrap(),
            ],
            timeout,
        );
        if stop == "manual" {
            f.terminal.write_text("manual").unwrap();
            assert_eq!(
                f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
                b"manual"
            );
        } else {
            wait_until(|| {
                f.terminal
                    .take_events()
                    .into_iter()
                    .any(|event| match event {
                        TerminalEvent::LoginAction(Some(n)) if stop == "cancel" => {
                            n.cancel();
                            true
                        }
                        TerminalEvent::LoginAction(Some(n)) => {
                            n.message
                                == oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En)
                                    .t("ssh.login_actions.timeout")
                        }
                        _ => false,
                    })
            });
        }
        f.send(b"Select>");
        f.barrier();
        f.terminal.write_input(b"handoff").unwrap();
        assert_eq!(
            f.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
            b"handoff",
            "{stop}"
        );
    }
}

#[test]
fn ssh_deferred_shell_starts_after_layout_and_closes_without_stale_events() {
    let mut peer = ssh_peer::SshPeer::new();
    let mut config = peer.config.take().unwrap();
    config.post_connect_command = Some("after-layout".into());
    let config = SshSessionConfig::from(config)
        .with_runtime(peer.runtime.clone())
        .with_deferred_pty(true);
    let mut terminal = SshPtySession::new(
        config,
        80,
        24,
        Default::default(),
        TerminalEncoding::Utf8,
        100,
    );
    let mut readiness = terminal.ssh_shell_readiness().unwrap();
    wait_until(|| terminal.is_interactive());
    assert_eq!(*readiness.borrow_and_update(), SshShellReadiness::Opening);
    assert!(peer.ready.recv_timeout(Duration::from_millis(30)).is_err());
    terminal
        .resize_with_cell_size(TerminalResize::new(100, 30, 8, 16))
        .unwrap();
    peer.ready.recv_timeout(Duration::from_secs(5)).unwrap();
    peer.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), readiness.changed())
            .await
            .unwrap()
            .unwrap();
    });
    assert_eq!(*readiness.borrow(), SshShellReadiness::Ready);
    assert_eq!(
        peer.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"after-layout\r"
    );
    terminal.set_focused(false).unwrap();
    terminal.set_focused(true).unwrap();
    terminal
        .resize_with_cell_size(TerminalResize::new(120, 40, 8, 16))
        .unwrap();
    // A later input is an ordered barrier: focus/layout changes must not replay
    // the startup command before this input reaches the same SSH channel.
    terminal.write_text("manual-input").unwrap();
    assert_eq!(
        peer.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"manual-input"
    );
    terminal.shutdown();
    peer.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), readiness.changed())
            .await
            .unwrap()
            .unwrap();
    });
    assert_eq!(*readiness.borrow(), SshShellReadiness::Closed);
    wait_until(|| terminal.shared.finished.load(Ordering::Acquire));
    assert!(terminal.take_events().is_empty());
}

#[test]
fn discovery_target_runs_its_startup_command_without_lending_a_single_terminal_to_the_ide() {
    let mut peer = ssh_peer::SshPeer::new();
    let mut config = peer.config.take().unwrap();
    config.post_connect_command = Some("only-on-target".into());
    config.discovery_origin = Some(
        oxideterm_discovery::DiscoveryOrigin::new(
            "inventory".into(),
            "asset".into(),
            uuid::Uuid::new_v4(),
        )
        .with_instance(
            "prepared-asset".into(),
            Default::default(),
            std::sync::Arc::new(()),
        ),
    );
    let config = SshSessionConfig::from(config)
        .with_registry(
            peer.registry.clone(),
            ConnectionConsumer::Terminal("asset".into()),
        )
        .with_runtime(peer.runtime.clone())
        .with_deferred_pty(true);
    let mut terminal = SshPtySession::new(
        config,
        80,
        24,
        Default::default(),
        TerminalEncoding::Utf8,
        100,
    );
    wait_until(|| terminal.is_interactive());
    terminal
        .resize_with_cell_size(TerminalResize::new(100, 30, 8, 16))
        .unwrap();
    peer.ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let acquisition = terminal.acquire_shell_channel().unwrap();
    let denied = peer
        .runtime
        .block_on(acquisition)
        .unwrap()
        .err()
        .expect("single-terminal instance lent the IDE a shell");
    assert_eq!(
        denied.to_string(),
        oxideterm_ssh::SshTransportError::CommandChannelUnavailable.to_string()
    );
    assert_eq!(
        peer.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"only-on-target\r"
    );
    terminal.write_text("manual-input").unwrap();
    assert_eq!(
        peer.input.recv_timeout(Duration::from_secs(5)).unwrap().0,
        b"manual-input"
    );
    terminal.shutdown();
    wait_until(|| terminal.shared.finished.load(Ordering::Acquire));
}

#[test]
fn ssh_single_large_input_is_delivered_without_truncation() {
    let mut fixture = Fixture::new();
    fixture.barrier();
    let input = "large-input-".repeat(100_000);
    fixture.terminal.write_text(&input).unwrap();
    let mut received = Vec::new();
    while received.len() < input.len() {
        received.extend(
            fixture
                .input
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .0,
        );
    }
    assert_eq!(received, input.as_bytes());
    assert!(fixture.terminal.is_interactive());
    fixture.terminal.set_encoding(TerminalEncoding::Gbk);
    fixture.barrier();
    fixture.terminal.write_text("中").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        [0xd6, 0xd0]
    );
    fixture
        .terminal
        .write_protocol_bytes("中".as_bytes())
        .unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        [0xe4, 0xb8, 0xad]
    );
}

#[test]
fn retired_ssh_worker_cannot_release_or_publish_into_its_replacement() {
    let mut fixture = Fixture::new();
    let connection = fixture.terminal.ssh_connection_handle().unwrap();
    let keeper = ConnectionConsumer::NodeRouter("fixture-node".into());
    fixture
        .registry
        .acquire_consumer_for_connection(connection.connection_id(), keeper.clone())
        .unwrap();
    fixture.terminal.shutdown();
    let replacement_consumer = ConnectionConsumer::Terminal("replacement".into());
    let config = SshSessionConfig::for_existing_connection(
        connection.connection_id(),
        "127.0.0.1",
        22,
        "parser-test",
    )
    .with_registry(fixture.registry.clone(), replacement_consumer.clone())
    .with_runtime(fixture.runtime.clone());
    let mut replacement = SshPtySession::new(
        config,
        80,
        24,
        Default::default(),
        TerminalEncoding::Utf8,
        100,
    );
    let (peer, channel) = fixture
        .server
        .ready
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    wait_until(|| replacement.is_interactive());
    fixture
        .runtime
        .block_on(peer.data(channel, b"replacement-frame\r\n".to_vec()))
        .unwrap();
    wait_until(|| replacement.buffer_text().contains("replacement-frame"));
    wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
    assert!(fixture.terminal.take_events().is_empty());
    let info = fixture
        .registry
        .list()
        .into_iter()
        .find(|info| info.connection_id == connection.connection_id())
        .unwrap();
    assert_eq!(info.consumers, vec![keeper.clone(), replacement_consumer]);
    replacement.shutdown();
    wait_until(|| replacement.shared.finished.load(Ordering::Acquire));
    fixture
        .registry
        .release(connection.connection_id(), &keeper);
}

#[test]
fn closing_ssh_stops_a_trzsz_reader_waiting_for_the_peer() {
    let mut fixture = Fixture::new();
    fixture.send(b"::TRZSZ:TRANSFER:R:1.1.6:9\n");
    let mut transfer = None;
    wait_until(|| {
        transfer = fixture.terminal.take_trzsz_transfer();
        transfer.is_some()
    });
    let mut transfer = transfer.unwrap();
    let cancel = transfer.input_handle();
    let (done_tx, done_rx) = crossbeam_channel::bounded(1);
    let reader = std::thread::spawn(move || {
        done_tx.send(transfer.recv_config()).unwrap();
    });
    fixture.terminal.shutdown();
    let result = done_rx.recv_timeout(Duration::from_secs(5));
    if result.is_err() {
        cancel.stop_transferring();
    }
    reader.join().unwrap();
    assert!(
        matches!(result.unwrap(), Err(oxideterm_trzsz::TrzszError::InvalidState(reason)) if reason == "Stopped")
    );
    wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
}

#[test]
fn manual_modem_transfer_handoff_preserves_binary_data_and_wakes_writes() {
    let mut fixture = Fixture::new();
    fixture
        .terminal
        .begin_modem_transfer(TerminalModemTransferRequest::new(
            oxideterm_modem_transfer::DetectedModemProtocol::Xmodem,
            oxideterm_modem_transfer::ModemTransferDirection::Upload,
        ))
        .unwrap();
    let mut transfer = None;
    wait_until(|| {
        for event in fixture.terminal.take_events() {
            if let TerminalEvent::ModemTransferPrompt {
                transfer: ready, ..
            } = event
            {
                transfer = Some(ready);
            }
        }
        transfer.is_some()
    });
    let mut transfer = transfer.unwrap();
    ModemIo::write_all(&mut transfer, b"modem-write").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"modem-write"
    );
    let mut binary: Vec<u8> = (0..=255).collect();
    binary.extend_from_slice(&[0xe4, 0xbd]);
    fixture.send(&binary);
    let mut received = Vec::new();
    wait_until(|| {
        received.extend(transfer.drain_remote_output());
        received.len() >= binary.len()
    });
    assert_eq!(received, binary);
    fixture.terminal.shutdown();
    wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
    assert!(matches!(
        transfer.read_byte(Duration::from_millis(10)),
        Err(oxideterm_modem_transfer::ModemTransferError::Cancelled)
    ));
}

#[test]
fn ssh_parser_failure_is_reported_once_without_falling_back_to_ui_parsing() {
    let mut fixture = Fixture::new();
    fixture
        .terminal
        .set_output_processor(Some(Arc::new(|_| panic!("fixture processor failure"))));
    fixture.barrier();
    fixture.terminal.take_events();
    fixture.send(b"trigger failure");
    wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
    let events = fixture.terminal.take_events();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, TerminalEvent::ProcessingFailed))
            .count(),
        1
    );
    assert!(!fixture.terminal.is_interactive());
    assert!(fixture.terminal.take_events().is_empty());
    assert!(!fixture.terminal.buffer_text().contains("trigger failure"));
}

#[test]
fn ssh_packet_splits_preserve_grid_modes_selection_graphics_and_private_recording() {
    let prefix = "line0\r\n\x1b[31mred\x1b[0m 中文 e\u{301}\r\n\x1b[?1049hhidden\x1b[?1049l";
    let image = "\x1b7\x1b[6;41H\x1b_Gq=2,a=T,i=7,z=-1,C=1,f=24,s=2,v=2,m=0;AAAA/////wAAAP8A\x1b\\\x1b8\x1b7\x1b[9;41H\x1bP9;1q#1;2;100;0;0!30~\x1b\\\x1b[9;42HX\x1b8";
    let private =
        "\x1b]7719;v=3;kind=editor-clipboard;app=vim;op=copy;data=%73%65%63%72%65%74\x1b\\";
    let suffix = "\x1b[?2004hend\x1b[6n";
    let transcript = format!("{prefix}{image}{private}{suffix}").into_bytes();
    let expected_recording =
        format!("{prefix}\x1b7\x1b[6;41H\x1b8\x1b7\x1b[9;41H\x1b[9;42HX\x1b8{suffix}").into_bytes();
    let selection = Some(crate::TerminalSelectionRange {
        start_line: 1,
        start_col: 0,
        end_line: 1,
        end_col: 2,
        is_block: false,
    });
    let mut baseline = SshPtyCore::new_disconnected_for_test(
        SshSessionConfig::new("localhost", 22, "fixture"),
        80,
        24,
        Default::default(),
        TerminalEncoding::Utf8,
        1000,
    );
    // The disconnected reference has no shell startup; only set its parser geometry.
    baseline
        .parser_state
        .resize_with_cell_size(TerminalResize::new(80, 24, 10, 20))
        .unwrap();
    baseline.set_output_events_enabled(true);
    baseline.take_events();
    baseline.parser_state.feed_transport_output(&transcript);
    baseline.read_pending();
    baseline.set_selection(selection);
    let expected = baseline.snapshot();
    assert_eq!(
        baseline.buffer_text().lines().take(3).collect::<Vec<_>>(),
        ["line0", "red 中文 e\u{301}", "end"]
    );
    assert_eq!((expected.cursor_row, expected.cursor_col), (2, 3));
    assert!(baseline.mode().contains(TermMode::BRACKETED_PASTE));
    assert_eq!(expected.images.len(), 3);
    let image = &expected.images[0];
    assert_eq!(
        (image.row, image.col, image.pixel_width, image.pixel_height),
        (5, 40, 2, 2)
    );
    assert_eq!(
        &*image.data.as_ref().unwrap().rgba,
        &[
            0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255, 0, 255, 0, 255
        ]
    );
    let sixel = &expected.images[1];
    assert_eq!(
        (sixel.row, sixel.col, sixel.pixel_width, sixel.pixel_height),
        (8, 40, 30, 6)
    );
    assert_eq!(
        sixel.data.as_ref().unwrap().rgba.as_ref(),
        [255, 0, 0, 255].repeat(180)
    );
    // Versions are process-wide cache keys. Each replay uploads fresh Kitty and
    // Sixel images, but both fragments of the damaged Sixel share one upload.
    let mut last_version = 0;
    let mut checked_images = |mut images: Vec<crate::TerminalImageSnapshot>| {
        assert_eq!(images.len(), 3);
        assert!(images[0].version > last_version);
        assert!(images[1].version > images[0].version);
        assert_eq!(images[2].version, images[1].version);
        last_version = images[1].version;
        for (image, ordinal) in images.iter_mut().zip([1, 2, 2]) {
            let data = Arc::make_mut(image.data.as_mut().unwrap());
            assert_eq!(image.version, data.version);
            image.version = ordinal;
            data.version = ordinal;
        }
        images
    };
    let expected_images = checked_images(expected.images);
    for chunk_size in [1, 7, transcript.len()] {
        let mut fixture = Fixture::new();
        fixture
            .terminal
            .resize_with_cell_size(TerminalResize::new(80, 24, 10, 20))
            .unwrap();
        fixture.terminal.set_output_events_enabled(true);
        fixture.barrier();
        fixture.terminal.take_events();
        for chunk in transcript.chunks(chunk_size) {
            fixture.send(chunk);
            if chunk_size < transcript.len() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(
            fixture
                .input
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .0,
            b"\x1b[3;4R"
        );
        fixture.terminal.set_selection(selection);
        fixture.barrier();
        let history = fixture
            .terminal
            .history_capture(false, true, None, 16 * 1024 * 1024, &|| false)
            .unwrap();
        assert_eq!(
            history
                .rows
                .as_ref()
                .unwrap()
                .iter()
                .take(3)
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>(),
            ["line0", "red 中文 e\u{301}", "end"]
        );
        let actual = fixture.terminal.snapshot();
        assert_eq!(
            actual
                .lines
                .iter()
                .map(|row| &row.cells)
                .collect::<Vec<_>>(),
            expected
                .lines
                .iter()
                .map(|row| &row.cells)
                .collect::<Vec<_>>(),
            "chunk size {chunk_size}"
        );
        assert_eq!(
            checked_images(actual.images),
            expected_images,
            "chunk size {chunk_size}"
        );
        assert_eq!(fixture.terminal.mode(), baseline.mode());
        assert_eq!(fixture.terminal.selection(), selection);
        let mut recording = Vec::new();
        let mut clipboard = None;
        for event in fixture.terminal.take_events() {
            match event {
                TerminalEvent::Output(bytes) => recording.extend(bytes),
                TerminalEvent::EditorClipboard(event) => clipboard = Some(event.text),
                _ => {}
            }
        }
        assert_eq!(recording, expected_recording);
        assert_eq!(clipboard.as_deref().map(String::as_str), Some("secret"));
    }
}

#[test]
fn ssh_trzsz_backpressure_stops_at_the_transfer_buffer_and_cancel_wakes_it() {
    let mut fixture = Fixture::new();
    fixture.send(b"::TRZSZ:TRANSFER:R:1.1.6:9\n");
    let mut transfer = None;
    wait_until(|| {
        transfer = fixture.terminal.take_trzsz_transfer();
        transfer.is_some()
    });
    let mut transfer = transfer.unwrap();
    let input = transfer.input_handle();
    let peer = fixture.peer.clone();
    let channel = fixture.channel;
    let producer = fixture.runtime.spawn(async move {
        for _ in 0..1024 {
            if peer.data(channel, vec![b'x'; 4096]).await.is_err() {
                break;
            }
        }
    });
    let limit = oxideterm_trzsz::MAX_TRANSFER_CHUNK_SIZE * 2;
    wait_until(|| input.buffered_bytes() >= limit);
    let queued = input.buffered_bytes();
    assert!(queued <= limit + SSH_OUTPUT_PARSE_SLICE_BYTES);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(input.buffered_bytes(), queued);
    transfer.stop_transferring();
    fixture.terminal.interrupt_trzsz_transfer();
    fixture.barrier();
    assert_eq!(input.buffered_bytes(), 0);
    fixture.terminal.shutdown();
    wait_until(|| fixture.terminal.shared.finished.load(Ordering::Acquire));
    producer.abort();
}

#[test]
fn shell_ide_lease_isolates_protocol_and_restores_interactive_input() {
    let mut fixture = Fixture::new();
    fixture.terminal.set_output_events_enabled(true);
    fixture.barrier();
    fixture.send(b"shell ready\r\nold-long-root@host$ ");
    wait_until(|| fixture.terminal.buffer_text().contains("shell ready"));
    fixture.terminal.take_events();
    let acquisition = fixture.terminal.acquire_shell_channel().unwrap();
    let mut lease = fixture.runtime.block_on(acquisition).unwrap().unwrap();
    fixture.barrier();
    assert!(
        fixture
            .terminal
            .write_input(b"must not reach agent")
            .is_err()
    );
    fixture.send(b"private-file-token\n");
    let private = fixture.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), lease.output.recv())
            .await
            .unwrap()
            .unwrap()
    });
    assert_eq!(&*private, b"private-file-token\n");
    fixture.barrier();
    assert_eq!(
        fixture.terminal.buffer_text().trim(),
        "shell ready\nold-long-root@host$"
    );
    assert!(
        !fixture
            .terminal
            .take_events()
            .iter()
            .any(|event| matches!(event, TerminalEvent::Output(_)))
    );
    fixture
        .runtime
        .block_on(lease.write(b"agent-request\n"))
        .unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"agent-request\n"
    );
    let marker = format!("\x1e{}:RESTORED\x1f", lease.token);
    fixture.send(&marker.as_bytes()[..12]);
    fixture.send(&marker.as_bytes()[12..]);
    fixture.send(b"root@host$ ");
    wait_until(|| lease.is_restored() && fixture.terminal.buffer_text().contains("root@host$"));
    fixture.barrier();
    assert_eq!(
        fixture.terminal.buffer_text().trim(),
        "shell ready\nroot@host$"
    );
    let output: Vec<u8> = fixture
        .terminal
        .take_events()
        .into_iter()
        .filter_map(|event| {
            if let TerminalEvent::Output(bytes) = event {
                Some(bytes)
            } else {
                None
            }
        })
        .flatten()
        .collect();
    assert_eq!(output, b"root@host$ ");
    drop(lease);
    fixture.terminal.write_input(b"echo restored\n").unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"echo restored\n"
    );
    assert!(fixture.terminal.lifecycle().is_running());

    let acquisition = fixture.terminal.acquire_shell_channel().unwrap();
    let lease = fixture.runtime.block_on(acquisition).unwrap().unwrap();
    wait_until(|| fixture.terminal.shell_channel_owned());
    drop(lease);
    wait_until(|| !fixture.terminal.shell_channel_owned());
    fixture.send(b"typed");
    wait_until(|| fixture.terminal.buffer_text().contains("typed"));
    assert_eq!(
        fixture.terminal.buffer_text().trim(),
        "shell ready\nroot@host$ typed"
    );
    fixture
        .terminal
        .write_input(b"unused lease released\n")
        .unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"unused lease released\n"
    );

    let acquisition = fixture.terminal.acquire_shell_channel().unwrap();
    let lease = fixture.runtime.block_on(acquisition).unwrap().unwrap();
    let token = lease.token.clone();
    let mut released = lease.release_receiver();
    fixture.runtime.block_on(async {
        lease.write(b"failed-bootstrap\n").await.unwrap();
        drop(lease);
    });
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"failed-bootstrap\n"
    );
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        format!("\n#oxideterm-cancel-{token}\n").as_bytes(),
    );
    assert!(
        !*released.borrow(),
        "startup failure must remain pending during cleanup"
    );
    fixture.send(format!("\x1e{token}:RESTORED\x1foriginal shell usable\r\n").as_bytes());
    fixture.runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            released.wait_for(|released| *released),
        )
        .await
        .unwrap()
        .unwrap();
    });
    fixture
        .terminal
        .write_input(b"pwd after failure\n")
        .unwrap();
    assert_eq!(
        fixture
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .0,
        b"pwd after failure\n"
    );
    assert!(fixture.terminal.lifecycle().is_running());
}
