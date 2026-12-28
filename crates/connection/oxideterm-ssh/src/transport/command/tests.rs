use super::*;
use crate::{
    ConnectionConsumer, RemoteEnvInfo, SshConfig, SshConnectionRegistry, SshTransportClient,
};
use russh::{ChannelId, server};
use std::sync::atomic::AtomicUsize;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Exec,
    DetectionDisabled,
    Shell,
    LoginShell,
    LoginPty,
    Credential,
    ChangedMenu,
    Connecting,
    Pty,
    SilentExec,
    WrongExec,
    FishExec,
    DetectExec,
    OverflowPlatform,
    OverflowEnvironment,
    /// Accepts the exec request, then replies only after the client writes a
    /// payload into the channel's stdin.
    StdinExec,
}

type HeldReply = (server::Handle, ChannelId, Vec<u8>);

#[derive(Default)]
struct Counts {
    shells: AtomicUsize,
    refuse_shell: AtomicBool,
    refuse_all_shells: AtomicBool,
    refuse_open: AtomicBool,
    probes: AtomicUsize,
    payloads: AtomicUsize,
    authentications: AtomicUsize,
    exec_command: std::sync::Mutex<String>,
    stdin: std::sync::Mutex<Vec<u8>>,
    echo_challenge: AtomicBool,
    input_frames: std::sync::Mutex<Vec<Vec<u8>>>,
    progress: std::sync::Mutex<Option<(server::Handle, ChannelId)>>,
    hold_reply: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<HeldReply>>>,
    selected: tokio::sync::Notify,
    payload_channels: std::sync::Mutex<Vec<ChannelId>>,
    closed: std::sync::Mutex<HashSet<ChannelId>>,
    closed_event: tokio::sync::Notify,
}

impl Counts {
    fn hold_next_marker(&self) -> tokio::sync::oneshot::Receiver<HeldReply> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.hold_reply.lock().unwrap() = Some(tx);
        rx
    }

    async fn wait_for_close(&self, channel: ChannelId) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while !self.closed.lock().unwrap().contains(&channel) {
                self.closed_event.notified().await;
            }
        })
        .await
        .expect("the server must receive CHANNEL_CLOSE");
    }
}

struct Peer {
    mode: Mode,
    counts: Arc<Counts>,
    channels: HashMap<ChannelId, Channel<server::Msg>>,
    ptys: HashSet<ChannelId>,
    input_channels: HashSet<ChannelId>,
}

