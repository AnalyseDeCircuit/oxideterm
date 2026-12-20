use oxideterm_ssh::SshConfig;
use russh::{Channel, ChannelId, Pty, server};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::runtime::Runtime;

type PtyGate = tokio::sync::oneshot::Sender<tokio::sync::oneshot::Sender<()>>;

struct Peer {
    hold_pty: crossbeam_channel::Receiver<PtyGate>,
    closed: crossbeam_channel::Sender<ChannelId>,
    ready: crossbeam_channel::Sender<(server::Handle, ChannelId)>,
    input: crossbeam_channel::Sender<(Vec<u8>, Instant)>,
    resize: crossbeam_channel::Sender<(u32, u32)>,
    forwards: std::collections::HashSet<ChannelId>,
    auth_delay: Duration,
    refuse: Option<&'static str>,
    #[cfg(target_os = "macos")]
    sessions: std::collections::HashMap<ChannelId, Channel<server::Msg>>,
    #[cfg(target_os = "macos")]
    subsystems: std::collections::HashSet<ChannelId>,
    #[cfg(target_os = "macos")]
    subsystem_tasks: tokio::task::JoinSet<()>,
}
impl server::Handler for Peer {
    type Error = russh::Error;
    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        if !self.auth_delay.is_zero() {
            tokio::time::sleep(self.auth_delay).await;
        }
        Ok(if user == "parser-test" && password == "fixture" {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
    }
    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        #[cfg(target_os = "macos")]
        self.sessions.insert(channel.id(), channel);
        #[cfg(not(target_os = "macos"))]
        drop(channel);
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
        if let Ok(gate) = self.hold_pty.try_recv() {
            let (resume, wait) = tokio::sync::oneshot::channel();
            let _ = gate.send(resume);
            let _ = wait.await;
        }
        if self.refuse == Some("pty") {
            session.channel_failure(channel)
        } else {
            session.channel_success(channel)
        }
    }
    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let _ = self.closed.send(channel);
        Ok(())
    }
    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        #[cfg(target_os = "macos")]
        self.sessions.remove(&channel);
        if self.refuse == Some("shell") {
            return session.channel_failure(channel);
        }
        // A PTY server may announce flow control before acknowledging the shell.
        session.xon_xoff_request(channel, true)?;
        session.channel_success(channel)?;
        self.ready.send((session.handle(), channel)).unwrap();
        Ok(())
    }
    async fn window_change_request(
        &mut self,
        _: ChannelId,
        cols: u32,
        rows: u32,
        _: u32,
        _: u32,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let _ = self.resize.send((cols, rows));
        Ok(())
    }
    #[cfg(target_os = "macos")]
    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            return session.channel_failure(channel);
        }
        // Exercise the installed OpenSSH subsystem, including its real file I/O.
        let mut child = tokio::process::Command::new("/usr/libexec/sftp-server")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("macOS OpenSSH SFTP server");
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let stream = self.sessions.remove(&channel).unwrap().into_stream();
        let (mut reader, mut writer) = tokio::io::split(stream);
        self.subsystems.insert(channel);
        session.channel_success(channel)?;
        self.subsystem_tasks.spawn(async move {
            tokio::select! {
                _ = tokio::io::copy(&mut reader, &mut input) => {}
                _ = tokio::io::copy(&mut output, &mut writer) => {}
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
        });
        Ok(())
    }
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        _: &str,
        _: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.forwards.insert(channel.id());
        reply.accept().await;
        Ok(())
    }
    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        #[cfg(target_os = "macos")]
        if self.subsystems.contains(&channel) {
            return Ok(());
        }
        if self.forwards.contains(&channel) {
            session.data(channel, data.to_vec())?;
        } else {
            let _ = self.input.send((data.to_vec(), Instant::now()));
        }
        Ok(())
    }
}

pub struct SshPeer {
    #[allow(dead_code)]
    pub hold_pty: crossbeam_channel::Sender<PtyGate>,
    #[allow(dead_code)]
    pub closed: crossbeam_channel::Receiver<ChannelId>,
    pub runtime: Arc<Runtime>,
    pub config: Option<SshConfig>,
    pub registry: oxideterm_ssh::SshConnectionRegistry,
    pub ready: crossbeam_channel::Receiver<(server::Handle, ChannelId)>,
    pub input: crossbeam_channel::Receiver<(Vec<u8>, Instant)>,
    // The shared fixture is also compiled by domain suites that do not bridge a real PTY.
    #[allow(dead_code)]
    pub resize: crossbeam_channel::Receiver<(u32, u32)>,
    task: tokio::task::JoinHandle<()>,
}
impl SshPeer {
    pub fn new() -> Self {
        Self::with_auth_delay(Duration::ZERO)
    }
    pub fn with_auth_delay(auth_delay: Duration) -> Self {
        Self::with_requests(auth_delay, None)
    }
    pub fn with_requests(auth_delay: Duration, refuse: Option<&'static str>) -> Self {
        Self::with_server_config(auth_delay, refuse, server::Config::default())
    }
    pub fn with_server_config(
        auth_delay: Duration,
        refuse: Option<&'static str>,
        config: server::Config,
    ) -> Self {
        let runtime = Arc::new(Runtime::new().unwrap());
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let key =
            russh::keys::PrivateKey::random(&mut rand10::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap();
        let fingerprint = key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        let config = Arc::new(server::Config {
            keys: vec![key],
            auth_rejection_time: Duration::ZERO,
            ..config
        });
        let (closed_tx, closed) = crossbeam_channel::unbounded();
        let (hold_pty, pty_gate) = crossbeam_channel::unbounded();
        let (ready_tx, ready_rx) = crossbeam_channel::unbounded();
        let (input_tx, input) = crossbeam_channel::unbounded();
        let (resize_tx, resize) = crossbeam_channel::unbounded();
        let server = runtime.spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            // Startup-cancellation tests can close before key exchange finishes.
            if let Ok(session) = server::run_stream(
                config,
                socket,
                Peer {
                    closed: closed_tx,
                    hold_pty: pty_gate,
                    ready: ready_tx,
                    input: input_tx,
                    resize: resize_tx,
                    forwards: Default::default(),
                    auth_delay,
                    refuse,
                    #[cfg(target_os = "macos")]
                    sessions: Default::default(),
                    #[cfg(target_os = "macos")]
                    subsystems: Default::default(),
                    #[cfg(target_os = "macos")]
                    subsystem_tasks: tokio::task::JoinSet::new(),
                },
            )
            .await
            {
                let _ = session.await;
            }
        });
        let mut config = SshConfig::password("127.0.0.1", port, "parser-test", "fixture");
        config.strict_host_key_checking = false;
        config.trust_host_key = Some(false);
        config.expected_host_key_fingerprint = Some(fingerprint);
        let registry = oxideterm_ssh::SshConnectionRegistry::new(Default::default());
        registry.set_task_runtime(runtime.handle().clone());
        Self {
            hold_pty,
            closed,
            runtime,
            config: Some(config),
            registry,
            ready: ready_rx,
            input,
            resize,
            task: server,
        }
    }
    pub fn stop(&self) {
        self.task.abort();
    }
}
impl Drop for SshPeer {
    fn drop(&mut self) {
        self.stop();
    }
}
