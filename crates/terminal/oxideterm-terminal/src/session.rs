use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, unbounded};
use oxideterm_modem_transfer::{ModemConsumer, ModemConsumerEvent, ModemTransfer};
use oxideterm_ssh::{
    ConnectionConsumer, ManagedKeyResolver, SshConfig, SshConnectionHandle, SshConnectionRegistry,
    SshOutputChunk, SshPromptHandler, SshPtyHandle, SshTransportClient, SshTransportCommand,
    X11ForwardPolicy,
};
use oxideterm_terminal_encoding::{
    EncodingMismatchDetector, TerminalEncoding, TerminalInputEncoder, TerminalOutputDecoder,
};
use oxideterm_terminal_engine::sync::FairMutex;
use oxideterm_terminal_engine::{Dispatch, GraphicsTarget, Input, TerminalEngine};
use oxideterm_terminal_engine::{
    event::{Event as AlacEvent, EventListener},
    grid::{Dimensions, Scroll},
    index::Line,
    screen::{Config, Term},
};
use oxideterm_terminal_graphics::{GraphicsOptions, KittyFileTransmissionControl};
use oxideterm_trzsz::{TrzszConsumer, TrzszConsumerEvent, TrzszTransfer, TrzszTransferPolicy};
use tokio::sync::mpsc::error::TryRecvError;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Runtime,
};

pub use crate::backpressure::{TerminalDrainBudget, TerminalDrainReport, TerminalMagicKind};
use crate::{
    GridTextExtractRequest, GridTextExtractResult, TerminalRetainedBounds,
    extract_grid_text_from_term, retained_grid_bounds_from_term,
};

use crate::{
    LocalEventListener, LocalEventReceiver, LocalPtyConfig, LocalPtySession, TermMode,
    TerminalActivityReceiver, TerminalCommandMark, TerminalCwdIntegrationLaunchState,
    TerminalEvent, TerminalGraphicsState, TerminalLifecycle, TerminalModemTransferRequest,
    TerminalPalette, TerminalProcessInfo, TerminalProcessProbe, TerminalSearchMatch, TerminalSize,
    TerminalSnapshot, append_grid_line_text, backpressure::MagicScanWindow, focus_report_sequence,
    incremental_snapshot_from_term, interactive_terminal_config, local_event_channel,
    privilege_prompt::TerminalPrivilegePromptStream, scroll_snapshot_from_term,
    search_matches_from_term, shell_integration::TerminalShellIntegration, snapshot_from_term,
    snapshot_from_term_with_display_offset,
};

const MAX_AI_TERMINAL_BUFFER_LINES: usize = 500;

// AI terminal tools mirror the Tauri registry getter: expose the most recent
// physical buffer rows, including scrollback, rather than only the viewport.
fn terminal_buffer_text_from_term<T: EventListener>(term: &Term<T>, max_cols: usize) -> String {
    let grid = term.grid();
    let top_line = -(term.total_lines().saturating_sub(term.screen_lines()) as i32);
    let bottom_line = term.screen_lines() as i32;
    let line_count = (bottom_line - top_line).max(0) as usize;
    let kept_lines = line_count.min(MAX_AI_TERMINAL_BUFFER_LINES);
    let start_line = bottom_line - kept_lines as i32;
    let mut lines = Vec::with_capacity(kept_lines);

    for line in start_line..bottom_line {
        let row = &grid[Line(line)];
        let mut text = String::new();
        let mut cell_map = Vec::new();
        append_grid_line_text(row.iter(), line, max_cols, &mut text, &mut cell_map);
        lines.push(text.trim_end().to_string());
    }

    lines.join("\n")
}

fn command_output_text_from_term<T: EventListener>(
    term: &Term<T>,
    mark: &TerminalCommandMark,
) -> String {
    command_output_from_grid(term, mark, None).unwrap_or_default()
}

fn command_output_from_grid<T: EventListener>(
    term: &Term<T>,
    mark: &TerminalCommandMark,
    prefix: Option<&str>,
) -> Option<String> {
    use crate::TerminalCommandPosition as Position;
    if mark.stale
        || !mark.can_copy_output()
        || mark.is_bookmark()
        || term
            .mode()
            .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        || !std::ptr::eq(term.grid(), term.primary_grid())
    {
        return None;
    }
    let (start, end) = if let Some(start) = mark.output_start {
        let end = if mark.is_closed {
            mark.output_end?
        } else {
            crate::shell_integration::cursor_position(term)
        };
        (start, end)
    } else {
        if mark.detection_source == crate::TerminalCommandMarkDetectionSource::ShellIntegration {
            return None;
        }
        let end = mark.end_line.map_or_else(
            || crate::shell_integration::provisional_output_end(term, mark),
            |line| line.saturating_add(1),
        );
        (
            Position {
                line: mark.output_start_line(),
                column: 0,
            },
            Position {
                line: end,
                column: 0,
            },
        )
    };
    if end < start
        || end.line > term.total_lines()
        || end.column > term.columns()
        || mark
            .grid
            .as_ref()
            .is_some_and(|grid| grid.expired() || !grid.covers(term, end))
    {
        return None;
    }
    Some(crate::shell_integration::text_between_positions(
        term, start, end, prefix,
    ))
}

