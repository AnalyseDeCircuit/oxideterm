//! Loopback producer-to-snapshot measurements without a window or user sessions.
//! Default: fixed total traffic. Pass `idle-ssh 50` or (macOS) `local 20` for
//! the idle/resume workloads. Key timings end at the peer, not at the display.
#[path = "../tests/support/ssh_peer.rs"]
mod ssh_peer;

use oxideterm_ssh::ConnectionConsumer;
use oxideterm_terminal::{
    GraphicsOptions, SshPtySession, SshSessionConfig, TerminalDrainBudget, TerminalEncoding,
    TerminalSessionBackend, TerminalSnapshot,
};
use std::time::{Duration, Instant};

struct Pane {
    term: SshPtySession,
    server: ssh_peer::SshPeer,
    peer: russh::server::Handle,
    channel: russh::ChannelId,
    frame: TerminalSnapshot,
    since: Option<Instant>,
    misses: usize,
    gaps: Vec<u128>,
    blocked: Vec<u128>,
    bytes: usize,
    processing: Duration,
}

impl Pane {
    fn new() -> Self {
        let mut server = ssh_peer::SshPeer::new();
        let config = SshSessionConfig::from(server.config.take().unwrap())
            .with_runtime(server.runtime.clone())
            .with_registry(
                server.registry.clone(),
                ConnectionConsumer::Terminal("bench".into()),
            );
        let mut term = SshPtySession::new(
            config,
            120,
            40,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            2000,
        );
        let (peer, channel) = server.ready.recv_timeout(Duration::from_secs(10)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !term.is_interactive() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        term.read_pending();
        let frame = term.snapshot_consuming_damage();
        Self {
            term,
            server,
            peer,
            channel,
            frame,
            since: None,
            misses: 0,
            gaps: Vec::new(),
            blocked: Vec::new(),
            bytes: 0,
            processing: Duration::ZERO,
        }
    }

    fn sample(&mut self, focused: bool) {
        let report = self
            .term
            .read_pending_with_budget(TerminalDrainBudget::unlimited());
        self.bytes += report.drained_bytes;
        self.processing += report.output_processing_duration;
        self.term.take_events();
        if report.drained_bytes == 0 && self.since.is_none() {
            return;
        }
        let start = *self.since.get_or_insert_with(Instant::now);
        let mut next = self.term.try_render_snapshot(&self.frame, true);
        if next.is_none() {
            self.misses += 1;
            if start.elapsed() >= Duration::from_millis(if focused { 32 } else { 64 }) {
                let wait = Instant::now();
                next = self.term.try_render_snapshot(&self.frame, false);
                self.blocked.push(wait.elapsed().as_micros());
            }
        }
        if let Some((frame, _, _)) = next {
            self.frame = frame;
            self.gaps.push(start.elapsed().as_micros());
            self.since = None;
        }
    }
}

fn percentile(samples: &mut [u128], pct: usize) -> u128 {
    samples.sort_unstable();
    samples
        .get((samples.len() * pct).div_ceil(100).saturating_sub(1))
        .copied()
        .unwrap_or(0)
}

fn run(count: usize, hot: usize) {
    const TOTAL: usize = 32 * 1024 * 1024;
    let mut panes: Vec<_> = (0..count).map(|_| Pane::new()).collect();
    let mut writers = Vec::new();
    let start = Instant::now();
    for (i, pane) in panes.iter_mut().enumerate() {
        pane.term.set_focused(i == 0).unwrap();
        let peer = pane.peer.clone();
        let channel = pane.channel;
        writers.push(pane.server.runtime.spawn(async move {
            if i < hot {
                let chunk = b"request complete id=42 status=ok\r\n".repeat(1024);
                let mut left = TOTAL / hot;
                while left > 0 {
                    let n = left.min(chunk.len());
                    peer.data(channel, chunk[..n].to_vec()).await.unwrap();
                    left -= n;
                }
            }
            peer.data(channel, b"\r\nDONE".to_vec()).await.unwrap();
        }));
    }
    let mut switched = false;
    let mut keys = Vec::new();
    loop {
        let tick = Instant::now();
        assert!(start.elapsed() < Duration::from_secs(60));
        let focus = usize::from(switched && count > 1);
        for (i, pane) in panes.iter_mut().enumerate() {
            pane.sample(i == focus);
        }
        let done = panes.iter().map(|p| p.bytes).sum::<usize>();
        if done == TOTAL + 6 * count && panes.iter().all(|p| p.since.is_none()) {
            break;
        }
        if !switched && done >= TOTAL / 2 && count > 1 {
            panes[0].term.set_focused(false).unwrap();
            panes[1].term.set_focused(true).unwrap();
            switched = true;
        }
        let pane = &mut panes[focus];
        let sent = Instant::now();
        pane.term.write_text("!").unwrap();
        let (data, received) = pane
            .server
            .input
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(data, b"!");
        keys.push(received.duration_since(sent).as_micros());
        std::thread::sleep(Duration::from_millis(8).saturating_sub(tick.elapsed()));
    }
    println!(
        "panes={count} hot={hot} MiB/s={:.1} key_to_peer_us p95={} p99={}",
        TOTAL as f64 / (1024. * 1024.) / start.elapsed().as_secs_f64(),
        percentile(&mut keys, 95),
        percentile(&mut keys, 99)
    );
    for (index, (p, writer)) in panes.iter_mut().zip(writers).enumerate() {
        p.server.runtime.block_on(writer).unwrap();
        assert_eq!(
            p.bytes,
            if index < hot { TOTAL / hot } else { 0 } + b"\r\nDONE".len()
        );
        assert!(p.frame.lines.iter().any(|l| l.text().trim_end() == "DONE"));
        println!(
            "bytes={} work_ms={} frames={} missed={} snapshot_us p95={} p99={} max={} block_us p99={}",
            p.bytes,
            p.processing.as_millis(),
            p.gaps.len(),
            p.misses,
            percentile(&mut p.gaps, 95),
            percentile(&mut p.gaps, 99),
            percentile(&mut p.gaps, 100),
            percentile(&mut p.blocked, 99)
        );
        p.term.shutdown();
    }
}

fn idle_ssh(count: usize) {
    let mut first = Pane::new();
    let connection = first.term.ssh_connection_handle().unwrap();
    let mut sessions = Vec::new();
    for index in 1..count {
        let config = SshSessionConfig::for_existing_connection(
            connection.connection_id(),
            "127.0.0.1",
            22,
            "parser-test",
        )
        .with_runtime(first.server.runtime.clone())
        .with_registry(
            first.server.registry.clone(),
            ConnectionConsumer::Terminal(format!("bench-{index}")),
        );
        let terminal = SshPtySession::new(
            config,
            120,
            40,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            2000,
        );
        let (peer, channel) = first
            .server
            .ready
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        sessions.push((terminal, peer, channel));
    }
    println!("pid={} idle ssh={count}", std::process::id());
    std::thread::sleep(Duration::from_secs(4));
    let start = Instant::now();
    for (_, peer, channel) in &sessions {
        first
            .server
            .runtime
            .block_on(peer.data(*channel, b"RESUME".to_vec()))
            .unwrap();
    }
    for (term, _, _) in &mut sessions {
        while term
            .read_pending_with_budget(TerminalDrainBudget::unlimited())
            .drained_bytes
            == 0
        {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_micros(100));
        }
        assert_eq!(term.snapshot().lines[0].text().trim_end(), "RESUME");
    }
    println!("resume_us={}", start.elapsed().as_micros());
    for (term, _, _) in &mut sessions {
        term.shutdown();
    }
    first.term.shutdown();
}