fn quoted_marker(command: &str, prefix: &str) -> String {
    let start = command.find(prefix).unwrap();
    command[start..]
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .next()
        .unwrap()
        .to_owned()
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_none(&mut self, _: &str) -> Result<server::Auth, Self::Error> {
        self.counts.authentications.fetch_add(1, Ordering::SeqCst);
        Ok(server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.counts.refuse_open.swap(false, Ordering::SeqCst) {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.ptys.insert(channel);
        session.channel_success(channel)
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.remove(&channel);
        self.counts.closed.lock().unwrap().insert(channel);
        self.counts.closed_event.notify_one();
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.counts.shells.fetch_add(1, Ordering::SeqCst);
        if self.counts.refuse_all_shells.load(Ordering::SeqCst) {
            session.channel_failure(channel)?;
            return session.close(channel);
        }
        if matches!(self.mode, Mode::Exec | Mode::Shell) {
            *self.counts.progress.lock().unwrap() = Some((session.handle(), channel));
        }
        session.channel_success(channel)?;
        if (self.mode == Mode::LoginPty || self.counts.refuse_shell.load(Ordering::SeqCst))
            && !self.ptys.contains(&channel)
        {
            return session.close(channel);
        }
        if matches!(
            self.mode,
            Mode::Credential
                | Mode::ChangedMenu
                | Mode::Connecting
                | Mode::LoginShell
                | Mode::LoginPty
        ) {
            // The second prompt in this banner predates the reply and must not advance login.
            if self.mode == Mode::Connecting {
                // Both menus fit in one lookback window. Only the newest
                // prompt may supply the choice to the independent shell.
                session.data(
                    channel,
                    b"5. production\nChoose>\n\x1b[32m2. production\x1b[0m\r".to_vec(),
                )?;
                session.data(channel, b"\nChoose> Confirm?".to_vec())?;
            } else {
                session.data(channel, b"Choose> Confirm?".to_vec())?;
            }
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let command = std::str::from_utf8(data).unwrap();
        if command == "/bin/sh" {
            if self.mode == Mode::Exec && !self.counts.refuse_all_shells.load(Ordering::SeqCst) {
                return session.channel_success(channel);
            }
            session.channel_failure(channel)?;
            return session.close(channel);
        }
        if self.mode == Mode::StdinExec && command.starts_with("echo __OXIDE_PROBE_") {
            session.channel_success(channel)?;
            session.data(channel, format!("{}\n", &command[5..]).into_bytes())?;
            session.exit_status_request(channel, 0)?;
            return session.close(channel);
        }
        if self.mode == Mode::StdinExec {
            *self.counts.exec_command.lock().unwrap() = command.to_string();
            session.channel_success(channel)?;
            return Ok(());
        }
        if command.starts_with("echo __OXIDE_PROBE_") {
            self.counts.probes.fetch_add(1, Ordering::SeqCst);
        }
        if command.starts_with("echo __OXIDE_PROBE_")
            && matches!(self.mode, Mode::SilentExec | Mode::WrongExec)
        {
            session.channel_success(channel)?;
            if self.mode == Mode::WrongExec {
                session.data(channel, b"unrelated login output\n".to_vec())?;
                session.exit_status_request(channel, 0)?;
                session.close(channel)?;
            }
            return Ok(());
        }
        if !matches!(
            self.mode,
            Mode::Exec | Mode::FishExec | Mode::DetectExec | Mode::DetectionDisabled
        ) {
            session.channel_failure(channel)?;
            return session.close(channel);
        }
        session.channel_success(channel)?;
        if command.starts_with("echo __OXIDE_PROBE_") {
            session.data(
                channel,
                format!("{}\n", command.trim_start_matches("echo ")).into_bytes(),
            )?;
            session.exit_status_request(channel, 0)?;
        } else if self.mode == Mode::DetectExec {
            let step = self.counts.payloads.fetch_add(1, Ordering::SeqCst);
            let output = if command.contains("===DETECT===") && step > 0 {
                "===DETECT===\nPLATFORM=Linux\n===END===\n"
            } else {
                "unrecognized\n"
            };
            session.data(channel, output.as_bytes().to_vec())?;
            session.exit_status_request(channel, 0)?;
        } else {
            self.counts.payloads.fetch_add(1, Ordering::SeqCst);
            if command.contains("drop-response") {
                return session.close(channel);
            }
            if command.contains("withhold-response") {
                return Ok(());
            }
            session.data(channel, b"answer\n".to_vec())?;
            session.extended_data(channel, 1, b"warning\n".to_vec())?;
            session.exit_status_request(channel, 7)?;
        }
        session.eof(channel)?;
        session.close(channel)
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if matches!(self.mode, Mode::LoginShell | Mode::LoginPty)
            && matches!(data, b"2\r" | b"yes\r")
        {
            self.counts.stdin.lock().unwrap().extend_from_slice(data);
            if data == b"2\r" {
                return session.data(channel, b"Confirm?".to_vec());
            }
            return session.data(channel, b"ready$ ".to_vec());
        }
        if self.mode == Mode::Connecting {
            self.counts.stdin.lock().unwrap().extend_from_slice(data);
            if data == b"2\r" {
                return session.data(channel, b"Confirm?".to_vec());
            }
            if data == b"yes\r" {
                *self.counts.progress.lock().unwrap() = Some((session.handle(), channel));
                self.counts.selected.notify_one();
            }
            // The gateway may echo input without executing it.
            return session.data(channel, data.to_vec());
        }
        if matches!(self.mode, Mode::Credential | Mode::ChangedMenu) {
            self.counts.stdin.lock().unwrap().extend_from_slice(data);
            return session.data(channel, b"New menu token=synthetic-answer".to_vec());
        }
        if self.mode == Mode::StdinExec {
            // Reply only once the whole payload arrived: a client that waits
            // for output before writing its input would deadlock here.
            let mut stdin = self.counts.stdin.lock().unwrap();
            stdin.extend_from_slice(data);
            if !stdin.ends_with(b"\n") {
                return Ok(());
            }
            session.data(channel, b"status\tready\n".to_vec())?;
            session.exit_status_request(channel, 0)?;
            session.eof(channel)?;
            return session.close(channel);
        }
        if self.input_channels.contains(&channel) {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            let frame = STANDARD.decode(data.strip_suffix(b"\n").unwrap()).unwrap();
            let mut frames = self.counts.input_frames.lock().unwrap();
            frames.push(frame);
            match frames.len() {
                1 => {
                    if self.counts.echo_challenge.load(Ordering::SeqCst) {
                        session.data(channel, data.to_vec())?;
                    }
                    let challenge = std::str::from_utf8(&frames[0]).unwrap();
                    session.data(channel, format!("OK-{challenge}\n").into_bytes())?;
                }
                3 => {
                    self.counts.payloads.fetch_add(1, Ordering::SeqCst);
                    session.data(channel, b"Ob2".to_vec())?;
                    session.data(channel, b"sK\nEZGlhZw==\nX7\n".to_vec())?;
                }
                _ => {}
            }
            return Ok(());
        }
        if data.starts_with(b"exec /bin/sh -c ") && self.ptys.contains(&channel) {
            let command = std::str::from_utf8(data).unwrap();
            let nonce = command.split_ascii_whitespace().rev().nth(1).unwrap();
            *self.counts.exec_command.lock().unwrap() = command.to_string();
            self.input_channels.insert(channel);
            self.counts.payload_channels.lock().unwrap().push(channel);
            return session.data(channel, format!("banner\r\nREADY-{nonce}\n").into_bytes());
        }
        if matches!(self.mode, Mode::Pty | Mode::LoginPty)
            && (!self.ptys.contains(&channel) || !data.ends_with(b"\r"))
        {
            return session.close(channel);
        }
        let command = std::str::from_utf8(data).unwrap();
        if command.contains(":CHANNEL_READY") {
            let token = command.split("'").nth(3).unwrap();
            let reply = format!("\x1e{token}:CHANNEL_READY\x1f\n").into_bytes();
            if let Some(sender) = self.counts.hold_reply.lock().unwrap().take() {
                let _ = sender.send((session.handle(), channel, reply));
                return Ok(());
            }
            return session.data(channel, reply);
        }
        if command.contains("===DETECT===") || command.contains("===ENV===") {
            if self.mode == Mode::OverflowEnvironment && command.contains("===DETECT===") {
                return session.data(
                    channel,
                    b"===DETECT===\nPLATFORM=Linux\n===END===\n".to_vec(),
                );
            }
            session.data(channel, vec![b'x'; 9000])?;
            return session.close(channel);
        }
        if command.starts_with("sample-close") {
            if command.starts_with("sample-close-and-refuse") && self.ptys.contains(&channel) {
                self.counts.refuse_open.store(true, Ordering::SeqCst);
            }
            return session.close(channel);
        }
        if command.starts_with("sample-overflow") || command.starts_with("sample-unfinished") {
            self.counts.payloads.fetch_add(1, Ordering::SeqCst);
            session.data(channel, vec![b'x'; 512])?;
            if command.starts_with("sample-overflow") {
                session.data(channel, b"\nold tail\n===EN".to_vec())?;
                session.data(channel, b"D===\n".to_vec())?;
            }
            return Ok(());
        }
        if command.starts_with("sample-next") {
            self.counts.payloads.fetch_add(1, Ordering::SeqCst);
            return session.data(channel, b"fresh\n===END===\n".to_vec());
        }
        if command.contains("__OXIDE_PROBE_") {
            let marker = quoted_marker(command, "__OXIDE_PROBE_");
            let reply = format!("\r\n{marker}\r\n").into_bytes();
            if let Some(sender) = self.counts.hold_reply.lock().unwrap().take() {
                let _ = sender.send((session.handle(), channel, reply));
                return Ok(());
            }
            session.data(channel, reply)?;
        } else if command.contains("__OXIDE_BEGIN_") {
            self.counts.payloads.fetch_add(1, Ordering::SeqCst);
            self.counts.payload_channels.lock().unwrap().push(channel);
            if command.contains("drop-response") {
                return session.close(channel);
            }
            if command.contains("withhold-response") {
                self.counts.selected.notify_one();
                return Ok(());
            }
            let begin = quoted_marker(command, "__OXIDE_BEGIN_");
            let end = quoted_marker(command, "__OXIDE_DONE_");
            // Echo is separate from the actual frame and can contain both marker strings.
            session.data(channel, data.to_vec())?;
            let newline = if self.ptys.contains(&channel) {
                "\r\n"
            } else {
                "\n"
            };
            session.data(
                channel,
                format!("{newline}{begin}{newline}answer{newline}").into_bytes(),
            )?;
            if self.ptys.contains(&channel) {
                session.data(channel, b"warning\r\n".to_vec())?;
            } else {
                session.extended_data(channel, 1, b"warning\n".to_vec())?;
            }
            let trailer = format!("{newline}{end}:7{newline}");
            let split = trailer.len() - 4;
            session.data(channel, trailer.as_bytes()[..split].to_vec())?;
            session.data(channel, trailer.as_bytes()[split..].to_vec())?;
            if !self.ptys.contains(&channel) {
                // The stderr trailer can arrive after the stdout exit record.
                session.extended_data(channel, 1, format!("\n{end}_ERR\n").into_bytes())?;
            }
        }
        Ok(())
    }
}

async fn fixture(
    mode: Mode,
) -> (
    SshConnectionHandle,
    Arc<Counts>,
    tokio::task::JoinHandle<()>,
) {
    fixture_in(mode, SshConnectionRegistry::default(), None).await
}

async fn fixture_in(
    mode: Mode,
    registry: SshConnectionRegistry,
    dedicated: Option<ConnectionConsumer>,
) -> (
    SshConnectionHandle,
    Arc<Counts>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = russh::keys::PrivateKey::random(&mut rand10::rng(), russh::keys::Algorithm::Ed25519)
        .unwrap();
    let fingerprint = key
        .public_key()
        .fingerprint(russh::keys::HashAlg::Sha256)
        .to_string();
    let counts = Arc::new(Counts::default());
    let peer = Peer {
        mode,
        counts: counts.clone(),
        channels: HashMap::new(),
        ptys: HashSet::new(),
        input_channels: HashSet::new(),
    };
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut config = server::Config::default();
        config.keys = vec![key];
        let connection = server::run_stream(Arc::new(config), stream, peer)
            .await
            .unwrap();
        let _ = connection.await;
    });
    let mut config = SshConfig::password("127.0.0.1", port, "fixture", "synthetic-password");
    if matches!(
        mode,
        Mode::Credential | Mode::ChangedMenu | Mode::Connecting | Mode::LoginShell | Mode::LoginPty
    ) {
        use crate::login::{Credential, Reply, ShellLogin, Step};
        let next = if mode == Mode::Credential {
            Reply::Credential(Credential {
                connection_id: "profile".into(),
                id: "credential".into(),
                label: "fixture".into(),
                revision: "v1".into(),
            })
        } else {
            Reply::Text(Zeroizing::new("yes".into()))
        };
        config.shell_login = Some(Arc::new(ShellLogin::new(
            "profile",
            ("127.0.0.1", port, "fixture"),
            Default::default(),
            Duration::from_secs(1),
            Some(
                [
                    if mode == Mode::Connecting {
                        let mut previous = oxideterm_terminal_triggers::PreviousMatch::default();
                        previous.matcher.mode =
                            oxideterm_terminal_triggers::TerminalTriggerMatchMode::Regex;
                        previous.matcher.pattern = r"^(?P<id>[0-9]+)\. production$".into();
                        Step::with_previous(
                            "Choose>",
                            false,
                            Reply::Template(Zeroizing::new("${prev.id}".into())),
                            true,
                            Some(&previous),
                        )
                        .unwrap()
                    } else {
                        Step::new(
                            "Choose>",
                            false,
                            Reply::Text(Zeroizing::new("2".into())),
                            true,
                        )
                        .unwrap()
                    },
                    Step::new("Confirm?", false, next, true).unwrap(),
                ]
                .into(),
            ),
        )));
    }
    config.disable_remote_env_detection = mode == Mode::DetectionDisabled;
    config.expected_host_key_fingerprint = Some(fingerprint);
    config.trust_host_key = Some(false);
    let handle = if let Some(consumer) = dedicated {
        config.ssh_channel_strategy =
            oxideterm_connections::SshChannelStrategy::DedicatedPerConsumer;
        SshTransportClient::new(config)
            .connect_dedicated_node_with_registry(registry, consumer)
            .await
    } else {
        SshTransportClient::new(config)
            .connect_node_with_registry(registry, ConnectionConsumer::NodeRouter("fixture".into()))
            .await
    }
    .unwrap();
    if !handle.remote_env_detection_enabled()
        || handle.requires_dedicated_consumers()
        || matches!(
            mode,
            Mode::Credential
                | Mode::OverflowPlatform
                | Mode::OverflowEnvironment
                | Mode::DetectExec
        )
    {
        return (handle, counts, task);
    }
    handle.set_remote_env(RemoteEnvInfo {
        os_type: "Linux".into(),
        os_version: None,
        kernel: None,
        arch: None,
        shell: Some(
            if mode == Mode::FishExec {
                "/bin/fish"
            } else {
                "/bin/sh"
            }
            .into(),
        ),
        home: None,
        zdotdir: None,
        xdg_config_home: None,
        detected_at: 0,
    });
    (handle, counts, task)
}

#[tokio::test]
async fn concurrent_commands_share_exec_discovery_without_waiting_for_sampler_setup() {
    use oxideterm_connection_monitor::ResourceSampler;
    let (handle, counts, server) = fixture(Mode::Exec).await;
    let budget = Duration::from_secs(2);
    let (probe, command) = tokio::join!(
        biased;
        handle.ensure_command_channel(),
        handle.execute_command("log", budget, 8192)
    );
    assert_eq!(probe.unwrap(), SshCommandChannel::Exec);
    assert_eq!(command.unwrap().output.stdout, "answer\n");
    assert_eq!(counts.shells.load(Ordering::SeqCst), 0);

    let pending = counts.hold_next_marker();
    let mut opening = handle.open_shell("", budget);
    let (peer, channel, reply) = tokio::select! {
        held = pending => held.unwrap(),
        _ = &mut opening => panic!("the server has not confirmed the sampler shell"),
    };
    // Leave the supplemental probe suspended while an independent reader executes.
    let result = tokio::time::timeout(budget, handle.execute_command("log", budget, 8192))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.channel, SshCommandChannel::Exec);
    // A verified Exec stream should not have to wait through a login quiet window.
    let (kind, stream, _) = tokio::time::timeout(
        Duration::from_millis(900),
        handle.open_command_stream(&mut Vec::new()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(kind, SshCommandChannel::Exec);
    stream.close().await.unwrap();
    peer.data(channel, reply).await.unwrap();
    let mut sampler = opening.await.unwrap();
    for _ in 0..2 {
        assert_eq!(
            sampler
                .sample_until("sample-next\n", "===END===", budget, 8192)
                .await
                .unwrap(),
            "fresh\n===END===\n"
        );
    }
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    assert_eq!(counts.shells.load(Ordering::SeqCst), 1);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 4);
    sampler.close().await.unwrap();
    counts.refuse_open.store(true, Ordering::SeqCst);
    assert!(matches!(
        handle.execute_command("action", budget, 8192).await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 4);
    let action = handle
        .execute_command("action", budget, 8192)
        .await
        .unwrap();
    assert_eq!(action.channel, SshCommandChannel::Exec);
    assert_eq!(action.output.exit_code, Some(7));
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 5);
    assert_eq!(counts.shells.load(Ordering::SeqCst), 1);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn cancelling_first_reader_keeps_one_discovery_for_the_waiter() {
    let (handle, counts, server) = fixture(Mode::Shell).await;
    let pending = counts.hold_next_marker();
    let mut reader = Box::pin(handle.ensure_command_channel());
    let (peer, id, reply) = tokio::select! {
        held = pending => held.unwrap(),
        _ = &mut reader => panic!("the server has not confirmed the discovery shell"),
    };
    let mut waiter = Box::pin(handle.ensure_command_channel());
    assert!(futures_util::poll!(&mut waiter).is_pending());
    drop(reader);
    peer.data(id, reply).await.unwrap();
    assert_eq!(waiter.await.unwrap(), SshCommandChannel::Shell);
    counts.wait_for_close(id).await;
    assert_eq!(counts.shells.load(Ordering::SeqCst), 1);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn concurrent_ide_bind_uses_the_first_verdict_but_opens_its_own_stream() {
    let (handle, counts, server) = fixture(Mode::Exec).await;
    handle.ensure_command_channel().await.unwrap();
    let held = counts.hold_next_marker();
    let mut first_errors = Vec::new();
    let mut first = Box::pin(handle.open_command_stream(&mut first_errors));
    let (peer, id, marker) = tokio::select! {
        held = held => held.unwrap(),
        _ = &mut first => panic!("stream opened before the handshake"),
    };
    counts.refuse_all_shells.store(true, Ordering::SeqCst);
    let mut errors = Vec::new();
    let mut second = Box::pin(handle.open_command_stream(&mut errors));
    assert!(futures_util::poll!(&mut second).is_pending());
    peer.data(id, marker).await.unwrap();
    let (kind, channel, _) = first.await.unwrap();
    assert_eq!(kind, SshCommandChannel::Exec);
    assert!(matches!(
        second.await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    // A rejected second session must not renegotiate other transports or poison Exec.
    assert_eq!(
        errors.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
        [SshCommandChannel::Exec]
    );
    counts.refuse_all_shells.store(false, Ordering::SeqCst);
    let (kind, third, _) = handle.open_command_stream(&mut Vec::new()).await.unwrap();
    assert_eq!(kind, SshCommandChannel::Exec);
    assert_ne!(third.id(), channel.id());
    third.close().await.unwrap();
    channel.close().await.unwrap();
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn ide_stream_failure_is_cached_without_invalidating_exec() {
    use SshCommandChannel::*;
    let registry = SshConnectionRegistry::default();
    let (handle, counts, server) = fixture_in(Mode::Exec, registry.clone(), None).await;
    assert_eq!(handle.ensure_command_channel().await.unwrap(), Exec);
    let emitter = crate::NodeEventEmitter::new();
    let (_subscription, events) = emitter.subscribe_bounded(4);
    registry.set_node_event_emitter(emitter);
    let changed = crate::NodeStateEvent::CommandChannelChanged {
        connection_id: handle.connection_id().to_owned(),
    };
    counts.refuse_all_shells.store(true, Ordering::SeqCst);
    let mut failures = Vec::new();
    assert!(matches!(
        handle.open_command_stream(&mut failures).await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    assert_eq!(
        failures.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
        [Exec, Shell, PtyShell]
    );
    assert_eq!(events.try_recv().unwrap(), changed);
    counts.refuse_all_shells.store(false, Ordering::SeqCst);
    let mut cached = Vec::new();
    assert!(matches!(
        handle.open_command_stream(&mut cached).await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    assert_eq!(cached, failures);
    assert_eq!(handle.command_stream_failures(), Some(failures));
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    assert_eq!(counts.shells.load(Ordering::SeqCst), 2);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    assert_eq!(handle.ensure_command_channel().await.unwrap(), Exec);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn silent_snapshot_shell_reuses_frames_and_reopens_after_remote_eof() {
    let (handle, counts, server) = fixture(Mode::Shell).await;
    handle.ensure_command_channel().await.unwrap();
    let owner = SshSnapshotShell::new(Duration::from_secs(30));
    let read = || owner.capture(&handle, "snapshot", Duration::from_millis(500), 8192);
    // Both local requests must finish before a full login quiet window could elapse.
    let (first, second) = tokio::time::timeout(Duration::from_millis(900), async {
        tokio::join!(read(), read())
    })
    .await
    .unwrap();
    assert_eq!(first.unwrap().stdout, "answer\n");
    assert_eq!(second.unwrap().stderr, "warning\n");
    let (peer, channel) = counts.progress.lock().unwrap().clone().unwrap();
    assert_eq!(*counts.payload_channels.lock().unwrap(), [channel, channel]);
    // The peer closes its output first, then observes our side retire the channel.
    peer.eof(channel).await.unwrap();
    counts.wait_for_close(channel).await;
    assert_eq!(read().await.unwrap().stdout, "answer\n");
    assert_ne!(counts.payload_channels.lock().unwrap()[2], channel);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    assert_eq!(counts.shells.load(Ordering::SeqCst), 3);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn disabled_remote_env_detection_skips_registry_and_lazy_probes() {
    let registry = SshConnectionRegistry::default();
    let (handle, counts, server) =
        fixture_in(Mode::DetectionDisabled, registry.clone(), None).await;
    let id = handle.connection_id();
    registry.mark_visible_terminal_ready(id);
    registry.ensure_remote_env_detection(id);
    registry.retry_remote_env_detection(id);
    assert!(!handle.remote_env_detection_running());
    assert_eq!(handle.ensure_remote_env().await, None);
    assert!(handle.ensure_command_channel().await.is_err());
    assert!(handle.open_command_stream(&mut Vec::new()).await.is_err());
    assert!(
        handle
            .execute_command("snapshot", Duration::from_secs(2), 8192)
            .await
            .is_err()
    );
    assert_eq!(
        handle.command_channel_state(),
        CommandChannelState::Disabled
    );
    assert!(handle.remote_env_diagnostics().is_none());
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    // An explicitly requested exec never negotiates a fallback or probes the host.
    let direct = handle
        .run_secret_command_capture("log", Duration::from_secs(2), 8192)
        .await
        .unwrap();
    assert_eq!(direct.stdout.as_slice(), b"answer\n");
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 1);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 0);
    assert_eq!(counts.shells.load(Ordering::SeqCst), 0);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn single_channel_connections_never_start_background_commands() {
    let registry = SshConnectionRegistry::default();
    let (handle, counts, server) = fixture_in(
        Mode::Exec,
        registry.clone(),
        Some(ConnectionConsumer::Terminal("single".into())),
    )
    .await;
    registry.mark_visible_terminal_ready(handle.connection_id());
    registry.ensure_remote_env_detection(handle.connection_id());
    assert!(matches!(
        handle.ensure_command_channel().await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    assert!(matches!(
        handle
            .execute_command("snapshot", Duration::from_secs(2), 8192)
            .await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    assert!(!handle.remote_env_detection_running());
    assert_eq!(handle.command_channel_state(), CommandChannelState::Unknown);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 0);
    assert_eq!(counts.shells.load(Ordering::SeqCst), 0);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn sampler_reports_the_exec_exit_after_both_shell_reads_close() {
    let (handle, counts, server) = fixture(Mode::Exec).await;
    handle.ensure_command_channel().await.unwrap();
    let diagnostics = crate::SshSamplerDiagnostics::default();
    let sampler = diagnostics.sampler(handle.clone());
    let timeout = Duration::from_secs(2);
    let mut shell = sampler.open_shell("", timeout).await.unwrap();
    let result = shell
        .sample_until("sample-close\n", "===END===", timeout, 8192)
        .await;
    assert!(matches!(
        result,
        Err(oxideterm_connection_monitor::ResourceSampleError::Failed(_))
    ));
    let failure = diagnostics.failure().unwrap();
    assert_eq!(failure.channel, Some(SshCommandChannel::Exec));
    assert_eq!(failure.failure, Some(crate::RemoteEnvFailure::Exit(7)));
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 1);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn sampler_does_not_reopen_spent_shells_after_exec_open_rejection() {
    let (handle, counts, server) = fixture(Mode::Exec).await;
    assert_eq!(
        handle.ensure_command_channel().await.unwrap(),
        SshCommandChannel::Exec
    );
    let diagnostics = crate::SshSamplerDiagnostics::default();
    let sampler = diagnostics.sampler(handle.clone());
    let timeout = Duration::from_secs(5);
    let mut shell = sampler.open_shell("", timeout).await.unwrap();
    let result = shell
        .sample_until("sample-close-and-refuse\n", "===END===", timeout, 8192)
        .await;
    assert!(matches!(
        result,
        Err(oxideterm_connection_monitor::ResourceSampleError::Failed(_))
    ));
    let report = diagnostics.failure().unwrap();
    assert_eq!(
        report
            .attempts
            .iter()
            .map(|(kind, probe)| (*kind, probe.stage, probe.failure))
            .collect::<Vec<_>>(),
        [(
            SshCommandChannel::Exec,
            crate::RemoteEnvStage::OpenChannel,
            crate::RemoteEnvFailure::Rejected
        )]
    );
    assert_eq!(counts.shells.load(Ordering::SeqCst), 2);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn fish_sampling_stops_when_the_exec_session_is_refused() {
    let (handle, counts, server) = fixture(Mode::FishExec).await;
    handle.ensure_command_channel().await.unwrap();
    let diagnostics = crate::SshSamplerDiagnostics::default();
    let sampler = diagnostics.sampler(handle.clone());
    let timeout = Duration::from_secs(5);
    let mut shell = sampler.open_shell("", timeout).await.unwrap();
    counts.refuse_open.store(true, Ordering::SeqCst);
    assert!(
        shell
            .sample_until("sample-next\n", "===END===", timeout, 8192)
            .await
            .is_err()
    );
    assert_eq!(
        diagnostics.failure().unwrap().attempts[0].1.failure,
        crate::RemoteEnvFailure::Rejected
    );
    assert_eq!(counts.shells.load(Ordering::SeqCst), 0);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn closed_overflow_during_detection_stops_before_the_business_command() {
    use crate::RemoteEnvStage::{DetectPlatform, ReadEnvironment};
    for (mode, stage) in [
        (Mode::OverflowPlatform, DetectPlatform),
        (Mode::OverflowEnvironment, ReadEnvironment),
    ] {
        let (handle, counts, server) = fixture(mode).await;
        assert_eq!(handle.ensure_remote_env().await, None);
        assert!(matches!(
            handle
                .execute_command("action", Duration::from_secs(2), 8192)
                .await,
            Err(SshTransportError::CommandChannelUnavailable)
        ));
        let diagnostics = handle.remote_env_diagnostics().unwrap();
        let [(SshCommandChannel::Shell, probe)] = diagnostics.attempts.as_slice() else {
            panic!("expected the failed environment command on the original shell");
        };
        assert_eq!(
            (probe.stage, probe.failure),
            (stage, crate::RemoteEnvFailure::OutputLimit)
        );
        assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
        assert_eq!(counts.shells.load(Ordering::SeqCst), 1);
        handle.clear_physical().await;
        server.abort();
    }
}

#[tokio::test]
async fn exec_detection_keeps_its_stage_and_only_retries_environment_on_request() {
    let registry = SshConnectionRegistry::default();
    let (handle, counts, server) = fixture_in(Mode::DetectExec, registry.clone(), None).await;
    assert!(
        handle
            .execute_command("snapshot", Duration::from_secs(2), 8192)
            .await
            .is_err()
    );
    assert!(handle.open_command_stream(&mut Vec::new()).await.is_err());
    assert_eq!(counts.probes.load(Ordering::SeqCst), 0);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    assert_eq!(handle.ensure_remote_env().await, None);
    let diagnostics = handle.remote_env_diagnostics().unwrap();
    let [(SshCommandChannel::Exec, probe)] = diagnostics.attempts.as_slice() else {
        panic!("expected the platform command to fail on Exec");
    };
    assert_eq!(
        (probe.stage, probe.failure),
        (
            crate::RemoteEnvStage::DetectPlatform,
            crate::RemoteEnvFailure::Unrecognized
        )
    );
    registry.ensure_remote_env_detection(handle.connection_id());
    assert_eq!(handle.ensure_remote_env().await, None);
    registry.retry_remote_env_detection(handle.connection_id());
    assert_eq!(handle.ensure_remote_env().await.unwrap().os_type, "Linux");
    assert_eq!(handle.remote_env_diagnostics(), None);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn shell_sampling_drains_overflow_before_the_next_sample() {
    let (handle, counts, server) = fixture(Mode::Shell).await;
    handle.ensure_command_channel().await.unwrap();
    let mut shell = handle
        .prepare_sampler("", Duration::from_secs(1), false, &[], &mut Vec::new())
        .await
        .unwrap()
        .unwrap();
    let result = shell
        .sample_until("sample-overflow\n", "===END===", Duration::from_secs(1), 64)
        .await;
    assert!(matches!(
        result,
        Err(SshTransportError::SampleOutputLimit {
            channel_reusable: true
        })
    ));
    assert_eq!(
        shell
            .sample_until("sample-next\n", "===END===", Duration::from_secs(1), 64)
            .await
            .unwrap(),
        "fresh\n===END===\n"
    );
    shell.close().await.unwrap();

    use oxideterm_connection_monitor::{ResourceSampleError, ResourceSampler};
    let mut sampler = handle.open_shell("", Duration::from_secs(1)).await.unwrap();
    assert!(matches!(
        sampler
            .sample_until("sample-overflow\n", "===END===", Duration::from_secs(1), 64)
            .await,
        Err(ResourceSampleError::OutputLimit {
            channel_reusable: true
        })
    ));
    assert_eq!(
        counts.payloads.load(Ordering::SeqCst),
        3,
        "overflow must not replay via PTY or exec"
    );
    sampler.close().await.unwrap();
    let mut unfinished = handle
        .prepare_sampler("", Duration::from_secs(1), false, &[], &mut Vec::new())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        unfinished
            .sample_until(
                "sample-unfinished\n",
                "===END===",
                Duration::from_millis(50),
                64
            )
            .await,
        Err(SshTransportError::SampleOutputLimit {
            channel_reusable: false
        })
    ));
    let mut replacement = handle
        .prepare_sampler("", Duration::from_secs(1), false, &[], &mut Vec::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        replacement
            .sample_until("sample-next\n", "===END===", Duration::from_secs(1), 64)
            .await
            .unwrap(),
        "fresh\n===END===\n"
    );
    replacement.close().await.unwrap();
    assert_eq!(counts.authentications.load(Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn stdin_capture_sends_the_payload_without_putting_it_on_the_command_line() {
    let (handle, counts, server) = fixture(Mode::StdinExec).await;
    let output = handle
        .run_command_capture_with_stdin(
            "business-browse",
            zeroize::Zeroizing::new(b"password\n".to_vec()),
            Duration::from_secs(2),
            8192,
        )
        .await
        .unwrap();
    // The fixture answers only after the payload arrives, so a write-after-read
    // implementation would time out instead of returning this output.
    assert_eq!(String::from_utf8_lossy(&output.stdout), "status\tready\n");
    assert_eq!(output.exit_code, Some(0));
    assert_eq!(counts.stdin.lock().unwrap().as_slice(), b"password\n");
    assert_eq!(
        counts.exec_command.lock().unwrap().as_str(),
        "business-browse"
    );
    counts.stdin.lock().unwrap().clear();
    let mut report = SshSnapshotDiagnostics::default();
    handle.ensure_command_channel().await.unwrap();
    let captured = handle
        .capture_host_input(
            "direct-input",
            Zeroizing::new(b"other\n".to_vec()),
            Duration::from_secs(2),
            8192,
            &mut report,
        )
        .await
        .unwrap();
    assert_eq!(report.channel, Some(SshCommandChannel::Exec));
    assert_eq!(&*counts.stdin.lock().unwrap(), b"other\n");
    assert_eq!(&*counts.exec_command.lock().unwrap(), "direct-input");
    assert_eq!(&*captured.stdout, b"status\tready\n");
    // This peer withholds its response until a newline. It still received
    // the mutation and must not be contacted a second time after timeout.
    counts.stdin.lock().unwrap().clear();
    let lost_reply = handle
        .capture_host_input(
            "mutate",
            Zeroizing::new(b"one-write".to_vec()),
            Duration::from_millis(500),
            8192,
            &mut report,
        )
        .await;
    assert!(matches!(
        lost_reply,
        Err(SshTransportError::CommandOutcomeUnknown)
    ));
    assert_eq!(report.failure, Some(crate::RemoteEnvFailure::Timeout));
    assert_eq!(&*counts.stdin.lock().unwrap(), b"one-write");
    handle.clear_physical().await;
    server.abort();
    let _ = server.await;
}

#[tokio::test]
async fn controlled_input_requires_a_clean_challenge_before_submitting_the_request() {
    for echo in [true, false] {
        let (handle, counts, server) = fixture(Mode::LoginPty).await;
        handle.ensure_command_channel().await.unwrap();
        counts.echo_challenge.store(echo, Ordering::SeqCst);
        let mut report = SshSnapshotDiagnostics::default();
        let payload = b"synthetic-input\nmulti\nline\0";
        let captured = handle
            .capture_host_input(
                "synthetic-command",
                Zeroizing::new(payload.to_vec()),
                Duration::from_secs(2),
                8192,
                &mut report,
            )
            .await;
        let channel = counts.payload_channels.lock().unwrap()[0];
        counts.wait_for_close(channel).await;
        assert_eq!(report.channel, Some(SshCommandChannel::PtyShell));
        assert_eq!(&*counts.stdin.lock().unwrap(), b"2\ryes\r2\ryes\r");
        assert!(!counts.exec_command.lock().unwrap().contains("synthetic-"));
        {
            let frames = counts.input_frames.lock().unwrap();
            if echo {
                assert!(matches!(
                    captured,
                    Err(SshTransportError::CommandChannelUnavailable)
                ));
                assert!(report.input_unverified);
                assert_eq!(frames.len(), 1, "only the harmless challenge may be sent");
                assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
            } else {
                let reply = captured.unwrap();
                assert_eq!(
                    &frames[1..],
                    &[b"synthetic-command".to_vec(), payload.to_vec()]
                );
                assert_eq!(counts.payloads.load(Ordering::SeqCst), 1);
                assert_eq!(&*reply.stdout, b"ok\n");
                assert_eq!(&*reply.stderr, b"diag");
                assert_eq!(reply.exit_code, Some(7));
                assert!(!report.input_unverified);
            }
        }
        handle.clear_physical().await;
        server.abort();
    }
}

#[tokio::test]
async fn host_action_keeps_the_selected_shell_and_never_replays_a_lost_reply() {
    let (handle, counts, server) = fixture(Mode::LoginShell).await;
    assert_eq!(
        handle.ensure_command_channel().await.unwrap(),
        SshCommandChannel::Shell
    );
    counts.refuse_shell.store(true, Ordering::SeqCst);
    assert!(
        handle
            .execute_command("action", Duration::from_secs(2), 8192)
            .await
            .is_err()
    );
    assert_eq!(counts.shells.load(Ordering::SeqCst), 2);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
    counts.refuse_shell.store(false, Ordering::SeqCst);
    let mut report = SshSnapshotDiagnostics::default();
    let result = handle
        .capture_snapshot_observed(
            None,
            "drop-response",
            Duration::from_secs(2),
            8192,
            &mut report,
        )
        .await;
    assert!(matches!(
        result,
        Err(SshTransportError::CommandOutcomeUnknown)
    ));
    assert_eq!(report.channel, Some(SshCommandChannel::Shell));
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 1);
    assert_eq!(&*counts.stdin.lock().unwrap(), b"2\ryes\r2\ryes\r");
    assert_eq!(
        handle.ensure_command_channel().await.unwrap(),
        SshCommandChannel::Shell
    );
    assert_eq!(counts.shells.load(Ordering::SeqCst), 3);
    assert_eq!(counts.probes.load(Ordering::SeqCst), 0);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn command_selection_preserves_results_and_caches_per_connection() {
    for (mode, expected) in [
        (Mode::Exec, SshCommandChannel::Exec),
        (Mode::Shell, SshCommandChannel::Shell),
        (Mode::Pty, SshCommandChannel::PtyShell),
    ] {
        let (handle, counts, server) = fixture(mode).await;
        assert_eq!(handle.ensure_command_channel().await.unwrap(), expected);
        for _ in 0..2 {
            let result = handle
                .execute_command("business-command", Duration::from_secs(2), 8192)
                .await
                .unwrap();
            assert_eq!(result.channel, expected);
            assert_eq!(result.output.exit_code, Some(7));
            assert!(!result.output.truncated);
            if mode == Mode::Pty {
                assert!(result.stderr_merged);
                assert_eq!(result.output.stdout, "answer\nwarning\n");
                assert_eq!(result.output.stderr, "");
            } else {
                assert!(!result.stderr_merged);
                assert_eq!(result.output.stdout, "answer\n");
                assert_eq!(result.output.stderr, "warning\n");
            }
        }
        assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
        assert_eq!(counts.payloads.load(Ordering::SeqCst), 2);
        if mode != Mode::Exec {
            let channels = counts.payload_channels.lock().unwrap();
            assert_ne!(
                channels[0], channels[1],
                "ordinary commands remain one-shot"
            );
        }
        assert_eq!(counts.authentications.load(Ordering::SeqCst), 1);
        handle.clear_physical().await;
        server.abort();
        let _ = server.await;
    }
}

#[tokio::test]
async fn snapshot_reuses_only_its_own_login_shell_and_restarts_the_idle_deadline() {
    let (handle, counts, server) = fixture(Mode::LoginShell).await;
    handle.ensure_command_channel().await.unwrap();
    let ports = SshSnapshotShell::new(Duration::from_secs(30));
    let logs = SshSnapshotShell::new(Duration::from_secs(30));
    let read = async |owner: &SshSnapshotShell| {
        owner
            .capture(&handle, "snapshot", Duration::from_secs(2), 8192)
            .await
            .unwrap()
    };
    let first = read(&ports).await;
    assert_eq!(first.stdout, "answer\n");
    assert_eq!(first.stderr, "warning\n");
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(20)).await;
    tokio::time::resume();
    read(&logs).await;
    read(&ports).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(12)).await;
    tokio::time::resume();
    let last = read(&ports).await;
    assert_eq!(last.stdout, "answer\n");
    let channels = counts.payload_channels.lock().unwrap().clone();
    assert_ne!(channels[0], channels[1]);
    assert_eq!(
        channels,
        [channels[0], channels[1], channels[0], channels[0]]
    );
    assert_eq!(*counts.stdin.lock().unwrap(), b"2\ryes\r".repeat(3));
    drop(logs);
    counts.wait_for_close(channels[1]).await;
    ports.set_idle_timeout(Duration::from_secs(15));
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(16)).await;
    tokio::time::resume();
    counts.wait_for_close(channels[0]).await;
    read(&ports).await;
    assert_ne!(counts.payload_channels.lock().unwrap()[4], channels[0]);
    assert_eq!(*counts.stdin.lock().unwrap(), b"2\ryes\r".repeat(4));
    let previous = counts.payload_channels.lock().unwrap()[4];
    let (replacement, other, other_server) = fixture(Mode::LoginShell).await;
    // Keep the old transport live so disconnection cannot masquerade as channel cleanup.
    let old_transport = handle.physical::<PooledSshConnection>().unwrap();
    handle.set_physical(replacement.physical::<PooledSshConnection>().unwrap());
    assert_eq!(handle.remote_env(), None);
    handle.set_remote_env(replacement.remote_env().unwrap());
    handle.ensure_command_channel().await.unwrap();
    read(&ports).await;
    counts.wait_for_close(previous).await;
    drop(old_transport);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 5);
    assert_eq!(other.payloads.load(Ordering::SeqCst), 1);
    assert_eq!(&*other.stdin.lock().unwrap(), b"2\ryes\r2\ryes\r");
    drop(ports);
    handle.clear_physical().await;
    replacement.clear_physical().await;
    other_server.abort();
    server.abort();
}

#[tokio::test]
async fn snapshot_cancel_and_timeout_close_the_pty_without_replaying_the_command() {
    let (handle, counts, server) = fixture(Mode::LoginPty).await;
    handle.ensure_command_channel().await.unwrap();
    let shell = SshSnapshotShell::new(Duration::from_secs(30));
    let timeout = Duration::from_secs(1);
    let mut report = SshSnapshotDiagnostics::default();
    let output = handle
        .capture_snapshot_observed(Some(&shell), "snapshot", timeout, 8192, &mut report)
        .await
        .unwrap();
    assert_eq!(output.stdout, "answer\nwarning\n");
    assert_eq!(report.channel, Some(SshCommandChannel::PtyShell));
    assert!(
        report.attempts.is_empty(),
        "a successful fallback clears the failed alternatives"
    );
    tokio::select! {
        _ = counts.selected.notified() => {}
        _ = shell.capture(&handle, "withhold-response", timeout, 8192) => panic!("expected a pending command"),
    }
    let cancelled = counts.payload_channels.lock().unwrap()[0];
    counts.wait_for_close(cancelled).await;
    assert!(matches!(
        handle
            .capture_snapshot_observed(
                Some(&shell),
                "withhold-response",
                timeout,
                8192,
                &mut report
            )
            .await,
        Err(SshTransportError::CommandOutcomeUnknown)
    ));
    assert_eq!(
        (report.channel, report.failure),
        (
            Some(SshCommandChannel::PtyShell),
            Some(crate::RemoteEnvFailure::Timeout)
        )
    );
    let channels = counts.payload_channels.lock().unwrap().clone();
    assert_eq!(channels, [cancelled, cancelled, channels[2]]);
    assert_ne!(channels[2], cancelled);
    counts.wait_for_close(channels[2]).await;
    assert_eq!(
        handle.ensure_command_channel().await.unwrap(),
        SshCommandChannel::PtyShell
    );
    assert_eq!(counts.probes.load(Ordering::SeqCst), 0);
    assert_eq!(counts.shells.load(Ordering::SeqCst), 4);
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn shell_login_waits_for_progress_and_only_retries_the_marker() {
    let (handle, counts, server) = fixture(Mode::Connecting).await;
    let mut report = ProbeCapture::default();
    let pooled = handle.sampling_transport().unwrap();
    let opened = handle.open_command_shell(
        &pooled,
        "initialize\n",
        false,
        Duration::from_secs(2),
        None,
        &mut report,
    );
    let gateway = async {
        counts.selected.notified().await;
        let (peer, id) = counts.progress.lock().unwrap().take().unwrap();
        for n in 1..=4 {
            peer.data(id, format!("\rConnecting {n}").into_bytes())
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        // A fixed one-second delay would already have sent a command.
        assert_eq!(&*counts.stdin.lock().unwrap(), b"2\ryes\r");
        peer.data(id, b"\r\x1b[2Kready$ ".to_vec()).await.unwrap();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(13), async {
        tokio::join!(opened, gateway)
    })
    .await
    .unwrap();
    assert!(matches!(
        result,
        Err(SshTransportError::ShellReadiness(
            crate::RemoteEnvFailure::Timeout
        ))
    ));
    assert_eq!(report.stage, crate::RemoteEnvStage::WaitForShell);
    report.observe(&ChannelMsg::Data {
        data: b"\r\n2Next prompt>".to_vec().into(),
    });
    assert_eq!(report.finish().last_line(), Some("•Next prompt>"));
    let mut echo = ProbeCapture::for_connection(&handle);
    echo.observe(&ChannelMsg::Data {
        data: b"2Next prompt>".to_vec().into(),
    });
    assert_eq!(echo.finish().last_line(), Some("[REDACTED]"));
    // Neither the selected account nor the initialization script may be replayed.
    {
        let sent = counts.stdin.lock().unwrap();
        let commands = std::str::from_utf8(&sent)
            .unwrap()
            .strip_prefix("2\ryes\r")
            .unwrap();
        let markers: Vec<_> = commands.lines().collect();
        assert_eq!(markers.len(), 3);
        assert!(
            markers
                .iter()
                .all(|line| line.starts_with("echo __OXIDE_PROBE_"))
        );
        assert_eq!(markers.into_iter().collect::<HashSet<_>>().len(), 3);
    }
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn shell_login_continuous_output_times_out_without_sending_commands() {
    let (handle, counts, server) = fixture(Mode::Connecting).await;
    let mut report = ProbeCapture::default();
    let pooled = handle.sampling_transport().unwrap();
    let opened =
        handle.open_command_shell(&pooled, "", true, Duration::from_secs(2), None, &mut report);
    let start = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(18), async {
        tokio::select! {
            result = opened => result,
            _ = async {
                counts.selected.notified().await;
                let (peer, id) = counts.progress.lock().unwrap().take().unwrap();
                let mut ticks = 0;
                loop {
                    ticks += 1;
                    let progress = format!("\rConnecting {} token=private-example", ".".repeat(ticks));
                    peer.extended_data(id, 1, progress.into_bytes()).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
            } => unreachable!()
        }
    }).await.unwrap();
    assert!(matches!(
        result,
        Err(SshTransportError::ShellReadiness(
            crate::RemoteEnvFailure::Timeout
        ))
    ));
    let failure = report.finish();
    assert_eq!(failure.stage, crate::RemoteEnvStage::WaitForStableOutput);
    assert!(
        start.elapsed() >= Duration::from_secs(15),
        "the short channel-open timeout must not cut settling short"
    );
    let progress = failure
        .last_line()
        .unwrap()
        .strip_prefix("Connecting ")
        .unwrap()
        .strip_suffix(" token=[REDACTED]")
        .unwrap();
    assert!(
        progress.len() > 1 && progress.bytes().all(|b| b == b'.'),
        "show the updated progress, not the first line"
    );
    assert_eq!(&*counts.stdin.lock().unwrap(), b"2\ryes\r");
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn shell_login_stops_before_credentials_and_reports_the_blocked_step() {
    use crate::{RemoteEnvFailure::CredentialRequired, RemoteEnvStage::LoginAction};
    use oxideterm_connection_monitor::{ProfilerFailure, ProfilerRegistry, ProfilerState};
    let (handle, counts, server) = fixture(Mode::Credential).await;
    assert_eq!(handle.ensure_remote_env().await, None);
    let report = handle.remote_env_diagnostics().unwrap();
    let [(SshCommandChannel::Shell, probe)] = report.attempts.as_slice() else {
        panic!("the credential step must stop before PTY or Exec");
    };
    assert_eq!(
        (probe.stage, probe.failure),
        (LoginAction(2), CredentialRequired)
    );
    assert_eq!(
        handle.command_channel_state(),
        CommandChannelState::NeedsConfirmation
    );

    assert!(matches!(
        handle.ensure_command_channel().await,
        Err(SshTransportError::LoginAction(CredentialRequired))
    ));
    let attempts = handle.command_channel_failures();
    let methods: Vec<_> = attempts
        .iter()
        .map(|(channel, probe)| (*channel, probe.stage))
        .collect();
    assert_eq!(methods, [(SshCommandChannel::Shell, LoginAction(2))]);

    let shell = SshSnapshotShell::new(Duration::from_secs(30));
    let mut snapshot = SshSnapshotDiagnostics::default();
    assert!(matches!(
        handle
            .capture_snapshot_observed(
                Some(&shell),
                "snapshot",
                Duration::from_secs(1),
                8192,
                &mut snapshot
            )
            .await,
        Err(SshTransportError::LoginAction(CredentialRequired))
    ));
    assert_eq!(
        snapshot
            .attempts
            .iter()
            .map(|(channel, probe)| (*channel, probe.stage))
            .collect::<Vec<_>>(),
        methods,
    );
    assert_eq!(snapshot.attempts[0].1.failure, CredentialRequired);
    assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);

    let diagnostics = crate::SshSamplerDiagnostics::default();
    let profiler = ProfilerRegistry::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    // Count exactly one sampler here. The default container worker races the
    // metrics worker on an independent shell and can publish the first update.
    profiler.start_with_sampler_on_config(
        "profile",
        diagnostics.sampler(handle.clone()),
        "Linux",
        oxideterm_connection_monitor::ResourceSamplingConfig {
            containers: false,
            ..Default::default()
        },
        Some(tx),
        tokio::runtime::Handle::current(),
    );
    tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        profiler.failure("profile"),
        Some(ProfilerFailure::CredentialRequired)
    );
    assert_eq!(profiler.state("profile"), Some(ProfilerState::Degraded));
    let report = diagnostics.failure().unwrap();
    assert_eq!(
        report
            .attempts
            .iter()
            .map(|(channel, probe)| (*channel, probe.stage, probe.failure))
            .collect::<Vec<_>>(),
        [(SshCommandChannel::Shell, LoginAction(2), CredentialRequired)]
    );
    profiler.stop("profile");
    // A round trip guarantees that previously queued SSH writes reached the peer.
    let channel = handle.open_session_channel().await.unwrap();
    assert_eq!(&*counts.stdin.lock().unwrap(), b"2\r");
    assert_eq!(counts.probes.load(Ordering::SeqCst), 0);
    channel.close().await.unwrap();
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn shell_login_requires_fresh_prompts_and_reports_each_timeout() {
    let (handle, counts, server) = fixture(Mode::ChangedMenu).await;
    assert!(matches!(
        handle.ensure_command_channel().await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    let attempts = handle.command_channel_failures();
    let stages: Vec<_> = attempts
        .iter()
        .map(|(channel, probe)| (*channel, probe.stage, probe.failure, probe.last_line()))
        .collect();
    assert_eq!(
        stages,
        [SshCommandChannel::Shell, SshCommandChannel::PtyShell].map(|channel| (
            channel,
            crate::RemoteEnvStage::LoginAction(2),
            crate::RemoteEnvFailure::Timeout,
            Some("New menu token=[REDACTED]")
        ))
    );
    assert_eq!(&*counts.stdin.lock().unwrap(), b"2\r2\r");
    let mut echo = ProbeCapture::for_connection(&handle);
    echo.observe(&ChannelMsg::Data {
        data: b"2Next prompt> ".to_vec().into(),
    });
    assert_eq!(echo.finish().last_line(), Some("•Next prompt>"));
    handle.clear_physical().await;
    server.abort();
}

#[tokio::test]
async fn channel_selection_requires_real_probe_output_and_reuses_physical_cache() {
    for (mode, expected) in [
        (Mode::Exec, SshCommandChannel::Exec),
        (Mode::Shell, SshCommandChannel::Shell),
        (Mode::Pty, SshCommandChannel::PtyShell),
        (Mode::SilentExec, SshCommandChannel::Shell),
        (Mode::WrongExec, SshCommandChannel::Shell),
    ] {
        let (handle, counts, server) = fixture(mode).await;
        assert_eq!(handle.ensure_command_channel().await.unwrap(), expected);
        assert_eq!(handle.ensure_command_channel().await.unwrap(), expected);
        assert_eq!(counts.probes.load(Ordering::SeqCst), 1);
        assert_eq!(counts.payloads.load(Ordering::SeqCst), 0);
        assert_eq!(counts.authentications.load(Ordering::SeqCst), 1);
        if mode == Mode::Exec {
            let pooled = handle.physical::<PooledSshConnection>().unwrap();
            pooled
                .target
                .disconnect(russh::Disconnect::ByApplication, "done", "en")
                .await
                .unwrap();
            timeout(Duration::from_secs(2), async {
                while !pooled.target.is_closed() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            assert_eq!(handle.command_channel_state(), CommandChannelState::Unknown);
            assert!(handle.ensure_command_channel().await.is_err());
        }
        handle.clear_physical().await;
        assert!(matches!(
            handle.ensure_command_channel().await,
            Err(SshTransportError::ConnectionFailed(_))
        ));
        server.abort();
        let _ = server.await;
    }
}

#[tokio::test]
async fn command_read_failure_never_replays_payload() {
    for mode in [Mode::Exec, Mode::Shell, Mode::Pty] {
        for payload in ["drop-response", "withhold-response"] {
            let (handle, counts, server) = fixture(mode).await;
            handle.ensure_command_channel().await.unwrap();
            let result = handle
                .execute_command(payload, Duration::from_secs(1), 8192)
                .await;
            assert!(matches!(
                result,
                Err(SshTransportError::CommandOutcomeUnknown)
            ));
            assert_eq!(counts.payloads.load(Ordering::SeqCst), 1);
            handle.clear_physical().await;
            server.abort();
            let _ = server.await;
        }
    }
}

#[test]
fn framed_capture_drains_truncated_output_until_real_status() {
    let mut capture = FramedCapture::new("begin".into(), "end".into(), 5, true, false);
    capture.data(b"echo begin end:9\r\nbeg");
    capture.data(b"in\r\n");
    for chunk in "abcdefghij".repeat(2000).as_bytes().chunks(13) {
        capture.data(chunk);
    }
    capture.data(b"\r\n\r\nend:");
    capture.data(b"23\r\nignored");
    let output = capture.finish();
    assert_eq!(output.stdout, "abcde");
    assert_eq!(output.exit_code, Some(23));
    assert!(output.truncated);
}

#[cfg(unix)]
#[test]
fn unix_frame_executes_quoted_payload_once_and_preserves_exit() {
    let begin = "__BEGIN_TEST__";
    let end = "__DONE_TEST__";
    let script = framed_script(
        "printf \"single'quote\\n\"; printf 'failure\\n' >&2; exit 9",
        begin,
        end,
        false,
        false,
    );
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(script.as_str())
        .output()
        .unwrap();
    let mut capture = FramedCapture::new(begin.into(), end.into(), 8192, false, false);
    capture.data(&output.stdout);
    capture.stderr_data(&output.stderr);
    let output = capture.finish();
    assert_eq!(output.stdout, "single'quote\n");
    assert_eq!(output.stderr, "failure\n");
    assert_eq!(output.exit_code, Some(9));
}

#[tokio::test]
async fn command_cache_is_discarded_when_physical_transport_is_replaced() {
    let (handle, first_counts, first_server) = fixture(Mode::Exec).await;
    handle.ensure_command_channel().await.unwrap();
    assert_eq!(
        handle
            .execute_command("business-command", Duration::from_secs(2), 8192)
            .await
            .unwrap()
            .channel,
        SshCommandChannel::Exec
    );
    let (replacement, replacement_counts, replacement_server) = fixture(Mode::Pty).await;
    let expected = handle.transport_identity().unwrap();
    let mut report = SshSnapshotDiagnostics::default();
    let queued = handle.capture_command_observed(
        None,
        Some(&expected),
        "business-command",
        Duration::from_secs(2),
        8192,
        &mut report,
    );
    let retired = handle.physical::<PooledSshConnection>().unwrap();
    let lifetime = handle.lifetime_for_transport(&retired).unwrap();
    handle.set_physical(replacement.physical::<PooledSshConnection>().unwrap());
    assert!(lifetime.is_cancelled());
    assert!(handle.lifetime_for_transport(&retired).is_none());
    assert_eq!(handle.command_channel_state(), CommandChannelState::Unknown);
    handle.set_remote_env(replacement.remote_env().unwrap());
    assert!(matches!(
        queued.await,
        Err(SshTransportError::CommandChannelUnavailable)
    ));
    assert_eq!(replacement_counts.payloads.load(Ordering::SeqCst), 0);
    handle.ensure_command_channel().await.unwrap();
    assert_eq!(
        handle
            .execute_command("business-command", Duration::from_secs(2), 8192)
            .await
            .unwrap()
            .channel,
        SshCommandChannel::PtyShell
    );
    assert_eq!(first_counts.payloads.load(Ordering::SeqCst), 1);
    assert_eq!(replacement_counts.payloads.load(Ordering::SeqCst), 1);
    assert_eq!(replacement_counts.probes.load(Ordering::SeqCst), 1);
    handle.clear_physical().await;
    replacement.clear_physical().await;
    first_server.abort();
    replacement_server.abort();
    let _ = first_server.await;
    let _ = replacement_server.await;
}

#[test]
fn frame_separator_preserves_payload_carriage_return() {
    let mut unix = FramedCapture::new("begin".into(), "end".into(), 8192, false, false);
    unix.data(b"begin\npayload\r\nend:0\n");
    assert_eq!(unix.finish().stdout, "payload\r");
    let mut windows = FramedCapture::new("begin".into(), "end".into(), 8192, false, true);
    windows.data(b"begin\r\npayload\r\nend:0\r\n");
    assert_eq!(windows.finish().stdout, "payload");
}

#[test]
fn command_debug_omits_remote_output() {
    let result = SshCommandExecution {
        channel: SshCommandChannel::Exec,
        stderr_merged: false,
        output: SshCommandOutput {
            stdout: "synthetic-secret-output".into(),
            stderr: "synthetic-private-error".into(),
            exit_code: Some(1),
            truncated: false,
        },
    };
    let debug = format!("{result:?}");
    assert!(!debug.contains("synthetic-secret-output"));
    assert!(!debug.contains("synthetic-private-error"));
}