pub(crate) use oxideterm_terminal_emulator::clear_terminal_buffer;

fn apply_terminal_output_processor<'a>(
    processor: &Option<TerminalOutputProcessor>,
    bytes: &'a [u8],
) -> std::borrow::Cow<'a, [u8]> {
    let Some(processor) = processor else {
        return std::borrow::Cow::Borrowed(bytes);
    };
    std::borrow::Cow::Owned(processor(bytes))
}

// Session backends are kept in this module scope so the TerminalSession
// facade, local PTY adapter, and SSH PTY owner keep their existing API and
// private access while avoiding another thousand-line implementation file.
include!("session/types.rs");
mod folding;
pub use folding::FoldAccess;
include!("session/line_endings.rs");
include!("session/facade.rs");
include!("session/playback.rs");
include!("session/local_backend.rs");
include!("session/ssh_config.rs");
mod display;
use display::SessionDisplay;
mod ssh_parser;
use ssh_parser::SshParser;
include!("session/ssh_pty.rs");
mod ssh_worker;
pub use ssh_worker::SshPtySession;
pub(crate) use ssh_worker::event_bytes;
mod transport_input;
use transport_input::{InputBudget, TransportInput};
include!("session/telnet.rs");
include!("session/mosh.rs");
include!("session/et.rs");
include!("session/in_process.rs");
include!("session/raw_stream.rs");
include!("session/serial.rs");
include!("session/ble.rs");
include!("session/docker_exec.rs");

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use oxideterm_terminal_engine::{
        TerminalParser,
        event::{Event as AlacEvent, VoidListener},
        index::{Column, Line, Point},
    };

    use super::*;

    #[test]
    fn interaction_version_tracks_unechoed_input_and_screen_switches_but_not_log_output() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut terminal = TerminalSession::telnet_with_graphics_and_encoding(
            TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                pre_connect_command: None,
                line_endings: Default::default(),
                term_type: None,
            },
            80,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            100,
        );
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let wait_for_text = |terminal: &mut TerminalSession, text: &str| {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                terminal.read_pending();
                if terminal.buffer_text().contains(text) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "missing terminal output {text:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let before = terminal.interaction_version().unwrap();
        peer.write_all(b"ordinary log output\r\n").unwrap();
        wait_for_text(&mut terminal, "ordinary log output");
        assert_eq!(terminal.interaction_version(), Some(before));

        let sends: [fn(&mut TerminalSession) -> Result<()>; 5] = [
            |s| s.write_input(b"a"),
            |s| s.write_protocol_bytes(b"b"),
            |s| s.write_text("c"),
            |s| s.paste_text("d"),
            |s| s.paste_line("e\r"),
        ];
        let mut previous_input = before.0;
        for (index, send) in sends.into_iter().enumerate() {
            send(&mut terminal).unwrap();
            let (input, grid, switches) = terminal.interaction_version().unwrap();
            assert!(
                input > previous_input,
                "input path {index} kept its old version"
            );
            assert_eq!((grid, switches), (before.1, before.2));
            previous_input = input;
        }
        let mut received = [0; 5];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(&received, b"abcde");

        peer.write_all(b"\x1b[?1049h\x1b[?1049lprimary restored")
            .unwrap();
        wait_for_text(&mut terminal, "primary restored");
        assert_eq!(
            terminal.interaction_version(),
            Some((previous_input, before.1, before.2 + 2))
        );
        terminal.shutdown();
    }

    #[tokio::test]
    async fn telnet_worker_uses_authenticated_proxy_and_keeps_telnet_negotiation() {
        use oxideterm_network_proxy::tcp::{
            UpstreamProxyAuth, UpstreamProxyConfig, UpstreamProxyProtocol,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = listener.local_addr().unwrap().port();
        let (commands, command_rx) = tokio::sync::mpsc::channel(4);
        let (_size_tx, sizes) = tokio::sync::watch::channel((80, 24));
        let budget = InputBudget::new(crate::activity::terminal_activity_channel().0);
        let (worker_tx, events) = crate::backpressure::byte_bounded_channel(1024);
        let network = Arc::new(tokio::sync::Notify::new());
        let worker = run_telnet_worker(
            TelnetSessionConfig {
                pre_connect_command: None,
                line_endings: Default::default(),
                term_type: None,
                host: "telnet.invalid".into(),
                port: 2323,
            },
            None,
            Some(UpstreamProxyConfig {
                protocol: UpstreamProxyProtocol::Socks5,
                host: "127.0.0.1".into(),
                port: proxy_port,
                auth: UpstreamProxyAuth::Password {
                    username: "u".into(),
                    password: "p".to_string().into(),
                },
                remote_dns: true,
                no_proxy: String::new(),
            }),
            TerminalEncoding::Utf8,
            TerminalResize::new(80, 24, 0, 0),
            command_rx,
            network.clone(),
            sizes,
            budget.clone(),
            tokio_util::sync::CancellationToken::new(),
            worker_tx,
        );
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; 4];
            stream.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 2, 0, 2]);
            stream.write_all(&[5, 2]).await.unwrap();
            let mut auth = [0; 5];
            stream.read_exact(&mut auth).await.unwrap();
            assert_eq!(auth, [1, 1, b'u', 1, b'p']);
            stream.write_all(&[1, 0]).await.unwrap();
            let mut request = [0; 21];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(&request[..5], &[5, 1, 0, 3, 14]);
            assert_eq!(&request[5..19], b"telnet.invalid");
            assert_eq!(&request[19..], &2323u16.to_be_bytes());
            stream
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 23])
                .await
                .unwrap();
            stream.write_all(&[255, 251, 1]).await.unwrap();
            let mut reply = [0; 3];
            stream.read_exact(&mut reply).await.unwrap();
            assert_eq!(reply, [255, 253, 1]);
            // A route change must not replay authentication or inject Telnet data.
            network.notify_one();
            tokio::task::yield_now().await;
            commands
                .send(TelnetCommand::Data(budget.copy(&[b'X', 255]).unwrap()))
                .await
                .unwrap();
            stream.read_exact(&mut reply).await.unwrap();
            assert_eq!(reply, [b'X', 255, 255]);
            stream.write_all(b"ready\r\n").await.unwrap();
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(worker, server);
        })
        .await
        .unwrap();
        let mut output = Vec::new();
        while let Ok(event) = events.try_recv() {
            match event.into_inner() {
                TelnetWorkerEvent::Output(bytes) => output.extend(bytes),
                TelnetWorkerEvent::Failed(error) => panic!("{error}"),
                _ => {}
            }
        }
        assert_eq!(output, b"ready\r\n");
    }

    #[test]
    fn interactive_terminal_config_emits_osc52_clipboard_queries() {
        let size = TerminalSize {
            cols: 12,
            rows: 3,
            cell_width: 8,
            cell_height: 17,
        };
        let (listener, event_rx) = local_event_channel();
        let mut term = Term::new(interactive_terminal_config(16), &size, listener);
        let mut parser = TerminalParser::new();

        parser.advance(&mut term, b"\x1b]52;c;?\x07");

        let AlacEvent::ClipboardLoad(_, formatter) = event_rx.try_recv().unwrap() else {
            panic!("expected OSC 52 clipboard query");
        };
        assert_eq!(formatter("clipboard"), "\x1b]52;c;Y2xpcGJvYXJk\x07");
        parser.advance(&mut term, b"\x1b]52;p;?\x1b\\");
        let AlacEvent::ClipboardLoad(crate::ClipboardType::Selection, formatter) =
            event_rx.try_recv().unwrap()
        else {
            panic!("primary selection must not be routed to the clipboard");
        };
        assert_eq!(formatter("ok"), "\x1b]52;p;b2s=\x1b\\");
        parser.advance(&mut term, b"\x1b]52;c;YQ==\x18");
        assert!(event_rx.try_recv().is_err(), "cancelled clipboard write");
        parser.advance(&mut term, b"\x1b]52;c;YQ==\x1b");
        assert!(event_rx.try_recv().is_err(), "missing final byte of ST");
        parser.advance(&mut term, b"\\");
        assert!(matches!(event_rx.try_recv(),
            Ok(AlacEvent::ClipboardStore(crate::ClipboardType::Clipboard, text)) if text == "a"
        ));
    }

    #[test]
    fn terminal_wakeup_events_are_coalesced_until_consumed() {
        let (listener, event_rx) = local_event_channel();

        listener.send_event(AlacEvent::Wakeup);
        listener.send_event(AlacEvent::Wakeup);
        listener.send_event(AlacEvent::Wakeup);

        assert!(matches!(event_rx.try_recv(), Ok(AlacEvent::Wakeup)));
        assert!(matches!(
            event_rx.try_recv(),
            Err(crossbeam_channel::TryRecvError::Empty)
        ));

        listener.send_event(AlacEvent::Wakeup);
        assert!(matches!(event_rx.try_recv(), Ok(AlacEvent::Wakeup)));
    }

    #[test]
    fn ai_terminal_buffer_text_includes_scrollback_rows() {
        let size = TerminalSize {
            cols: 12,
            rows: 3,
            cell_width: 8,
            cell_height: 17,
        };
        let mut config = Config::default();
        config.scrolling_history = 16;
        let mut term = Term::new(config, &size, VoidListener);
        let mut parser = TerminalParser::new();

        // More rows than the viewport proves AI tools receive buffer context,
        // not just the currently visible screen.
        for index in 0..6 {
            let line = format!("line-{index}\r\n");
            parser.advance(&mut term, line.as_bytes());
        }

        let buffer = terminal_buffer_text_from_term(&term, size.cols);

        assert!(buffer.lines().count() > size.rows);
        assert!(buffer.contains("line-0"));
    }

    #[test]
    fn clear_terminal_buffer_homes_cursor_for_followup_output() {
        for setup in [
            &b"\x1b[3;5Hbefore\x1b[4;1H"[..],
            &b"\x1b[2;4r\x1b[?6h\x1b[2;5Hbefore\x1b[3;1H"[..],
        ] {
            let mut term = clear_fixture_term();
            let mut parser = TerminalParser::new();
            parser.advance(&mut term, setup);

            clear_terminal_buffer(&mut term);

            assert_eq!(term.grid().cursor.point, Point::new(Line(0), Column(0)));
            parser.advance(&mut term, b"next");
            assert_eq!(screen_lines(&term), ["next", "", "", ""]);
        }
    }

    fn clear_fixture_term() -> Term<VoidListener> {
        let size = TerminalSize {
            cols: 12,
            rows: 4,
            cell_width: 8,
            cell_height: 17,
        };
        Term::new(Config::default(), &size, VoidListener)
    }

    fn screen_lines(term: &Term<VoidListener>) -> Vec<String> {
        (0..term.screen_lines() as i32)
            .map(|line| {
                let text: String = (0..term.columns())
                    .map(|column| term.grid()[Line(line)].cell(Column(column)).c)
                    .collect();
                text.trim_end().to_string()
            })
            .collect()
    }

    #[test]
    fn clear_terminal_buffer_keeps_the_prompt_line_and_its_cursor() {
        for origin_mode in [&b""[..], &b"\x1b[2;4r\x1b[?6h"[..]] {
            let mut term = clear_fixture_term();
            let mut parser = TerminalParser::new();
            parser.advance(&mut term, b"a\r\nb\r\nc\r\nd\r\ne\r\n");
            parser.advance(&mut term, origin_mode);
            parser.advance(&mut term, b"$ ls");

            clear_terminal_buffer(&mut term);

            assert_eq!(screen_lines(&term), ["$ ls", "", "", ""]);
            assert_eq!(term.grid().history_size(), 0);
            assert_eq!(
                term.mode().contains(TermMode::ORIGIN),
                !origin_mode.is_empty()
            );
            parser.advance(&mut term, b"x");
            assert_eq!(screen_lines(&term), ["$ lsx", "", "", ""]);
        }
    }

    #[test]
    fn clear_terminal_buffer_relocates_the_shell_mark_without_a_prompt_redraw() {
        for (prompt, resize) in [("$ ", false), ("long-prompt $ ", true)] {
            let mut term = clear_fixture_term();
            let mut parser = TerminalParser::new();
            let mut shell = TerminalShellIntegration::default();
            let before = format!(
                "\x1b]133;A\x07$ \x1b]133;B\x07ll\r\n\x1b]133;C\x07one\r\ntwo\r\n\
                 \x1b]133;D;0\x07\x1b]133;A\x07{prompt}\x1b]133;B\x07"
            );
            shell.advance(&mut parser, &mut term, before.as_bytes(), |_| {});
            clear_terminal_buffer(&mut term);
            if resize {
                term.resize(TerminalSize {
                    cols: 24,
                    rows: 4,
                    cell_width: 8,
                    cell_height: 17,
                });
            }

            // Zsh only emits C on submission. The command text comes from the retained B.
            shell.advance(
                &mut parser,
                &mut term,
                b"echo 1\r\n\x1b]133;C\x071\r\n\x1b]133;D;0\x07",
                |_| {},
            );
            let marks = shell.command_marks();
            let [mark] = marks.as_slice() else {
                panic!("only the post-clear command should remain");
            };
            assert_eq!(mark.copyable_command(), Some("echo 1"));
            assert_eq!(
                (mark.start_line, mark.command_line, mark.end_line),
                (0, 0, Some(1))
            );
            assert_eq!(command_output_text_from_term(&term, mark), "1");
        }
    }

    #[test]
    fn host_clear_preserves_shell_completion_across_resize_without_restoring_rows() {
        use crate::{ShellIntegrationEventKind, TerminalCommandMarkEvent};

        for protocol in ["133", "633"] {
            let mut term = clear_fixture_term();
            let mut parser = TerminalParser::new();
            let mut shell = TerminalShellIntegration::default();
            let execution =
                format!("\x1b]{protocol};A\x07$ \x1b]{protocol};B\x07run\r\n\x1b]{protocol};C\x07");
            shell.advance(&mut parser, &mut term, execution.as_bytes(), |_| {});
            let id = shell.command_marks().pop().unwrap().command_id;
            clear_terminal_buffer(&mut term);
            let mut events = Vec::new();
            shell.advance(&mut parser, &mut term, b"tail\r\n", |event| {
                events.push(event)
            });
            term.resize(TerminalSize {
                cols: 20,
                rows: 4,
                cell_width: 8,
                cell_height: 17,
            });
            let result = format!("\x1b]{protocol};D;7\x07\x1b]{protocol};D;0\x07");
            shell.advance(&mut parser, &mut term, result.as_bytes(), |event| {
                events.push(event)
            });
            assert!(matches!(
                events.as_slice(),
                [
                    TerminalEvent::CommandMark(TerminalCommandMarkEvent::HostCleared { count: 1, .. }),
                    TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reflowed { marks, .. }),
                    TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(mark)),
                    TerminalEvent::ShellIntegration(end),
                ] if marks.is_empty() && mark.command_id == id && mark.exit_code == Some(7)
                    && !mark.can_copy_output() && end.kind == ShellIntegrationEventKind::CommandEnd
                    && end.exit_code == Some(7)
            ));
            assert!(shell.command_marks().is_empty());
        }
    }

    #[test]
    fn clear_terminal_buffer_keeps_every_row_of_a_wrapped_prompt() {
        for (cursor_keys, expected_cursor) in [
            (&b""[..], Point::new(Line(1), Column(2))),
            (&b"\x1b[A"[..], Point::new(Line(0), Column(2))),
        ] {
            let mut term = clear_fixture_term();
            let mut parser = TerminalParser::new();
            parser.advance(&mut term, b"old\r\n0123456789abXY");
            parser.advance(&mut term, cursor_keys);

            clear_terminal_buffer(&mut term);

            assert_eq!(screen_lines(&term), ["0123456789ab", "XY", "", ""]);
            assert_eq!(term.grid().cursor.point, expected_cursor);
        }
    }

    #[test]
    fn clear_terminal_buffer_keeps_wrapped_input_from_history() {
        let expected_rows = [
            "$ 0123456789",
            "abcdefghijkl",
            "ABCDEFGHIJKL",
            "mnopqrstuvwx",
            "MNOPQRSTUVWX",
            "yz0123456789",
            "YZ0123456789",
            "row-seven---",
            "row-eight---",
            "tail",
        ];
        for (cursor_keys, expected_cursor) in [
            (&b""[..], Point::new(Line(3), Column(4))),
            (&b"\x1b[3A"[..], Point::new(Line(0), Column(4))),
        ] {
            let mut term = clear_fixture_term();
            let mut parser = TerminalParser::new();
            parser.advance(&mut term, b"old output\r\n");
            parser.advance(&mut term, expected_rows.join("").as_bytes());
            parser.advance(&mut term, cursor_keys);

            clear_terminal_buffer(&mut term);

            assert_eq!(
                terminal_buffer_text_from_term(&term, term.columns()),
                expected_rows.join("\n")
            );
            assert_eq!(term.grid().cursor.point, expected_cursor);
        }
    }

    #[test]
    fn clear_terminal_buffer_keeps_a_pending_wrap_at_the_last_column() {
        let mut term = clear_fixture_term();
        let mut parser = TerminalParser::new();
        parser.advance(&mut term, b"old\r\n0123456789ab");

        clear_terminal_buffer(&mut term);
        parser.advance(&mut term, b"Z");

        assert_eq!(screen_lines(&term), ["0123456789ab", "Z", "", ""]);
    }

    #[test]
    fn clear_terminal_buffer_empties_the_alternate_screen() {
        let mut term = clear_fixture_term();
        let mut parser = TerminalParser::new();
        parser.advance(&mut term, b"\x1b[?1049h\x1b[2;1Heditor");

        clear_terminal_buffer(&mut term);

        assert_eq!(screen_lines(&term), ["", "", "", ""]);
        assert_eq!(term.grid().cursor.point, Point::new(Line(0), Column(0)));
    }

    pub(super) fn ready_trigger_rules()
    -> Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>> {
        use oxideterm_terminal_triggers::{
            TERMINAL_TRIGGERS_SCHEMA_VERSION, TerminalTrigger, TerminalTriggerAction,
            TerminalTriggerDispatch, TerminalTriggerMatch, TerminalTriggerMatchMode,
            TerminalTriggerScope, TerminalTriggerTiming, TerminalTriggersSnapshot, compile_active,
        };

        let snapshot = TerminalTriggersSnapshot {
            version: TERMINAL_TRIGGERS_SCHEMA_VERSION,
            triggers: vec![TerminalTrigger {
                id: "ready".to_string(),
                name: "ready".to_string(),
                description: None,
                enabled: true,
                previous: None,
                matcher: TerminalTriggerMatch {
                    pattern: "READY".to_string(),
                    mode: TerminalTriggerMatchMode::Literal,
                    case_sensitive: true,
                    whole_word: false,
                },
                action: TerminalTriggerAction::SendText {
                    text: "continue".to_string(),
                    append_enter: true,
                },
                timing: TerminalTriggerTiming {
                    dispatch: TerminalTriggerDispatch::Immediate,
                    delay_ms: 0,
                    cooldown_ms: 100,
                },
                scope: TerminalTriggerScope::AllTerminals,
                created_at: 1,
                updated_at: 1,
            }],
            updated_at: 1,
        };
        compile_active(&snapshot, 7).unwrap()
    }

    fn ssh_with_ready_trigger() -> SshPtyCore {
        let rules = ready_trigger_rules();
        let mut session = SshPtyCore::new_disconnected_for_test(
            SshSessionConfig::new("127.0.0.1", 9, "nobody"),
            80,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            1000,
        );
        TerminalSessionBackend::set_trigger_rules(&mut session, rules);
        session
    }

    #[test]
    fn ssh_tmux_exit_restores_outer_focus_before_the_next_directory_report() {
        let exit = b"%exit\n\x1b\\\x1b]7;file://outer/new\x07";
        for chunk_size in [exit.len(), 1] {
            let (mut parser, _) = SshParser::new(
                &SshSessionConfig::new("localhost", 22, "fixture"),
                TerminalResize::new(80, 24, 8, 16),
                GraphicsOptions::default(),
                TerminalEncoding::Utf8,
                100,
            );
            parser.feed_transport_output(
                b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n%layout-change @1 80x24,0,0,1 80x24,0,0,1 *\n",
            );
            // Focus is still queued when the host clears the visible tmux pane.
            let cleared = parser.clear_buffer();
            parser.feed_transport_output(b"%output %1 next\n");
            assert!(parser.pending_events.iter().any(|event| matches!(
                event,
                TerminalEvent::TmuxShell(id, _, inner) if Some(*id) == cleared
                    && matches!(inner.as_ref(), TerminalEvent::CommandMark(crate::TerminalCommandMarkEvent::HostCleared { count: 1, .. }))
            )));
            for chunk in exit.chunks(chunk_size) {
                parser.feed_transport_output(chunk);
            }
            parser.pending_events.retain(|event| {
                matches!(
                    event,
                    TerminalEvent::TmuxFocus(_) | TerminalEvent::CwdChanged { .. }
                )
            });
            assert!(
                matches!(
                    parser.pending_events.as_slice(),
                    [
                        TerminalEvent::TmuxFocus(pane),
                        TerminalEvent::TmuxFocus(0),
                        TerminalEvent::CwdChanged { cwd, host },
                    ] if *pane != 0 && Some(*pane) == cleared && cwd == "/new" && host.as_deref() == Some("outer")
                ),
                "chunk size {chunk_size}"
            );
        }
    }

    #[test]
    fn ssh_restart_acknowledges_only_clears_from_the_new_transport() {
        let (mut parser, _) = SshParser::new(
            &SshSessionConfig::new("localhost", 22, "fixture"),
            TerminalResize::new(80, 24, 8, 16),
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            100,
        );
        assert_eq!(parser.clear_buffer(), Some(0));
        parser.feed_transport_output(b"old\r\n");
        parser.restart_transport(None);
        parser.pending_events.clear();
        parser.feed_transport_output(b"new\r\n");
        assert_eq!(parser.clear_buffer(), Some(0));
        parser.feed_transport_output(b"next\r\n");
        let counts: Vec<_> = parser
            .pending_events
            .iter()
            .filter_map(|event| match event {
                TerminalEvent::CommandMark(crate::TerminalCommandMarkEvent::HostCleared {
                    count,
                    ..
                }) => Some(*count),
                _ => None,
            })
            .collect();
        assert_eq!(counts, [1]);
    }

    #[test]
    fn ssh_trigger_matches_do_not_enable_full_output_events() {
        let mut session = ssh_with_ready_trigger();

        session
            .parser_state
            .feed_plain_transport_output_to_terminal(b"RE");
        session
            .parser_state
            .feed_plain_transport_output_to_terminal(b"ADY");
        let events = session.take_events();

        assert!(events.iter().any(|event| {
            matches!(event, TerminalEvent::TriggerMatched(matched) if matched.trigger_id() == "ready")
        }));
        assert!(
            events
                .iter()
                .all(|event| !matches!(event, TerminalEvent::Output(_)))
        );
    }

    #[test]
    fn ssh_committed_output_fans_out_once_and_keeps_private_frames_out() {
        let mut session = ssh_with_ready_trigger();
        session.set_output_capture(crate::OutputCapture {
            raw: true,
            printable: true,
            ..Default::default()
        });
        session.take_events();
        // A mixed private-mode CSI reaches ANSI sync even with graphics enabled.
        let wire = b"\x1b[?25;2026hRE\x1b[32mADY\x1b[m\r\nPass\x1b[1mword:";
        for chunk in [b"\x1b]771".as_slice(), b"9;READY Password:\x07", wire] {
            session
                .parser_state
                .feed_plain_transport_output_to_terminal(chunk);
        }
        let mut raw = Vec::new();
        for event in session.take_events() {
            match event {
                TerminalEvent::Output(bytes) => raw.extend(bytes),
                TerminalEvent::PrivilegePrompt(_)
                | TerminalEvent::TriggerMatched(_)
                | TerminalEvent::PrintableOutput(_) => panic!("uncommitted or private output"),
                _ => (),
            }
        }
        assert_eq!(raw, wire);
        assert!(session.parser_state.flush_synchronized(true));
        let mut visible = Vec::new();
        let mut matches = Vec::new();
        let mut prompts = Vec::new();
        let mut order = Vec::new();
        for event in session.take_events() {
            match event {
                TerminalEvent::PrintableOutput(bytes) => {
                    order.push("log");
                    visible.extend(bytes);
                }
                TerminalEvent::TriggerMatched(m) => {
                    order.push("trigger");
                    matches.push(m.capture("match").unwrap().to_owned())
                }
                TerminalEvent::PrivilegePrompt(p) => {
                    order.push("prompt");
                    prompts.push(p);
                }
                TerminalEvent::Output(_) => panic!("sync replay recorded twice"),
                _ => (),
            }
        }
        assert_eq!(visible, b"READY\r\nPassword:");
        assert_eq!(order, ["trigger", "prompt", "log"]);
        assert_eq!(matches, ["READY"]);
        assert_eq!(
            prompts,
            [crate::TerminalPrivilegePromptEvent::Visible {
                prompt: crate::TerminalPrivilegePrompt::GenericPassword {
                    prompt_text: "Password:".into()
                },
                retry: false,
            }]
        );
    }

    #[test]
    fn command_output_survives_prompt_redraw_but_not_erasure_of_its_own_cells() {
        let size = TerminalSize {
            cols: 32,
            rows: 3,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser = TerminalParser::new();
        let mut integration = crate::shell_integration::TerminalShellIntegration::default();
        integration.advance(
            &mut parser,
            &mut term,
            b"\x1b]133;A\x07$ \x1b]133;B\x07echo first\r\n\x1b]133;C\x07first\r\n\x1b]133;D;0\x07$ draft",
            |_| {},
        );
        let first = integration.command_marks().pop().unwrap();
        integration.advance(
            &mut parser,
            &mut term,
            b"\r\x1b[J\x1b]133;A\x07$ \x1b]133;B\x07printf second\r\n\x1b]133;C\x07second\x1b]133;D;0\x07$ draft",
            |_| {},
        );
        let second = integration.command_marks().pop().unwrap();
        parser.advance(&mut term, b"\x1b[7G\x1b[J$ new");
        assert_eq!(command_output_text_from_term(&term, &first), "first");
        assert_eq!(command_output_text_from_term(&term, &second), "second");
        // A later prompt redraw must not hide an earlier destructive erase.
        parser.advance(&mut term, b"\x1b[5G\x1b[JXX$ edit\x1b[7G\x1b[J");
        assert_eq!(command_output_from_grid(&term, &second, None), None);
        assert_eq!(command_output_text_from_term(&term, &first), "first");
        parser.advance(&mut term, b"\x1b[3J");
        assert_eq!(command_output_from_grid(&term, &first, None), None);
    }

    #[test]
    fn command_output_text_respects_scrollback_without_truncation() {
        let mut session = SshPtyCore::new_disconnected_for_test(
            SshSessionConfig::new("127.0.0.1", 9, "nobody"),
            100,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            1_000,
        );
        // Emit 450 lines of ~64 bytes each (>400 lines and >24,000 bytes) inside
        // OSC 133 command markers so both line-count and byte-length caps would fail.
        let mut stream = String::from("\x1b]133;A\x07$ \x1b]133;B\x07seq 450\r\n\x1b]133;C\x07");
        let mut expected_lines = Vec::with_capacity(450);
        for index in 1..=450 {
            let line = format!("line-{index:04}-abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklm");
            stream.push_str(&line);
            stream.push_str("\r\n");
            expected_lines.push(line);
        }
        stream.push_str("\x1b]133;D;0\x07");

        session
            .parser_state
            .feed_plain_transport_output_to_terminal(stream.as_bytes());
        let expected = expected_lines.join("\n");
        assert!(expected.len() > 24_000);

        let shell_mark = session
            .take_events()
            .into_iter()
            .rev()
            .find_map(|event| match event {
                TerminalEvent::CommandMark(crate::TerminalCommandMarkEvent::Closed(mark))
                    if mark.output_start.is_some() =>
                {
                    Some(mark)
                }
                _ => None,
            })
            .expect("shell-integration command mark");
        assert_eq!(
            TerminalSessionBackend::command_output_text(&session, &shell_mark),
            expected
        );

        // Also verify the fallback line-range path (non-shell-integration mark).
        let fallback_mark = TerminalCommandMark {
            output_start: None,
            output_end: None,
            detection_source: crate::TerminalCommandMarkDetectionSource::Heuristic,
            command_line: shell_mark.output_start.unwrap().line.saturating_sub(1),
            command_line_clipped: false,
            end_line: Some(shell_mark.output_start.unwrap().line + 449),
            ..shell_mark
        };
        assert_eq!(
            TerminalSessionBackend::command_output_text(&session, &fallback_mark),
            expected
        );

        // A still-running command may indent past a full terminal width.
        let mut running = fallback_mark;
        running.end_line = None;
        running.is_closed = false;
        running.closed_by = None;
        let wrapped = format!("{}hello", " ".repeat(100));
        session
            .parser_state
            .feed_plain_transport_output_to_terminal(wrapped.as_bytes());
        assert_eq!(
            TerminalSessionBackend::command_output_text(&session, &running),
            format!("{expected}\n{wrapped}")
        );

        // A blank wrapped head can also belong to a prompt. The draft is
        // excluded, but a path and progress dots are still command output.
        let next = format!("\r\ntests/test_a.py ......\r\n{}$ draft", " ".repeat(100));
        session
            .parser_state
            .feed_plain_transport_output_to_terminal(next.as_bytes());
        assert_eq!(
            TerminalSessionBackend::command_output_text(&session, &running),
            format!("{expected}\n{wrapped}\ntests/test_a.py ......")
        );
        let snapshot = TerminalSessionBackend::snapshot(&session);
        let cursor = snapshot.scrollback_lines + snapshot.cursor_row;
        let prompt = running.echo_prompt_prefix("$ seq 450");
        assert_eq!(
            running.provisional_snapshot_end(&snapshot, 0, prompt),
            cursor - 1
        );
        assert_eq!(
            running.provisional_snapshot_end(&snapshot, 0, Some("# ")),
            cursor + 1
        );

        // Only the repeated header belongs to this two-line prompt. Both the
        // viewport and the live grid must keep the similar-looking last result.
        let repeated =
            b"\r\n~/repo ......\r\n$ check\r\ntests/test_b.py ......\r\n~/repo ......\r\n$ draft";
        session
            .parser_state
            .feed_plain_transport_output_to_terminal(repeated);
        let snapshot = TerminalSessionBackend::snapshot(&session);
        let cursor = snapshot.scrollback_lines + snapshot.cursor_row;
        running.start_line = cursor - 4;
        running.command_line = cursor - 3;
        running.command = Some("check".into());
        assert_eq!(
            running.provisional_snapshot_end(&snapshot, 0, None),
            cursor - 1
        );
        assert_eq!(
            TerminalSessionBackend::command_output_text(&session, &running),
            "tests/test_b.py ......"
        );
    }
}
