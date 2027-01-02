mod tests {
    use super::*;
    use std::path::PathBuf;

    #[cfg(unix)]
    use crate::recording_test_support::{AuditTestKeys, PausedFiles};

    use oxideterm_terminal_engine::{
        Dispatch, GraphicsTarget, Input, ShellInput, TerminalEngine, TerminalParser,
    };
    use oxideterm_terminal_engine::{event::VoidListener, screen::Config};
    use oxideterm_terminal_graphics::{GraphicsIngress, TerminalGraphicsSegment};

    use crate::process::{parse_lsof_cwd, parse_process_table_for_group};

    #[test]
    fn cursor_reports_reach_the_pty_without_draining_ui_events() {
        for direct_reply in [false, true] {
            let (mut listener, events) = local_event_channel();
            let (protocol_tx, protocol_rx) = unbounded();
            if direct_reply {
                listener.protocol_tx = Some(protocol_tx);
            }
            let size = TerminalSize {
                cols: 80,
                rows: 24,
                cell_width: 0,
                cell_height: 0,
            };
            let mut term = Term::new(Config::default(), &size, listener);
            let mut parser = TerminalParser::new();
            parser.advance(&mut term, b"\x1b[12;7H\x1b[6n");
            if direct_reply {
                assert!(
                    matches!(protocol_rx.try_recv().unwrap(), AlacEvent::PtyWrite(text) if text == "\x1b[12;7R")
                );
                assert!(
                    !events
                        .rx
                        .try_iter()
                        .any(|event| matches!(event, AlacEvent::PtyWrite(_)))
                );
            } else {
                // tmux pane owners still receive their replies for pane-specific routing.
                let replies = events
                    .rx
                    .try_iter()
                    .filter_map(|event| match event {
                        AlacEvent::PtyWrite(text) => Some(text),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(replies, ["\x1b[12;7R"]);
            }
        }
    }

    #[test]
    fn coalesced_wakeups_still_notify_activity_without_draining_event_queue() {
        let (listener, events) = local_event_channel();
        let activity = events.activity_receiver();

        listener.send_event(AlacEvent::Wakeup);
        assert_eq!(
            futures_util::FutureExt::now_or_never(activity.notified()),
            Some(true)
        );

        // Snapshot observers and budget-limited drains may consume activity
        // without draining `events` yet; subsequent wakeups must still signal
        // activity while keeping the underlying event queue bounded to one Wakeup.
        listener.send_event(AlacEvent::Wakeup);
        assert_eq!(
            futures_util::FutureExt::now_or_never(activity.notified()),
            Some(true)
        );
        assert!(matches!(events.try_recv(), Ok(AlacEvent::Wakeup)));
        assert!(events.try_recv().is_err());

        listener.send_event(AlacEvent::Wakeup);
        assert_eq!(
            futures_util::FutureExt::now_or_never(activity.notified()),
            Some(true)
        );
        assert!(matches!(events.try_recv(), Ok(AlacEvent::Wakeup)));
    }

    #[cfg(unix)]
    async fn wait_for_pty_text(session: &LocalPtySession, expected: &str) {
        let activity = session.event_rx.activity_receiver();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let text = session
                    .snapshot()
                    .lines
                    .iter()
                    .flat_map(|row| row.cells.iter().map(|cell| cell.ch))
                    .collect::<String>();
                if text.contains(expected) {
                    break;
                }
                assert!(activity.notified().await);
            }
        })
        .await
        .expect("PTY fixture did not reach its readiness marker");
    }

    #[cfg(unix)]
    #[test]
    fn local_encoding_change_finishes_utf8_before_a_quiet_gbk_tail() {
        let config = crate::LocalPtyConfig {
            shell: Some(crate::ShellInfo::new("test-sh", "Test", "/bin/sh").with_args(vec![
                "-c".into(),
                r#"stty -echo; printf READY; read -r a; printf X; read -r b; printf '\326\320'; read -r stay"#.into(),
            ])),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            80,
            6,
            config,
            Default::default(),
            TerminalEncoding::Utf8,
            100,
        )
        .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(wait_for_pty_text(&session, "READY"));
        // Emit the marker and unfinished scalar in one parser turn, independent
        // of how the kernel splits PTY reads.
        session.set_output_processor(Some(std::sync::Arc::new(|bytes| {
            if bytes == b"X" {
                b"OLD\xe4".to_vec()
            } else {
                bytes.to_vec()
            }
        })));
        session.write_input(b"\n").unwrap();
        runtime.block_on(wait_for_pty_text(&session, "OLD"));
        session.set_encoding(TerminalEncoding::Gbk);
        session.write_input(b"\n").unwrap();
        // D6 D0 is complete GBK. No newline or EOF may be needed to show it.
        runtime.block_on(wait_for_pty_text(&session, "OLD\u{fffd}中"));
        session.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn ordinary_pty_marker_never_receives_tmux_bootstrap_commands() {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("received");
        let config = crate::LocalPtyConfig {
            shell: Some(crate::ShellInfo::new("marker-fixture", "Marker fixture", "/bin/sh")
                .with_args(vec!["-c".into(),
                    r#"stty -echo; printf 'READY\n\033P1000p'; IFS= read -r line; printf '%s' "$line" > "$1"; IFS= read -r stay"#.into(),
                    "marker-fixture".into(), received.to_str().unwrap().into()])),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            80,
            6,
            config,
            Default::default(),
            Default::default(),
            100,
        )
        .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(wait_for_pty_text(&session, "READY"));
        session.write_input(b"probe\n").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if std::fs::read(&received).is_ok_and(|bytes| bytes == b"probe") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "unexpected PTY input: {:?}",
                std::fs::read(&received)
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(session.tmux_state().is_none());
        session.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn local_output_preprocessing_does_not_hold_the_grid_lock() {
        use std::time::{Duration, Instant};

        let config = crate::LocalPtyConfig {
            shell: Some(crate::ShellInfo::new("test-sh", "Test", "/bin/sh").with_args(vec![
                "-c".into(),
                r#"stty -echo; printf 'READY\r\n'; IFS= read -r line; printf '\rsample\r\n'; IFS= read -r stay"#.into(),
            ])),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            80,
            6,
            config,
            Default::default(),
            Default::default(),
            100,
        )
        .unwrap();
        let wait_for = |session: &LocalPtySession, expected: &str| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if session.snapshot().lines.iter().any(|row| {
                    let line: String = row.cells.iter().map(|cell| cell.ch).collect();
                    line.trim_end() == expected
                }) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            false
        };
        assert!(wait_for(&session, "READY"), "PTY did not reach its read");
        let grid = session.term.clone();
        let (checked, check) = std::sync::mpsc::sync_channel(1);
        session.set_output_processor(Some(std::sync::Arc::new(move |bytes| {
            let _ = checked.try_send(grid.try_lock_unfair().is_some());
            bytes.to_ascii_uppercase()
        })));
        session.write_input(b"go\n").unwrap();
        let unlocked = check.recv_timeout(Duration::from_secs(5));
        let rendered = wait_for(&session, "SAMPLE");
        session.shutdown();
        assert_eq!(unlocked, Ok(true), "preprocessing ran with the grid locked");
        assert!(rendered, "the grid did not receive the transformed output");
    }

    #[cfg(unix)]
    #[test]
    fn public_mcp_observed_local_pty_input_is_checked_after_pending_output_is_parsed() {
        use std::time::Duration;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let timeout = Duration::from_secs(5);
        for (transition, may_send) in [
            (r"\033[?1049hEditor", false),
            (r"\r\n[sudo] password for fixture: ", false),
            (r"\r\nordinary log line\r\n", true),
        ] {
            let config = LocalPtyConfig {
                shell: Some(ShellInfo::new("fixture", "Fixture", "/bin/sh").with_args(vec![
                    "-c".into(),
                    r#"stty -echo; printf 'READY\r\n'; IFS= read -r go; printf '%b' "$1"; IFS= read -r received; printf '\r\nRECEIVED=%s\r\n' "$received"; IFS= read -r stay"#.into(),
                    "fixture".into(), transition.into(),
                ])),
                load_profile: false,
                ..Default::default()
            };
            let mut session = TerminalSession::local_with_config_graphics_and_encoding(
                80,
                8,
                config,
                Default::default(),
                Default::default(),
                100,
            )
            .unwrap();
            let wait_for = |session: &TerminalSession, text: &str| {
                let deadline = std::time::Instant::now() + timeout;
                while !session.snapshot().lines.iter().any(|row| {
                    row.cells
                        .iter()
                        .map(|cell| cell.ch)
                        .collect::<String>()
                        .contains(text)
                }) {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "PTY did not show {text}"
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            wait_for(&session, "READY");
            let (parsing, started) = crossbeam_channel::bounded(1);
            let (resume, paused) = crossbeam_channel::bounded(1);
            let first = std::sync::atomic::AtomicBool::new(true);
            session.set_output_processor(Some(Arc::new(move |output| {
                if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    parsing.send(()).unwrap();
                    let _ = paused.recv_timeout(timeout);
                }
                output.to_vec()
            })));
            session.write_input(b"go\n").unwrap();
            started.recv_timeout(timeout).unwrap();
            let observed = session.interaction_version().unwrap();
            let receipt = session
                .write_observed_input(b"probe\n", true, observed, Default::default())
                .unwrap();
            resume.send(()).unwrap();
            let delivered =
                |receipt: tokio::sync::oneshot::Receiver<crate::ObservedInputOutcome>| {
                    runtime.block_on(async {
                        tokio::time::timeout(timeout, receipt)
                            .await
                            .unwrap()
                            .unwrap()
                            == crate::ObservedInputOutcome::Accepted
                    })
                };
            assert_eq!(delivered(receipt), may_send, "{transition}");
            if may_send {
                wait_for(&session, "RECEIVED=probe");
            } else {
                let current = session.interaction_version().unwrap();
                assert!(delivered(
                    session
                        .write_observed_input(b"fresh\n", true, current, Default::default(),)
                        .unwrap()
                ));
                wait_for(&session, "RECEIVED=fresh");
            }
            session.write_input(b"done\n").unwrap();
            let deadline = std::time::Instant::now() + timeout;
            while session.is_interactive() {
                session.read_pending();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(session.interaction_version(), None);
            wait_for(
                &session,
                if may_send {
                    "RECEIVED=probe"
                } else {
                    "RECEIVED=fresh"
                },
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn local_color_and_size_probes_finish_without_a_ui_event_drain() {
        let expected =
            b"\x1b]10;rgb:3333/3333/3333\x07\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[4;120;800t";
        let script = format!(
            "stty raw -echo; printf 'READY\\r\\n'; dd bs=1 count=1 >/dev/null 2>&1; printf '\\033]10;?\\007\\033]11;?\\007\\033[14t'; printf 'HEX'; dd bs=1 count={} 2>/dev/null | od -An -tx1 | tr -d ' \\n'; printf '\\r\\nDONE\\r\\n'",
            expected.len()
        );
        let config = crate::LocalPtyConfig {
            shell: Some(
                crate::ShellInfo::new("test-sh", "Test", "/bin/sh")
                    .with_args(vec!["-c".into(), script]),
            ),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            80,
            6,
            config,
            Default::default(),
            Default::default(),
            100,
        )
        .unwrap();
        let activity = session.event_rx.activity_receiver();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let wait_for = |session: &LocalPtySession, needle: &str| {
            runtime.block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    loop {
                        let text = session
                            .snapshot()
                            .lines
                            .iter()
                            .flat_map(|r| r.cells.iter().map(|c| c.ch))
                            .collect::<String>();
                        if text.contains(needle) {
                            return text;
                        }
                        assert!(activity.notified().await);
                    }
                })
                .await
                .expect("PTY probe did not finish without the UI")
            })
        };
        wait_for(&session, "READY");
        session.resize_with_cell_size(80, 6, 10, 20).unwrap();
        session.set_palette(TerminalPalette::new(
            TerminalColor::rgb(51, 51, 51),
            TerminalColor::rgb(255, 255, 255),
            TerminalColor::rgb(51, 51, 51),
            [TerminalColor::rgb(0, 0, 0); 16],
        ));
        session.write_input(b"x").unwrap();
        let text = wait_for(&session, "DONE");
        let hex = expected
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert!(
            text.contains(&format!("HEX{hex}")),
            "unexpected probe response: {text}"
        );
        session.shutdown();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_pty_failed_ide_restore_terminates_background_child_before_release() {
        use std::time::Duration;

        let directory = tempfile::tempdir().unwrap();
        // The background shell survives a PTY hangup and reports only an explicit termination.
        let script = r#"trap '' HUP
/bin/sh -c 'trap "printf terminated > child-result; exit 0" TERM; : > ready; sleep 8' &
wait"#;
        let config = crate::LocalPtyConfig {
            cwd: Some(directory.path().to_owned()),
            shell: Some(
                crate::ShellInfo::new("test-sh", "Test", "/bin/sh")
                    .with_args(vec!["-c".into(), script.into()]),
            ),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            80,
            6,
            config,
            Default::default(),
            Default::default(),
            100,
        )
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !directory.path().join("ready").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("background shell did not install its signal handler");

        let mut channel = session
            .acquire_shell_channel()
            .unwrap()
            .await
            .unwrap()
            .unwrap();
        let mut released = channel.release_receiver();
        channel.write(b"start\n").await.unwrap();
        channel.output.close();
        drop(channel);
        tokio::time::timeout(
            Duration::from_secs(5),
            released.wait_for(|released| *released),
        )
        .await
        .expect("failed IDE channel was not released")
        .unwrap();

        assert_eq!(
            std::fs::read(directory.path().join("child-result")).unwrap(),
            b"terminated"
        );
        session.drain_output();
        assert_eq!(session.lifecycle(), TerminalLifecycle::Exited(None));
        assert!(
            session
                .take_events()
                .iter()
                .any(|event| matches!(event, TerminalEvent::ProcessingFailed))
        );
    }

    #[cfg(unix)]
    #[test]
    fn local_pty_exit_records_actual_child_code_without_input() {
        use oxideterm_audit::{AuditContext, AuditOutcome, AuditQuery, AuditService, AuditSource};

        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &AuditTestKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), AuditTestKeys)
                .unwrap();
        let context =
            AuditContext::new(service.client(), AuditSource::User).session("local", "localhost");
        let config = crate::LocalPtyConfig {
            shell: Some(
                crate::ShellInfo::new("test-sh", "Test", "/bin/sh").with_args(vec![
                    "-c".into(),
                    "printf '\\033[?2026htail'; exit 7".into(),
                ]),
            ),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_encoding_and_audit(
            20,
            4,
            config,
            Default::default(),
            Default::default(),
            100,
            Some(context),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while session.lifecycle.is_running() && std::time::Instant::now() < deadline {
            session.drain_output();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(
            session.lifecycle,
            TerminalLifecycle::Exited(Some(7))
        ));
        // EOF, rather than another packet or the sync timer, completes the last frame.
        assert_eq!(session.snapshot().lines[0].text().trim_end(), "tail");
        let page = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(service.client().query(AuditQuery {
                limit: 20,
                ..Default::default()
            }))
            .unwrap();
        let exit = page.records.iter().find(|record| {
            record.details.operation.as_ref().is_some_and(|operation| {
                operation.action == "local_terminal_exit"
                    && operation.outcome == AuditOutcome::Failed
            })
        });
        assert_eq!(
            exit.unwrap().details.operation.as_ref().unwrap().exit_code,
            Some(7)
        );
    }

    #[cfg(unix)]
    #[test]
    fn local_reader_records_output_resize_and_exit_without_pane_drain() {
        use oxideterm_audit::{
            AuditContext, AuditPolicy, AuditService, AuditSource, RecordingState,
            StoredRecordingFrameKind,
        };

        let directory = tempfile::tempdir().unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), AuditTestKeys)
                .unwrap();
        let client = service.client();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime
            .block_on(client.set_policy(AuditPolicy {
                enabled: true,
                record_output: true,
                ..Default::default()
            }))
            .unwrap();
        let context =
            AuditContext::new(client.clone(), AuditSource::User).session("local", "localhost");
        let session_id = context.session_id.clone();
        let config = crate::LocalPtyConfig {
            shell: Some(
                crate::ShellInfo::new("test-sh", "Test", "/bin/sh").with_args(vec![
                    "-c".into(),
                    "stty -echo; printf 'ready\\r\\n'; IFS= read -r secret; printf 'done\\r\\n'"
                        .into(),
                ]),
            ),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_encoding_and_audit(
            80,
            24,
            config,
            Default::default(),
            Default::default(),
            100,
            Some(context),
        )
        .unwrap();
        assert_eq!(
            TerminalSessionBackend::audit_context(&session)
                .unwrap()
                .session_id,
            session_id
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut saw_ready = false;
        while std::time::Instant::now() < deadline {
            let list = runtime.block_on(client.list_recordings(None, 10)).unwrap();
            if let Some(recording) = list.recordings.first() {
                let page = runtime
                    .block_on(client.read_recording_page(recording.id.clone(), None, None, 10))
                    .unwrap();
                saw_ready = page
                    .chunks
                    .iter()
                    .flat_map(|chunk| &chunk.frames)
                    .any(|frame| {
                        matches!(&frame.kind, StoredRecordingFrameKind::Output(bytes)
                        if bytes.windows(b"ready".len()).any(|window| window == b"ready"))
                    });
            }
            if saw_ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(saw_ready);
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
        session.set_manual_recording(Some(manual.feed())).unwrap();
        session.resize(40, 12).unwrap();
        session.write_text("private-input\r").unwrap();

        let mut recording_id = None;
        while std::time::Instant::now() < deadline {
            let list = runtime.block_on(client.list_recordings(None, 10)).unwrap();
            if let Some(recording) = list.recordings.first()
                && recording.state == RecordingState::Finished
            {
                recording_id = Some(recording.id.clone());
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let page = runtime
            .block_on(client.read_recording_page(
                recording_id.expect("PTY exit should finish the recording"),
                None,
                None,
                10,
            ))
            .unwrap();
        let mut output = Vec::new();
        let mut sizes = Vec::new();
        for frame in page.chunks.iter().flat_map(|chunk| &chunk.frames) {
            match &frame.kind {
                StoredRecordingFrameKind::Output(bytes) => output.extend_from_slice(bytes),
                StoredRecordingFrameKind::Resize { columns, rows } => sizes.push((*columns, *rows)),
                StoredRecordingFrameKind::Gap { .. } => panic!("unexpected recording gap"),
            }
        }
        assert!(
            output
                .windows(b"ready".len())
                .any(|window| window == b"ready")
        );
        assert!(
            output
                .windows(b"done".len())
                .any(|window| window == b"done")
        );
        assert!(
            !output
                .windows(b"private-input".len())
                .any(|window| window == b"private-input")
        );
        session.set_manual_recording(None).unwrap();
        let manual =
            oxideterm_terminal_recording::AsciicastRecording::parse("manual", &manual.stop())
                .unwrap();
        assert_eq!((manual.width, manual.height), (80, 24));
        assert_eq!(manual.events[0].data, "40x12");
        let text: String = manual
            .events
            .iter()
            .skip(1)
            .map(|e| e.data.as_str())
            .collect();
        assert!(text.contains("done") && !text.contains("private-input"));
        assert!(sizes.contains(&(80, 24)));
        assert!(sizes.contains(&(40, 12)));
    }

    #[cfg(unix)]
    #[test]
    fn local_recording_pressure_preserves_output_and_services_input_and_close() {
        let _pressure_guard = crate::recording_test_support::RECORDING_PRESSURE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use oxideterm_audit::{
            AuditContext, AuditPolicy, AuditService, AuditSource, AuditStore, RecordingState,
            StoredRecordingFrameKind,
        };
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
        use std::time::{Duration, Instant};

        let corpus = (0..600_000)
            .map(|index| format!("{index:08}:0123456789abcdef0123456789abcdef\r\n"))
            .collect::<String>();
        for cancel in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let database = directory.path().join("audit.db");
            let fixture = directory.path().join("output");
            let acknowledged = directory.path().join("input");
            let ready = directory.path().join("ready");
            let finished = directory.path().join("finished");
            std::fs::write(&fixture, corpus.as_bytes()).unwrap();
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
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime
                .block_on(client.set_policy(AuditPolicy {
                    enabled: true,
                    record_output: true,
                    ..Default::default()
                }))
                .unwrap();
            let context = AuditContext::new(client.clone(), AuditSource::User)
                .session("local", "pressure-fixture");
            let config = crate::LocalPtyConfig {
                shell: Some(crate::ShellInfo::new("test-sh", "Test", "/bin/sh").with_args(vec![
                    "-c".into(),
                    r#"stty raw -echo; printf ready > "$3"; read line; cat "$1" & output=$!; dd bs=1 count=1 of="$2" 2>/dev/null; wait "$output"; printf finished > "$4"; read line"#.into(),
                    "pressure-fixture".into(), fixture.to_string_lossy().into_owned(), acknowledged.to_string_lossy().into_owned(), ready.to_string_lossy().into_owned(), finished.to_string_lossy().into_owned(),
                ])), load_profile: false, ..Default::default()
            };
            let mut session = LocalPtySession::spawn_with_config_graphics_encoding_and_audit(
                120,
                24,
                config,
                Default::default(),
                Default::default(),
                100,
                Some(context),
            )
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while !ready.exists() {
                assert!(Instant::now() < deadline, "PTY did not become ready");
                std::thread::yield_now();
            }
            session.write_input(b"\n").unwrap();
            waiting
                .recv_timeout(Duration::from_secs(30))
                .expect("recording did not reach file I/O");
            let pressure_deadline = Instant::now() + Duration::from_secs(30);
            while !session
                .stats_rx
                .take()
                .is_some_and(|r| r.recording_backpressured)
            {
                assert!(
                    Instant::now() < pressure_deadline,
                    "PTY did not report recording pressure"
                );
                std::thread::yield_now();
            }
            assert!(
                !finished.exists(),
                "producer finished before pressure reached the PTY"
            );
            session.write_input(b"x").unwrap();
            let input_deadline = Instant::now() + Duration::from_secs(3);
            while std::fs::read(&acknowledged).unwrap_or_default() != b"x" {
                assert!(
                    Instant::now() < input_deadline,
                    "recording pressure blocked PTY input"
                );
                std::thread::yield_now();
            }
            if cancel {
                let reader = session.io_thread.take().unwrap();
                session.shutdown();
                let close_deadline = Instant::now() + Duration::from_secs(3);
                while !reader.is_finished() {
                    assert!(
                        Instant::now() < close_deadline,
                        "closing PTY waited for recording I/O"
                    );
                    std::thread::yield_now();
                }
                reader.join().unwrap();
            }
            resume.send(()).unwrap();
            if !cancel {
                let finish_deadline = Instant::now() + Duration::from_secs(30);
                while !finished.exists() {
                    assert!(
                        Instant::now() < finish_deadline,
                        "PTY did not resume after recording capacity returned"
                    );
                    session.drain_output();
                    std::thread::yield_now();
                }
                session.write_input(b"\n").unwrap();
            }
            let complete_deadline = Instant::now() + Duration::from_secs(30);
            loop {
                session.drain_output();
                let list = runtime.block_on(client.list_recordings(None, 10)).unwrap();
                if list
                    .recordings
                    .first()
                    .is_some_and(|recording| recording.state != RecordingState::InProgress)
                {
                    break;
                }
                assert!(
                    Instant::now() < complete_deadline,
                    "recording did not finish"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            drop(service);
            let store = AuditStore::open(&database, &AuditTestKeys).unwrap();
            let list = store.list_recordings(None, 10).unwrap();
            assert_eq!(
                list.recordings[0].state,
                if cancel {
                    RecordingState::Interrupted
                } else {
                    RecordingState::Finished
                }
            );
            let mut actual = Vec::new();
            let mut cursor = None;
            loop {
                let page = store
                    .read_recording_page(&list.recordings[0].id, cursor, None, 16)
                    .unwrap();
                for frame in page.chunks.iter().flat_map(|chunk| &chunk.frames) {
                    match &frame.kind {
                        StoredRecordingFrameKind::Output(bytes) => actual.extend_from_slice(bytes),
                        StoredRecordingFrameKind::Gap { .. } => {
                            panic!("accepted PTY output was lost")
                        }
                        StoredRecordingFrameKind::Resize { .. } => {}
                    }
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
            if cancel {
                assert!(!actual.is_empty() && actual.len() < corpus.len());
                assert_eq!(actual, corpus.as_bytes()[..actual.len()]);
            } else {
                assert_eq!(actual, corpus.as_bytes());
                assert_eq!(client.health().unrecorded, 0);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn busy_render_snapshot_preserves_damage_and_selection_for_retry() {
        let config = crate::LocalPtyConfig {
            shell: Some(
                crate::ShellInfo::new("test-sh", "Test", "/bin/sh")
                    .with_args(vec!["-c".into(), "read line".into()]),
            ),
            load_profile: false,
            ..Default::default()
        };
        let session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            20,
            4,
            config,
            Default::default(),
            Default::default(),
            100,
        )
        .unwrap();
        let previous = session.snapshot();
        let term = session.term.clone();
        let mut guard = term.lock_unfair();
        let mut parser = TerminalParser::new();
        parser.advance(&mut *guard, b"\x1b[?2004hupdated");
        let range = crate::TerminalSelectionRange {
            start_line: 0,
            end_line: 0,
            start_col: 0,
            end_col: 2,
            is_block: false,
        };
        crate::selection::set_term_selection(&mut guard, Some(range));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            tx.send(session.try_render_snapshot(&previous, true))
                .unwrap();
            (session, previous)
        });
        let attempt = rx.recv_timeout(std::time::Duration::from_millis(100));
        drop(guard);
        let (mut session, previous) = worker.join().unwrap();
        let next = session.try_render_snapshot(&previous, true);
        session.shutdown();
        assert!(
            matches!(attempt, Ok(None)),
            "render waited for the busy parser"
        );
        let (snapshot, selection, mode) = next.unwrap();
        assert!(mode.contains(TermMode::BRACKETED_PASTE));
        assert_eq!(selection, Some(range));
        let text: String = snapshot.lines[0]
            .cells
            .iter()
            .take(7)
            .map(|cell| cell.ch)
            .collect();
        assert_eq!(text, "updated");
    }

    #[test]
    fn focus_reports_are_gated_by_terminal_mode() {
        assert_eq!(focus_report_sequence(false, true), None);
        assert_eq!(focus_report_sequence(false, false), None);
        assert_eq!(
            focus_report_sequence(true, true),
            Some(b"\x1b[I".as_slice())
        );
        assert_eq!(
            focus_report_sequence(true, false),
            Some(b"\x1b[O".as_slice())
        );
    }

    #[cfg(unix)]
    #[test]
    fn queued_local_resize_does_not_wait_for_the_grid_and_reflows_before_acknowledging() {
        let config = crate::LocalPtyConfig {
            shell: Some(
                crate::ShellInfo::new("resize-test", "Test", "/bin/sh")
                    .with_args(vec!["-c".into(), "read line".into()]),
            ),
            load_profile: false,
            ..Default::default()
        };
        let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
            20,
            4,
            config,
            Default::default(),
            Default::default(),
            100,
        )
        .unwrap();
        let previous = session.snapshot();
        let term = session.term.clone();
        let mut guard = term.lock_unfair();
        let mut parser = TerminalParser::new();
        parser.advance(&mut *guard, b"abcdefghijklmnop");
        let (tx, rx) = std::sync::mpsc::channel();
        let caller = std::thread::spawn(move || {
            session
                .request_resize(TerminalResize::new(15, 4, 8, 16))
                .unwrap();
            session
                .request_resize(TerminalResize::new(10, 4, 8, 16))
                .unwrap();
            tx.send(session.try_render_snapshot(&previous, false))
                .unwrap();
            (session, previous)
        });
        let accepted = rx.recv_timeout(std::time::Duration::from_millis(100));
        drop(guard);
        let (mut session, previous) = caller.join().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let next = loop {
            if let Some(snapshot) = session.try_render_snapshot(&previous, true) {
                break Some(snapshot.0);
            }
            if std::time::Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert!(
            matches!(accepted, Ok(None)),
            "resize blocked on the grid or acknowledged it before reflow"
        );
        let next = next.expect("worker did not acknowledge the latest resize");
        assert_eq!((next.cols, next.rows), (10, 4));
        // Reflow may move the beginning of the logical line into scrollback.
        let contents = session.snapshot_with_display_offset(
            next.scrollback_lines,
            next.rows + next.scrollback_lines,
            None,
        );
        session.shutdown();
        assert_eq!(
            contents.lines[0]
                .cells
                .iter()
                .map(|cell| cell.ch)
                .collect::<String>(),
            "abcdefghij"
        );
        assert_eq!(
            contents.lines[1]
                .cells
                .iter()
                .take(6)
                .map(|cell| cell.ch)
                .collect::<String>(),
            "klmnop"
        );
    }

    #[test]
    fn terminal_resize_request_clamps_to_minimum_grid() {
        let resize = TerminalResize::new(0, 1, 12, 24);

        assert_eq!(resize.cols, 2);
        assert_eq!(resize.rows, 2);
        assert_eq!(resize.cell_width, 12);
        assert_eq!(resize.cell_height, 24);
    }

    #[test]
    fn ssh_resize_rebases_command_mark_coordinates_only_when_grid_changes() {
        let mut session = crate::session::SshPtyCore::new_disconnected_for_test(
            SshSessionConfig::new("127.0.0.1", 9, "nobody"),
            80,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            1000,
        );

        session
            .resize_with_cell_size(TerminalResize::new(80, 24, 8, 16))
            .expect("cell-only resize should succeed");
        assert!(!session.take_events().iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reflowed { .. })
        )));

        session
            .resize_with_cell_size(TerminalResize::new(100, 24, 8, 16))
            .expect("grid resize should succeed");
        assert!(session.take_events().iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reflowed {
                cols: 100,
                rows: 24,
                ..
            })
        )));
    }

    #[test]
    fn process_group_parser_ignores_zombies_and_picks_latest_pid() {
        let ps_output = "\
          100   42 S\n\
          101   42 Z\n\
          205   99 S\n\
          103   42 S+\n";

        assert_eq!(parse_process_table_for_group(ps_output, 42), Some(103));
        assert_eq!(parse_process_table_for_group(ps_output, 123), None);
    }

    #[test]
    fn lsof_cwd_parser_reads_name_record() {
        let lsof_output = "p12345\nn/Users/dominical/Documents/OxideTerm\n";
        assert_eq!(
            parse_lsof_cwd(lsof_output),
            Some(PathBuf::from("/Users/dominical/Documents/OxideTerm"))
        );
    }

    #[test]
    fn logical_search_splits_matches_across_wrapped_rows() {
        let cell_map = vec![
            (-1, 0, 1),
            (-1, 1, 2),
            (-1, 2, 3),
            (0, 0, 1),
            (0, 1, 2),
            (0, 2, 3),
        ];
        let matches = search_logical_line_matches("abcdef", &cell_map, "cde", 80);

        assert_eq!(
            matches,
            vec![TerminalSearchMatch {
                line: -1,
                start_col: 2,
                end_col: 3,
                ranges: vec![
                    TerminalSearchRange {
                        line: -1,
                        start_col: 2,
                        end_col: 3,
                    },
                    TerminalSearchRange {
                        line: 0,
                        start_col: 0,
                        end_col: 2,
                    },
                ]
                .into(),
            }]
        );
    }

    #[test]
    fn sixel_queries_report_capabilities_and_actual_modes() {
        for enabled in [false, true] {
            let (listener, events) = local_event_channel();
            let size = TerminalSize {
                cols: 12,
                rows: 6,
                cell_width: 10,
                cell_height: 6,
            };
            let term = std::cell::RefCell::new(Term::new(Config::default(), &size, listener));
            let mut parser = TerminalParser::new();
            let mut ingress = GraphicsIngress::new(GraphicsOptions {
                sixel: enabled,
                ..GraphicsOptions::default()
            });
            ingress.attach_grid(term.borrow_mut().graphics_events());
            let mut replies = Vec::new();
            ingress.advance_ordered(b"\x1b[c\x1b[?80$p\x1b[?80h\x1b[?80$p\x1b[?1070$p\x1b[?8452$p\x1b[?1;1S\x1b[?1;3;16S\x1b[?1;1S\x1b[?2;3;100;80S\x1b[?2;1S\x1b[?1;3;1024S\x1b[?1;9S\x1b[?3;1S\x1b[?1;2S\x1b[c",
                |segment| match segment {
                    TerminalGraphicsSegment::Terminal(bytes) => parser.advance(&mut *term.borrow_mut(), &bytes),
                    TerminalGraphicsSegment::Event(TerminalGraphicsEvent::Respond(bytes)) => replies.push(bytes),
                    TerminalGraphicsSegment::Event(_) => {},
                }, || graphics_cursor_from_term(&term.borrow(), size));
            let core = events
                .rx
                .try_iter()
                .filter_map(|e| {
                    if let AlacEvent::PtyWrite(text) = e {
                        Some(text)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            assert_eq!(
                core,
                if enabled {
                    vec![
                        "\x1b[?62;4c",
                        "\x1b[?80;2$y",
                        "\x1b[?80;1$y",
                        "\x1b[?1070;1$y",
                        "\x1b[?8452;2$y",
                        "\x1b[?1;0;256S",
                        "\x1b[?1;0;16S",
                        "\x1b[?1;0;16S",
                        "\x1b[?2;0;100;80S",
                        "\x1b[?2;0;100;80S",
                        "\x1b[?1;3;16S",
                        "\x1b[?1;2;16S",
                        "\x1b[?3;1;0S",
                        "\x1b[?1;0;256S",
                        "\x1b[?62;4c",
                    ]
                } else {
                    vec![
                        "\x1b[?6c",
                        "\x1b[?80;0$y",
                        "\x1b[?80;0$y",
                        "\x1b[?1070;0$y",
                        "\x1b[?8452;0$y",
                        "\x1b[?6c",
                    ]
                }
            );
            assert!(replies.is_empty());
        }
    }

    #[test]
    fn split_synchronized_redraw_keeps_cursor_and_cells_until_frame_end() {
        let size = TerminalSize {
            cols: 20,
            rows: 5,
            cell_width: 10,
            cell_height: 20,
        };
        // Exercise the same graphics and shell scanners that precede the local PTY parser.
        for recording in [false, true] {
            let mut term = Term::new(Config::default(), &size, VoidListener);
            let mut engine = TerminalEngine::new(GraphicsOptions::default());
            let mut shell = crate::shell_integration::TerminalShellIntegration::default();
            let graphics = TerminalGraphicsState::default();
            TerminalEngine::apply_local_ansi(&mut term, b"\x1b[4;3H");
            let mut snapshot =
                snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
            let frame = b"\x1b[?2026h\x1b[2;1H*\x1b[4;5H\x1b[?2026l";
            for (index, byte) in frame.iter().enumerate() {
                let mut changes = Vec::new();
                engine.dispatch(
                    &mut term,
                    size,
                    Input::Bytes(std::slice::from_ref(byte)),
                    GraphicsTarget::Deferred(&mut changes),
                    |segment| match segment {
                        Dispatch::Text {
                            parser,
                            term,
                            bytes,
                            proof,
                        } => {
                            if recording {
                                shell.advance_with_recording(
                                    parser,
                                    term,
                                    ShellInput::new(bytes, std::str::from_utf8(bytes).ok(), proof),
                                    |_| {},
                                );
                            } else {
                                shell.advance(parser, term, bytes, |_| {});
                            }
                        }
                        Dispatch::Flush { parser, term } => {
                            shell.advance_observed(
                                parser,
                                term,
                                ShellInput::sync_flush(),
                                recording,
                                |_| {},
                            );
                        }
                        Dispatch::Reply(_) => panic!("redraw must stay terminal output"),
                    },
                );
                assert!(changes.is_empty(), "redraw must not emit graphics");
                snapshot = incremental_snapshot_from_term(
                    &mut term,
                    size,
                    &graphics,
                    &TerminalPalette::default(),
                    &snapshot,
                );
                let complete = index + 1 == frame.len();
                assert_eq!(
                    (snapshot.cursor_row, snapshot.cursor_col),
                    if complete { (3, 4) } else { (3, 2) },
                    "byte {index}, recording {recording}"
                );
                assert_eq!(
                    snapshot.lines[1].cells[0].ch,
                    if complete { '*' } else { ' ' }
                );
                assert_eq!(snapshot.cursor_shape, TerminalCursorShape::Block);
                let frame = &snapshot;
                let painted_cursors = snapshot
                    .lines
                    .iter()
                    .enumerate()
                    .flat_map(|(row, line)| {
                        line.cells.iter().enumerate().filter_map(move |(col, _)| {
                            frame.cursor_at(row, col).then_some((row, col))
                        })
                    })
                    .collect::<Vec<_>>();
                assert_eq!(painted_cursors, [if complete { (3, 4) } else { (3, 2) }]);
            }
        }
    }

    #[test]
    fn full_screen_application_can_hide_and_restore_the_snapshot_cursor() {
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 10,
            cell_height: 20,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let graphics = TerminalGraphicsState::default();

        // TUI applications commonly move the cursor into scratch space before hiding it.
        parser.advance(&mut term, b"\x1b[6;41H\x1b[?25l");
        let hidden = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
        assert_eq!(hidden.cursor_col, 40);
        assert_eq!(hidden.cursor_row, 5);
        assert_eq!(hidden.cursor_shape, TerminalCursorShape::Hidden);

        parser.advance(&mut term, b"\x1b[?25h");
        let visible = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
        assert_eq!(visible.cursor_shape, TerminalCursorShape::Block);
    }

    #[test]
    fn wide_glyph_spacers_keep_the_glyph_background() {
        let size = TerminalSize {
            cols: 8,
            rows: 2,
            cell_width: 10,
            cell_height: 20,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        parser.advance(&mut term, "\x1b[48;2;1;2;3m中\x1b[m".as_bytes());

        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let cells = &snapshot.lines[0].cells;

        assert_eq!(
            (cells[0].ch, cells[0].wide, cells[0].bg),
            ('中', true, TerminalColor::rgb(1, 2, 3))
        );
        assert_eq!(
            (cells[1].ch, cells[1].wide, cells[1].bg),
            (' ', false, TerminalColor::rgb(1, 2, 3))
        );
        assert_eq!(cells[2].bg, TerminalPalette::default().background);
    }

    #[test]
    fn vim_startup_clears_previous_shell_content_from_the_alternate_screen() {
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 10,
            cell_height: 20,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let graphics = TerminalGraphicsState::default();

        // Vim enters the alternate screen and clears it after the shell has already
        // painted a prompt. No prompt glyph may survive in the first snapshot row.
        parser.advance(
            &mut term,
            b"\x1b[48;2;0;0;0m\x1b[38;2;255;255;255mshell-prompt-content\x1b[m",
        );
        parser.advance(
            &mut term,
            b"\x1b[?1049h\x1b[>4;2m\x1b[?1h\x1b=\x1b[?2004h\x1b[?1004h\x1b[1;24r\x1b[m\x1b[H\x1b[2J\x1b[?25l\x1b[24;1H\"oxideterm-vim-test.txt\" [New]\x1b[1;1H\x1b[?25h",
        );

        let snapshot = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
        assert!(
            snapshot.lines[0].cells.iter().all(|cell| cell.ch == ' '),
            "Vim's alternate-screen clear retained shell glyphs in the first row"
        );
        assert!(
            snapshot.lines[0]
                .cells
                .iter()
                .all(|cell| cell.bg == TerminalPalette::default().background),
            "Vim's alternate-screen clear retained shell backgrounds in the first row"
        );
        assert_eq!(snapshot.cursor_row, 0);
        assert_eq!(snapshot.cursor_col, 0);
        assert_eq!(snapshot.cursor_shape, TerminalCursorShape::Block);
    }

    #[test]
    fn alternate_screen_resize_does_not_restore_primary_screen_backgrounds() {
        let initial_size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 10,
            cell_height: 20,
        };
        let resized = TerminalSize {
            cols: 96,
            rows: 30,
            ..initial_size
        };
        let mut term = Term::new(Config::default(), &initial_size, VoidListener);
        let mut parser = TerminalParser::new();
        let graphics = TerminalGraphicsState::default();

        // A delayed workspace layout resize can arrive just after a TUI enters the alternate
        // screen. Resizing that grid must not reintroduce cells from the primary shell screen.
        parser.advance(
            &mut term,
            b"\x1b[48;2;0;0;0m\x1b[38;2;255;255;255mshell-prompt-content\x1b[m",
        );
        parser.advance(&mut term, b"\x1b[?1049h\x1b[m\x1b[H\x1b[2J");
        term.resize(resized);

        let snapshot = snapshot_from_term(&term, resized, &graphics, &TerminalPalette::default());
        assert!(
            snapshot.lines[0]
                .cells
                .iter()
                .all(|cell| cell.ch == ' ' && cell.bg == TerminalPalette::default().background),
            "alternate-screen resize restored primary-screen prompt cells"
        );
    }

    #[test]
    fn vim_insert_redraw_preserves_text_and_final_cursor_position() {
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 10,
            cell_height: 20,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let graphics = TerminalGraphicsState::default();

        // Vim hides the cursor while clearing its status line, writes the edited row,
        // moves back onto the final character, and then restores the cursor.
        parser.advance(
            &mut term,
            b"\x1b[?25l\x1b[m\x1b[24;1H\x1b[1m-- INSERT --\x1b[m\x1b[24;13H\x1b[K\x1b[24;1H\x1b[K\x1b[1;1H846\x08\x1b[?25h",
        );

        let snapshot = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
        let first_row = &snapshot.lines[0];
        let text = first_row
            .cells
            .iter()
            .take(3)
            .map(|cell| cell.ch)
            .collect::<String>();
        assert_eq!(text, "846");
        assert_eq!(snapshot.cursor_row, 0);
        assert_eq!(snapshot.cursor_col, 2);
        assert_eq!(snapshot.cursor_shape, TerminalCursorShape::Block);
        assert_eq!(
            (0..first_row.cells.len())
                .filter(|&col| snapshot.cursor_at(0, col))
                .count(),
            1
        );
        assert!(snapshot.cursor_at(0, 2));
    }

    #[test]
    fn yazi_kgp_old_image_is_cleared_after_alt_screen_exit() {
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 10,
            cell_height: 20,
        };
        let term = std::cell::RefCell::new(Term::new(Config::default(), &size, VoidListener));
        let mut parser = TerminalParser::new();
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let mut graphics = TerminalGraphicsState::default();
        ingress.attach_grid(term.borrow_mut().graphics_events());
        let cursor = std::cell::Cell::new(graphics_cursor_from_term(&term.borrow(), size));
        let payload = "AAAA/////wAAAP8A";
        let sequence = format!(
            "\x1b[?1049h\x1b7\x1b[6;41H\x1b_Gq=2,a=T,z=-1,C=1,f=24,s=2,v=2,m=0;{payload}\x1b\\\x1b8\x1b[?1049l"
        );

        ingress.advance_ordered(
            sequence.as_bytes(),
            |segment| match segment {
                TerminalGraphicsSegment::Terminal(bytes) => {
                    let mut term = term.borrow_mut();
                    parser.advance(&mut *term, &bytes);
                    cursor.set(graphics_cursor_from_term(&term, size));
                }
                TerminalGraphicsSegment::Event(event) => {
                    graphics.handle_event(event);
                }
            },
            || cursor.get(),
        );

        let term = term.borrow();
        let snapshot = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
        assert!(!term.mode().contains(TermMode::ALT_SCREEN));
        assert!(snapshot.images.is_empty());
    }

    #[test]
    fn snapshot_preserves_soft_wrapped_visual_rows() {
        let size = TerminalSize {
            cols: 10,
            rows: 6,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        parser.advance(&mut term, b"012345678901234567890123456789X");

        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let row_text = |row: usize| -> String {
            snapshot.lines[row]
                .cells
                .iter()
                .map(|cell| cell.ch)
                .collect::<String>()
        };

        assert_eq!(row_text(0), "0123456789");
        assert_eq!(row_text(1), "0123456789");
        assert_eq!(row_text(2), "0123456789");
        assert_eq!(&row_text(3)[..1], "X");
        assert!(snapshot.lines[0].wrapped);
        assert!(snapshot.lines[1].wrapped);
        assert!(snapshot.lines[2].wrapped);
        assert!(!snapshot.lines[3].wrapped);
        assert!(snapshot.lines[0].active_input);
        assert!(snapshot.lines[1].active_input);
        assert!(snapshot.lines[2].active_input);
        assert!(snapshot.lines[3].active_input);
    }

    #[test]
    fn snapshot_with_display_offset_can_include_paint_overscan_rows() {
        let size = TerminalSize {
            cols: 12,
            rows: 3,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        parser.advance(
            &mut term,
            b"alpha\r\nbravo\r\ncharlie\r\ndelta\r\necho\r\nfoxtrot",
        );

        let snapshot = snapshot_from_term_with_display_offset(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
            1,
            4,
            None,
        );

        assert_eq!(snapshot.display_offset, 1);
        assert_eq!(snapshot.rows, 3);
        assert_eq!(snapshot.lines.len(), 4);
        assert_eq!(snapshot.lines[0].absolute_line, -1);
        assert_eq!(snapshot.lines[3].absolute_line, 2);
        assert_eq!(snapshot.lines[3].text().trim_end(), "foxtrot");
    }

    #[test]
    fn shell_integration_osc633_creates_and_closes_command_mark() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]633;A\x07$ \x1b]633;B\x07echo hi\r\n\x1b]633;E;echo\\x20hi\x07\x1b]633;C\x07hi\r\n\x1b]633;D;0\x07",
            |event| events.push(event),
        );

        let marks = integration.command_marks();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].command.as_deref(), Some("echo hi"));
        assert!(marks[0].is_closed);
        assert_eq!(
            marks[0].closed_by,
            Some(TerminalCommandMarkClosedBy::ShellIntegration)
        );
        assert_eq!(marks[0].exit_code, Some(0));
        assert!(matches!(
            integration.status().state,
            ShellIntegrationLifecycleState::Closed
        ));
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Created(_))
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(_))
        )));
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let visible_text = snapshot
            .lines
            .iter()
            .map(|row| row.text())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!visible_text.contains("633;"));
        assert!(!visible_text.contains("echo\\x20hi"));
    }

    #[test]
    fn shell_integration_keeps_native_boundaries_when_injected_hooks_also_emit() {
        for protocol in ["133", "633"] {
            let size = TerminalSize {
                cols: 80,
                rows: 8,
                cell_width: 8,
                cell_height: 17,
            };
            let (listener, events) = local_event_channel();
            let mut term = Term::new(Config::default(), &size, listener);
            let mut parser = TerminalParser::new();
            let mut integration = crate::shell_integration::TerminalShellIntegration::default();
            let bytes = format!(
                "\x1b]133;A;aid=oxideterm\x07\
                 \x1b]{protocol};A\x07$ \x1b]{protocol};B\x07\
                 \x1b]133;B;aid=oxideterm\x07echo hi\r\n\
                 \x1b]133;C;aid=oxideterm\x07\
                 \x1b]{protocol};C\x07hi\r\n\
                 \x1b]133;D;9;aid=oxideterm\x07\
                 \x1b]{protocol};D;0\x07"
            );
            for byte in bytes.as_bytes().chunks(1) {
                integration.advance(&mut parser, &mut term, byte, |_| {});
            }
            let activity = events.rx.try_iter().find_map(|event| match event {
                AlacEvent::Activity(signals) => Some(signals.take_snapshot()),
                _ => None,
            });
            assert!(
                activity.is_none(),
                "ordinary shell integration must not publish activity badges ({protocol})"
            );
            let marks = integration.command_marks();
            assert_eq!(marks.len(), 1, "{protocol}");
            assert_eq!(marks[0].command.as_deref(), Some("echo hi"), "{protocol}");
            assert_eq!(marks[0].exit_code, Some(0), "{protocol}");
            assert_eq!(
                marks[0].output_start,
                Some(crate::TerminalCommandPosition { line: 1, column: 0 }),
                "{protocol}"
            );
            assert_eq!(
                marks[0].output_end,
                Some(crate::TerminalCommandPosition { line: 2, column: 0 }),
                "{protocol}"
            );
        }
    }

    #[test]
    fn shell_integration_secondary_prompt_and_redraw_preserve_output_boundaries() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]133;A\x07$ \x1b]133;B\x07echo \\\r\n\
              \x1b]133;A;k=s\x07> \x1b]133;B\x07hi\r\n\
              \x1b]133;C;cmdline_url=echo%20hi\x07hi\r\n\
              \x1b7\x1b[1;1H\x1b]133;A\x07$ \x1b]133;B\x07\x1b8\
              \x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;D;9\x07",
            |_| {},
        );
        let marks = integration.command_marks();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].command.as_deref(), Some("echo hi"));
        assert_eq!(marks[0].command_line, 0);
        assert_eq!(marks[0].exit_code, Some(0));
        assert_eq!(
            marks[0].output_start,
            Some(crate::TerminalCommandPosition { line: 2, column: 0 })
        );
        assert_eq!(
            marks[0].output_end,
            Some(crate::TerminalCommandPosition { line: 3, column: 0 })
        );
        assert_eq!(
            marks[0].output_confidence,
            crate::TerminalCommandMarkConfidence::High
        );
        // A theme replaced the prompt function while executing. The next line
        // editor entry can recover B, but cannot invent the missing D.
        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]133;A;aid=oxideterm\x07$ \x1b]133;B;aid=oxideterm\x07theme\r\n\
              \x1b]133;C;aid=oxideterm\x07NEW> \x1b]133;B;aid=oxideterm\x07echo ok\r\n\
              \x1b]133;C;aid=oxideterm\x07ok\r\n\x1b]133;D;0;aid=oxideterm\x07",
            |_| {},
        );
        let marks = integration.command_marks();
        assert_eq!(marks.len(), 3);
        assert_eq!(marks[1].command.as_deref(), Some("theme"));
        assert!(!marks[1].can_copy_output());
        assert!(marks[2].can_copy_output());
        assert_eq!(marks[1].exit_code, None);
        assert_eq!(
            marks[1].output_confidence,
            crate::TerminalCommandMarkConfidence::Unknown
        );
        assert_eq!(marks[2].command.as_deref(), Some("echo ok"));
        assert_eq!(marks[2].exit_code, Some(0));
        assert_eq!(
            marks[2].output_confidence,
            crate::TerminalCommandMarkConfidence::High
        );
    }

    #[test]
    fn shell_command_ranges_follow_history_eviction_including_chunked_output() {
        for chunk_size in [1, 4096] {
            let size = TerminalSize {
                cols: 80,
                rows: 4,
                cell_width: 8,
                cell_height: 17,
            };
            let config = Config {
                scrolling_history: 3,
                ..Config::default()
            };
            let mut term = Term::new(config, &size, VoidListener);
            let mut parser = TerminalParser::new();
            let mut integration = crate::shell_integration::TerminalShellIntegration::default();
            let mut projected = Vec::<TerminalCommandMark>::new();
            let bytes = b"\x1b]133;A\x07$ old\r\n\x1b]133;C;cmdline_url=old\x07old\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ls\r\n\x1b]133;C;cmdline_url=ls\x07a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh\r\ni\r\n";
            for chunk in bytes.chunks(chunk_size) {
                integration.advance(&mut parser, &mut term, chunk, |event| {
                    if let TerminalEvent::CommandMark(event) = event {
                        match event {
                            TerminalCommandMarkEvent::Bookmark(mark)
                            | TerminalCommandMarkEvent::Created(mark) => projected.push(mark),
                            TerminalCommandMarkEvent::Closed(mark) => {
                                let existing = projected
                                    .iter_mut()
                                    .find(|existing| existing.command_id == mark.command_id)
                                    .unwrap();
                                *existing = mark;
                            }
                            TerminalCommandMarkEvent::HistoryTrimmed { lines } => {
                                projected.retain_mut(|mark| mark.trim_history(lines))
                            }
                            TerminalCommandMarkEvent::Reset
                            | TerminalCommandMarkEvent::HostCleared { .. } => projected.clear(),
                            TerminalCommandMarkEvent::Reflowed { marks, .. } => projected = marks,
                        }
                    }
                });
            }
            let marks = integration.command_marks();
            assert_eq!(projected, marks);
            assert_eq!(marks.len(), 1);
            assert_eq!(marks[0].command.as_deref(), Some("ls"));
            assert!(marks[0].command_line_clipped);
            assert_eq!(marks[0].output_start_line(), 0);
            assert!(!marks[0].is_closed);

            integration.advance(
                &mut parser,
                &mut term,
                b"\x1b[?1049h1\r\n2\r\n3\r\n4\r\n5\r\n\x1b[?1049l",
                |_| {},
            );
            assert_eq!(integration.command_marks(), marks);
            integration.advance(&mut parser, &mut term, b"\x1b]133;D;0\x07", |_| {});
            let closed = integration.command_marks();
            assert!(closed[0].is_closed);
            assert_eq!(closed[0].exit_code, Some(0));
            assert_eq!(closed[0].end_line, Some(5));
        }
    }

    #[test]
    fn shell_integration_osc133_clear_saved_history_resets_command_mark_coordinates() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]133;A;click_events=1\x07$ ls\r\n\x1b]133;C;cmdline_url=ls\x07file\r\n\x1b]133;D;0\x07",
            |event| events.push(event),
        );
        // U+725B ends in 0x9B, not a standalone CSI introducer.
        let before = integration.command_marks();
        integration.advance(&mut parser, &mut term, "牛3J".as_bytes(), |event| {
            events.push(event)
        });
        assert_eq!(integration.command_marks(), before);
        assert!(!events.iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reset)
        )));
        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]133;A;click_events=1\x07$ clear\r\n\x1b]133;C;cmdline_url=clear\x07\x1b[H\x1b[2J\x1b[3",
            |event| events.push(event),
        );
        integration.advance(
            &mut parser,
            &mut term,
            b"J\x1b]133;D;0\x07\x1b]133;A\x07$ ",
            |event| events.push(event),
        );

        assert!(integration.command_marks().is_empty());
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(mark))
                if mark.closed_by == Some(TerminalCommandMarkClosedBy::TerminalReset)
                    && mark.command.as_deref() == Some("clear")
                    && mark.stale
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reset)
        )));

        integration.advance(
            &mut parser,
            &mut term,
            b"pwd\r\n\x1b]133;C;cmdline_url=pwd\x07/tmp\r\n\x1b]133;D;0\x07",
            |event| events.push(event),
        );
        let marks = integration.command_marks();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].command.as_deref(), Some("pwd"));
        assert!(marks[0].is_closed);
    }

    #[test]
    fn shell_integration_osc633_clear_saved_history_uses_shared_reset_path() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]633;A\x07PS> \x1b]633;B\x07Clear-Host\r\n\x1b]633;E;Clear-Host\x07\x1b]633;C\x07\x1b[2J\x1b[3J",
            |event| events.push(event),
        );

        assert!(integration.command_marks().is_empty());
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reset)
        )));
    }

    #[test]
    fn osc_prompt_fragments_quoted_commands_and_bookmarks_do_not_forge_execution() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();
        let data =
            b"\x1b]133;N\x07$ \x1b]133;B\x07echo ok\x1b]133;P;k=r\x07RIGHT\x1b]133;B\x07\r\n\
            \x1b]133;C\x07ok\r\n\x1b]133;D;0\x07\x1b]1337;SetMark\x07\
            \x1b]133;P;k=i\x07$ \x1b]133;B\x07ignored\r\n\x1b]133;C;cmdline=echo\\ hello\x1b\\\
            \x1b]133;D;7\x07\x1b]1337;SetUserVar=build=Y2k=\x07";
        for byte in data.chunks(1) {
            integration.advance(&mut parser, &mut term, byte, |e| events.push(e));
        }
        let commands = events
            .iter()
            .filter_map(|event| match event {
                TerminalEvent::CommandMark(crate::TerminalCommandMarkEvent::Closed(mark)) => {
                    Some((mark.command.as_deref(), mark.exit_code))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            commands,
            [(Some("echo ok"), Some(0)), (Some("echo hello"), Some(7))]
        );
        assert!(events.iter().any(|e| matches!(e, TerminalEvent::CommandMark(
            crate::TerminalCommandMarkEvent::Bookmark(mark)) if mark.command.is_none() && mark.start_line == 2)));
        assert!(events.iter().any(|e| matches!(e, TerminalEvent::ShellProperty(k,v) if k=="user.build" && v.as_str()=="ci")));
    }

    #[test]
    fn shell_integration_cwd_protocols_emit_metadata_without_visible_payloads() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let cases = [
            (
                "Kitty literal directory",
                "\x1b]7;kitty-shell-cwd://box/tmp/100% ready\x1b\\",
                "/tmp/100% ready",
                Some("box"),
            ),
            (
                "Windows Terminal",
                "\x1b]9;9;\"C:\\Users\\A;B\"\x07",
                "C:\\Users\\A;B",
                None,
            ),
            (
                "VS Code escaped directory",
                "\x1b]633;P;Cwd=C:\\\\A\\x3bB\x07",
                "C:\\A;B",
                None,
            ),
            (
                "iTerm host and cwd",
                "\x1b]1337;RemoteHost=dev@box\x07\x1b]1337;CurrentDir=/tmp\x07",
                "/tmp",
                Some("box"),
            ),
            (
                "OSC 7 URI",
                "\x1b]7;file://build-host/home/dev/Oxide%20Term\x07",
                "/home/dev/Oxide Term",
                Some("build-host"),
            ),
            (
                "private metadata version",
                "\x1b]7719;v=1;cwd=%2fwrong;host=%62%61%64\x07\x1b]7719;v=2;cwd=%2fhome%2fdev%2fAstrBot;host=%62%75%69%6c%64\x07",
                "/home/dev/AstrBot",
                Some("build"),
            ),
            (
                "private Windows path",
                "\x1b]7719;v=2;cwd=C%3a%5cUsers%5calice;host=desktop\x07",
                "C:\\Users\\alice",
                Some("desktop"),
            ),
            (
                "OSC 7 raw path",
                "\x1b]7;/tmp/Oxide%20Term\x07",
                "/tmp/Oxide Term",
                None,
            ),
            (
                "OSC 633 property",
                "\x1b]633;P;Cwd=/work/Oxide%20Term\x07",
                "/work/Oxide Term",
                None,
            ),
            (
                "OSC 1337 directory",
                "\x1b]1337;CurrentDir=/srv/Oxide%20Term\x07",
                "/srv/Oxide Term",
                None,
            ),
        ];
        for (scenario, payload, expected_cwd, expected_host) in cases {
            let mut term = Term::new(Config::default(), &size, VoidListener);
            let mut parser = TerminalParser::new();
            let mut integration = crate::shell_integration::TerminalShellIntegration::default();
            let mut events = Vec::new();
            integration.advance(
                &mut parser,
                &mut term,
                format!("{payload}$ ").as_bytes(),
                |event| events.push(event),
            );

            let cwd_events = events
                .iter()
                .filter_map(|event| match event {
                    TerminalEvent::CwdChanged { cwd, host } => {
                        Some((cwd.as_str(), host.as_deref()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(cwd_events, [(expected_cwd, expected_host)], "{scenario}");
            assert!(integration.command_marks().is_empty(), "{scenario}");
            let snapshot = snapshot_from_term(
                &term,
                size,
                &TerminalGraphicsState::default(),
                &TerminalPalette::default(),
            );
            let visible_text = snapshot
                .lines
                .iter()
                .map(|row| row.text())
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(visible_text.trim(), "$", "{scenario}");
        }
    }

    #[test]
    fn shell_integration_private_editor_messages_route_without_field_order_assumptions() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]7719;app=vim;selection=char;kind=editor-state;active=1;caps=mouse,clipboard,edit;mode=visual;v=3\x07\x1b]7719;data=%E4%BD%A0%E5%A5%BD;op=copy;app=vim;kind=editor-clipboard;v=3\x07$ ",
            |event| events.push(event),
        );

        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::EditorIntegration(editor)
                if editor.application == TerminalEditorApplication::Vim
                    && editor.mode == TerminalEditorMode::Visual
                    && editor.selection == TerminalEditorSelection::Character
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::EditorClipboard(clipboard)
                if clipboard.application == TerminalEditorApplication::Vim
                    && clipboard.operation == TerminalEditorClipboardOperation::Copy
                    && clipboard.text.as_str() == "你好"
        )));
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let visible_text = snapshot
            .lines
            .iter()
            .map(|row| row.text())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!visible_text.contains("7719;"));
        assert!(visible_text.contains("$"));
    }

    #[test]
    fn shell_integration_private_editor_messages_ignore_unsupported_versions() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]7719;kind=editor-state;v=4;app=vim;mode=normal;selection=none;caps=mouse;active=1\x07$ ",
            |event| events.push(event),
        );

        assert!(
            !events
                .iter()
                .any(|event| matches!(event, TerminalEvent::EditorIntegration(_)))
        );
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let visible_text = snapshot
            .lines
            .iter()
            .map(|row| row.text())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!visible_text.contains("7719;"));
        assert!(visible_text.contains("$"));
    }

    #[test]
    fn shell_integration_retains_editor_clipboard_payloads_beyond_legacy_osc_limit() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();
        let expected_text = "x".repeat(20 * 1024);
        let encoded_text = "%78".repeat(expected_text.len());
        let payload = format!(
            "\u{1b}]7719;v=3;kind=editor-clipboard;app=vim;op=copy;data={encoded_text}\u{7}"
        );

        integration.advance(&mut parser, &mut term, payload.as_bytes(), |event| {
            events.push(event)
        });

        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::EditorClipboard(clipboard)
                if clipboard.text.as_str() == expected_text
        )));
    }

    #[test]
    fn shell_integration_scanner_waits_for_split_osc_terminator() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]633;A\x07$ \x1b]633;B\x07",
            |event| events.push(event),
        );
        integration.advance(&mut parser, &mut term, b"\x1b]633;E;pwd", |event| {
            events.push(event)
        });
        assert!(integration.command_marks().is_empty());
        integration.advance(
            &mut parser,
            &mut term,
            b"\x07\x1b]633;C\x07/home\r\n",
            |event| events.push(event),
        );

        let marks = integration.command_marks();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].command.as_deref(), Some("pwd"));
        assert!(!marks[0].is_closed);
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let visible_text = snapshot
            .lines
            .iter()
            .map(|row| row.text())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!visible_text.contains("633;"));
        assert!(!visible_text.contains("pwd\x07"));
    }

    #[test]
    fn shell_integration_scanner_handles_split_osc_introducer_and_st() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(&mut parser, &mut term, b"\x1b", |event| events.push(event));
        integration.advance(
            &mut parser,
            &mut term,
            b"]7;file://build-host/home/dev\x1b",
            |event| events.push(event),
        );
        integration.advance(&mut parser, &mut term, b"\\$ ", |event| events.push(event));

        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CwdChanged {
                cwd,
                host: Some(host),
            } if cwd == "/home/dev" && host == "build-host"
        )));
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let visible_text = snapshot
            .lines
            .iter()
            .map(|row| row.text())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(visible_text.contains("$"));
        assert!(!visible_text.contains("file://"));
    }

    #[test]
    fn terminal_recording_bytes_exclude_private_osc_across_chunks() {
        for terminator in ["\x07", "\x1b\\"] {
            let input = format!(
                "before\x1b]7719;v=3;kind=editor-clipboard;app=vim;op=copy;data=%73%65%63%72%65%74{terminator}\
                \x1b]1337;SetUserVar=test=YWJj{terminator}\x1b]633;E;echo;nonce{terminator}\
                \x1b]633;P;Prompt=test{terminator}\x1b]133;C;cmdline=echo{terminator}after\x1b]0;title\x07"
            );
            for split in 0..=input.len() {
                let size = TerminalSize {
                    cols: 80,
                    rows: 8,
                    cell_width: 8,
                    cell_height: 17,
                };
                let mut term = Term::new(Config::default(), &size, VoidListener);
                let mut parser = TerminalParser::new();
                let mut integration = crate::shell_integration::TerminalShellIntegration::default();
                let mut events = Vec::new();
                let mut recorded = Vec::new();
                for chunk in [&input.as_bytes()[..split], &input.as_bytes()[split..]] {
                    let (_, bytes) = integration.advance_with_recording(
                        &mut parser,
                        &mut term,
                        ShellInput::new(chunk, std::str::from_utf8(chunk).ok(), None),
                        |event| events.push(event),
                    );
                    recorded.extend(bytes);
                }
                assert_eq!(recorded, b"beforeafter\x1b]0;title\x07", "split {split}");
                // Exercise the framed path too: graphics can lend a complete
                // OSC or assemble a split one with its original terminator.
                let mut engine = TerminalEngine::new(GraphicsOptions::default());
                let mut shell = crate::shell_integration::TerminalShellIntegration::default();
                let mut framed = Vec::new();
                let mut routed = 0;
                let mut screen = Term::new(Config::default(), &size, VoidListener);
                for part in [&input.as_bytes()[..split], &input.as_bytes()[split..]] {
                    engine.dispatch(
                        &mut screen,
                        size,
                        Input::Bytes(part),
                        GraphicsTarget::Deferred(&mut Vec::new()),
                        |segment| {
                            let Dispatch::Text {
                                parser,
                                term,
                                bytes,
                                proof,
                            } = segment
                            else {
                                panic!("OSC routing produced a graphics reply");
                            };
                            let (_, wire) = shell.advance_with_recording(
                                parser,
                                term,
                                ShellInput::new(bytes, None, proof),
                                |event| {
                                    if matches!(event, TerminalEvent::EditorClipboard(_)) {
                                        routed += 1;
                                    }
                                },
                            );
                            framed.extend(wire);
                        },
                    );
                }
                assert_eq!(
                    framed, b"beforeafter\x1b]0;title\x07",
                    "framed split {split}"
                );
                assert_eq!(routed, 1, "framed split {split}");
                assert_eq!(
                    events
                        .iter()
                        .filter(|event| matches!(event, TerminalEvent::EditorClipboard(_)))
                        .count(),
                    1,
                    "split {split}"
                );
            }
        }
    }

    #[test]
    fn osc_capture_preserves_link_payload_and_recording_at_every_split() {
        let input = b"\x1b]77190;not-private\x07\x1b]8;id=build;https://ex\0ample.com/log?a=1;b=2\x1b\\AB\x1b]8;;\x07C";
        for split in 0..=input.len() {
            let size = TerminalSize {
                cols: 80,
                rows: 2,
                cell_width: 8,
                cell_height: 17,
            };
            let mut term = Term::new(Config::default(), &size, VoidListener);
            let mut parser = TerminalParser::new();
            let mut integration = crate::shell_integration::TerminalShellIntegration::default();
            let mut recorded = Vec::new();
            for chunk in [&input[..split], &input[split..]] {
                let (_, bytes) = integration.advance_with_recording(
                    &mut parser,
                    &mut term,
                    ShellInput::new(chunk, None, None),
                    |_| {},
                );
                recorded.extend(bytes);
            }
            assert_eq!(recorded, input, "split {split}");
            let snapshot = snapshot_from_term(
                &term,
                size,
                &TerminalGraphicsState::default(),
                &TerminalPalette::default(),
            );
            assert_eq!(snapshot.lines[0].text().trim_end(), "ABC", "split {split}");
            assert_eq!(
                snapshot.lines[0].cells[..3]
                    .iter()
                    .map(TerminalCell::hyperlink)
                    .collect::<Vec<_>>(),
                vec![
                    Some("https://example.com/log?a=1;b=2"),
                    Some("https://example.com/log?a=1;b=2"),
                    None
                ],
                "split {split}"
            );
        }
    }

    #[test]
    fn terminal_recording_discards_oversized_private_osc_until_terminator() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut oversized = b"\x1b]7719;v=3;kind=editor-clipboard;app=vim;op=copy;data=".to_vec();
        oversized.extend(std::iter::repeat_n(
            b'A',
            oxideterm_terminal_engine::EDITOR_PROTOCOL_PAYLOAD_LIMIT + 128,
        ));

        let (_, first) = integration.advance_with_recording(
            &mut parser,
            &mut term,
            ShellInput::new(&oversized, None, None),
            |_| {},
        );
        let (_, second) = integration.advance_with_recording(
            &mut parser,
            &mut term,
            ShellInput::new(b"sensitive-tail\x07after", None, None),
            |_| {},
        );

        assert!(first.is_empty());
        assert_eq!(second, b"after");

        // A non-private frame hands off to ANSI instead. The first byte of
        // ST still belongs to the recording when it ends that same read.
        let mut ordinary = b"\x1b]999;".to_vec();
        ordinary.resize(
            oxideterm_terminal_engine::EDITOR_PROTOCOL_PAYLOAD_LIMIT + 128,
            b'x',
        );
        ordinary.push(0x1b);
        let mut wire = Vec::new();
        for chunk in [&ordinary[..], b"\\visible"] {
            let (_, bytes) = integration.advance_with_recording(
                &mut parser,
                &mut term,
                ShellInput::new(chunk, None, None),
                |_| {},
            );
            wire.extend(bytes);
        }
        ordinary.extend_from_slice(b"\\visible");
        assert!(wire == ordinary, "lost bytes during OSC handoff");
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        assert_eq!(snapshot.lines[0].text().trim_end(), "aftervisible");
    }

    #[test]
    fn shell_integration_scanner_preserves_utf8_prompt_glyphs() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();

        let (_, recorded) = integration.advance_with_recording(
            &mut parser,
            &mut term,
            ShellInput::new("❯ typed input".as_bytes(), Some("❯ typed input"), None),
            |_| {},
        );

        assert_eq!(recorded, "❯ typed input".as_bytes());
        let snapshot = snapshot_from_term(
            &term,
            size,
            &TerminalGraphicsState::default(),
            &TerminalPalette::default(),
        );
        let visible_text = snapshot
            .lines
            .iter()
            .map(|row| row.text())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(visible_text.contains("❯ typed input"));
    }

    #[test]
    fn shell_integration_osc7_normalizes_windows_uri_and_rejects_invalid_context() {
        let size = TerminalSize {
            cols: 80,
            rows: 8,
            cell_width: 8,
            cell_height: 17,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        let mut events = Vec::new();

        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]7;file://desktop/C:/Users/alice\x07",
            |event| events.push(event),
        );
        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]7;file://bad%0Ahost/home/alice\x07",
            |event| events.push(event),
        );

        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, TerminalEvent::CwdChanged { .. }))
                .count(),
            1
        );
        assert!(events.iter().any(|event| matches!(
            event,
            TerminalEvent::CwdChanged {
                cwd,
                host: Some(host),
            } if cwd == "C:/Users/alice" && host == "desktop"
        )));
    }
}
