//! Opt-in native input-to-echo probe. Run the example with --load for sustained
//! PTY output. The application and its private child exchange only sample IDs.
use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui::{App, AppContext, Entity, Window};
use oxideterm_gpui_terminal::{TerminalBroadcastInputKind, TerminalPane, TerminalUiPreferences};
use oxideterm_terminal::{LocalCommand, LocalPtyConfig};
use zeroize::Zeroizing;

const SAMPLES: usize = 1_000;
const WARMUP: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(10);

fn peer(load: bool) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    // Closing the private PTY ends the reader and disconnects the output loop.
    let reader = std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(id) = line.trim().parse::<usize>()
                && tx.send(id).is_err()
            {
                break;
            }
        }
    });
    let mut output = io::stdout().lock();
    let mut row = String::from("[ack:0]\r\n");
    loop {
        output.write_all(row.as_bytes())?;
        output.flush()?;
        let next = if load {
            match rx.try_recv() {
                Ok(id) => id,
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        } else {
            let Ok(id) = rx.recv() else { break };
            id
        };
        // Repeat the current acknowledgement so it cannot scroll off before a frame.
        row = if load {
            format!("[ack:{next}] stream 中文 abcdefghijklmnopqrstuvwxyz 0123456789\r\n").repeat(64)
        } else {
            format!("[ack:{next}]\r\n")
        };
    }
    let _ = reader.join();
    Ok(())
}

struct Probe {
    pane: Entity<TerminalPane>,
    sent: Instant,
    id: usize,
    samples: Vec<u128>,
    load: bool,
    progress: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Probe {
    fn frame(mut self, window: &mut Window, cx: &mut App) {
        let elapsed = self.sent.elapsed();
        if elapsed >= TIMEOUT {
            eprintln!("echo timeout at sample {}; incomplete run", self.id);
            cx.quit();
            return;
        }
        // Inspect the pane's last rendered snapshot, not the newer parser buffer.
        let expected = format!("[ack:{}]", self.id);
        if self
            .pane
            .read(cx)
            .visible_text_snapshot()
            .contains(&expected)
        {
            if self.id > WARMUP {
                self.samples.push(elapsed.as_micros());
            }
            if self.samples.len() == SAMPLES {
                self.samples.sort_unstable();
                let percentile = |p: usize| self.samples[(SAMPLES * p).div_ceil(100) - 1];
                println!(
                    "terminal_echo_frame load={} samples={} p50_us={} p95_us={} p99_us={} max_us={}",
                    self.load,
                    SAMPLES,
                    percentile(50),
                    percentile(95),
                    percentile(99),
                    percentile(100)
                );
                cx.quit();
                return;
            }
            self.id += 1;
            self.progress.set(self.id);
            let input = self.id.to_string();
            self.sent = Instant::now();
            if !self.pane.update(cx, |pane, cx| {
                // Exercise the pane's committed text and protocol paths separately,
                // rather than the command sender's preassembled line shortcut.
                pane.send_broadcast_input(TerminalBroadcastInputKind::Text, input.as_bytes(), cx)
                    && pane.send_broadcast_input(TerminalBroadcastInputKind::Protocol, b"\r", cx)
            }) {
                eprintln!("probe input rejected; incomplete run");
                cx.quit();
                return;
            }
        }
        window.on_next_frame(move |window, cx| self.frame(window, cx));
    }
}

fn main() -> io::Result<()> {
    let load = std::env::args().any(|arg| arg == "--load");
    if std::env::args().any(|arg| arg == "--peer") {
        return peer(load);
    }
    let mut args = vec!["--peer".to_owned()];
    if load {
        args.push("--load".to_owned());
    }
    let config = LocalPtyConfig {
        command: Some(LocalCommand {
            program: std::env::current_exe()?,
            args: Zeroizing::new(args),
        }),
        ..Default::default()
    };
    gpui_platform::application().run(move |cx| {
        cx.activate(true);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let opening = cx.open_window(Default::default(), move |window, cx| {
            let pane = cx.new(|cx| {
                TerminalPane::new_local_with_config_and_preferences(
                    config,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("private echo PTY")
            });
            window.activate_window();
            // A missing display callback must fail the run even if frame() never fires.
            let progress = std::rc::Rc::new(std::cell::Cell::new(0));
            let watchdog = progress.clone();
            cx.spawn(async move |cx| {
                loop {
                    let current = watchdog.get();
                    gpui::Timer::after(TIMEOUT).await;
                    if current == watchdog.get() {
                        eprintln!(
                            "no rendered acknowledgement at sample {current}; incomplete run"
                        );
                        cx.update(|cx| cx.quit());
                        break;
                    }
                }
            })
            .detach();
            let probe = Probe {
                progress,
                pane: pane.clone(),
                sent: Instant::now(),
                id: 0,
                samples: Vec::with_capacity(SAMPLES),
                load,
            };
            window.on_next_frame(move |window, cx| probe.frame(window, cx));
            pane
        });
        cx.spawn(async move |cx| {
            if opening.await.is_err() {
                eprintln!("unable to open echo probe window");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    Ok(())
}