#[cfg(target_os = "macos")]
fn local(count: usize) {
    use oxideterm_terminal::{LocalCommand, LocalPtyConfig, LocalPtySession};
    const SCRIPT: &str = r#"stty -echo
printf 'READY\n'
while read -r v; do
    if [ "$v" = burst ]; then
        /usr/bin/yes 01234567890123456789012345678901234567890123456789 | /usr/bin/head -n 8192
    fi
    printf 'END:%s\n' "$v"
done"#;
    let mut sessions = Vec::new();
    for _ in 0..count {
        let mut term = LocalPtySession::spawn_with_config_graphics_and_encoding(
            100,
            24,
            LocalPtyConfig {
                command: Some(LocalCommand {
                    program: "/bin/sh".into(),
                    args: zeroize::Zeroizing::new(vec!["-c".into(), SCRIPT.into()]),
                }),
                ..Default::default()
            },
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            0,
        )
        .unwrap();
        let start = Instant::now();
        let mut ready = 0;
        while ready < b"READY\r\n".len() {
            assert!(start.elapsed() < Duration::from_secs(5));
            ready += term
                .drain_output_with_budget(TerminalDrainBudget::unlimited())
                .drained_bytes;
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(term.snapshot().lines[0].text().trim_end(), "READY");
        sessions.push(term);
    }
    println!("pid={} local={count}", std::process::id());
    for label in ["burst", "resume"] {
        let start = Instant::now();
        for p in &mut sessions {
            p.write_text(&format!("{label}\n")).unwrap();
        }
        let marker = format!("END:{label}");
        let expected = marker.len() + 2 + if label == "burst" { 8192 * 52 } else { 0 };
        let mut drained = 0;
        for p in &mut sessions {
            let mut bytes = 0;
            while bytes < expected {
                let report = p.drain_output_with_budget(TerminalDrainBudget::unlimited());
                bytes += report.drained_bytes;
                p.take_events();
                assert!(start.elapsed() < Duration::from_secs(20));
                if bytes < expected {
                    std::thread::sleep(Duration::from_micros(100));
                }
            }
            assert_eq!(bytes, expected);
            assert!(
                p.snapshot()
                    .lines
                    .iter()
                    .any(|l| l.text().trim_end() == marker)
            );
            drained += bytes;
        }
        println!("{label} bytes={drained} us={}", start.elapsed().as_micros());
        if label == "burst" {
            std::thread::sleep(Duration::from_secs(4));
        }
    }
    for p in &mut sessions {
        p.shutdown();
    }
}

// Run with "pty-stream 100" (MiB per corpus). The producer is this binary
// in a real PTY. Wait for parsed markers, not just completion of write(2).
#[cfg(unix)]
const CORPORA: &[(&str, &str)] = &[
    (
        "ascii",
        "INFO worker request processed result=ok latency=12ms count=1024\r\n",
    ),
    (
        "ansi",
        "\x1b[32m12:34:56 INFO\x1b[0m worker \x1b[36mapi-01\x1b[0m request status=200\r\n",
    ),
    (
        "utf8",
        "12:34:56 résultat: Ελληνικά Пример العربية e\u{301} 🌐 response=200\r\n",
    ),
    (
        "cjk",
        "[INFO] 服务器 web-01 已连接，延迟 12ms，CPU 使用率 38%\r\n",
    ),
];

#[cfg(unix)]
fn pty_stream(mib: usize, producer: bool) {
    use oxideterm_terminal::{LocalCommand, LocalPtyConfig, LocalPtySession};
    use std::io::Write;
    assert!((1..=1024).contains(&mib));
    let total = mib * 1024 * 1024;
    if producer {
        assert!(
            std::process::Command::new("stty")
                .args(["-echo", "-onlcr"])
                .status()
                .unwrap()
                .success()
        );
        let mut out = std::io::stdout().lock();
        for (name, line) in CORPORA {
            let chunk = line.repeat(512);
            out.write_all(b"READY\r\n").unwrap();
            out.flush().unwrap();
            assert!(std::io::stdin().read_line(&mut String::new()).unwrap() > 0);
            for _ in 0..total.div_ceil(chunk.len()) {
                out.write_all(chunk.as_bytes()).unwrap();
            }
            write!(out, "END:{name}\r\n").unwrap();
        }
        out.flush().unwrap();
        let _ = std::io::stdin().read_line(&mut String::new());
        return;
    }
    let mut term = LocalPtySession::spawn_with_config_graphics_and_encoding(
        120,
        40,
        LocalPtyConfig {
            command: Some(LocalCommand {
                program: std::env::current_exe().unwrap(),
                args: zeroize::Zeroizing::new(vec!["pty-producer".into(), mib.to_string()]),
            }),
            ..Default::default()
        },
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        10_000,
    )
    .unwrap();
    let mut drain = |count: usize, marker: &str, trigger: bool| {
        let start = Instant::now();
        if trigger {
            term.write_text("go\n").unwrap();
        }
        let mut bytes = 0;
        while bytes < count {
            let n = term
                .drain_output_with_budget(TerminalDrainBudget::unlimited())
                .drained_bytes;
            bytes += n;
            term.take_events();
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "stalled at {bytes}/{count}"
            );
            if n == 0 {
                std::thread::sleep(Duration::from_micros(100));
            }
        }
        assert_eq!(bytes, count);
        assert!(
            term.snapshot()
                .lines
                .iter()
                .any(|row| row.text().trim_end() == marker)
        );
        start.elapsed()
    };
    drain(7, "READY", false);
    for (index, (name, line)) in CORPORA.iter().enumerate() {
        let chunk = line.len() * 512;
        let bytes = total.div_ceil(chunk) * chunk;
        let marker = format!("END:{name}");
        let ready = if index + 1 < CORPORA.len() { 7 } else { 0 };
        let elapsed = drain(bytes + marker.len() + 2 + ready, &marker, true);
        println!(
            "pty {name} {bytes} bytes {:.2} MiB/s",
            bytes as f64 / 1048576.0 / elapsed.as_secs_f64()
        );
    }
    term.shutdown();
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    let count = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    match mode.as_deref() {
        #[cfg(unix)]
        Some("pty-stream" | "pty-producer") => {
            return pty_stream(count, mode.as_deref() == Some("pty-producer"));
        }
        Some("idle-ssh") => return idle_ssh(count),
        #[cfg(target_os = "macos")]
        Some("local") => return local(count),
        _ => {}
    }
    run(1, 1);
    run(4, 1);
    run(4, 4);
}
