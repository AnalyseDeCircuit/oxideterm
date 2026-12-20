// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    backed::{BackedReader, BackedWriter, PendingWrite},
    crypto::{
        CLIENT_SERVER_NONCE_MSB, EPOCH_SALT_BYTES, EtCrypto, SERVER_CLIENT_NONCE_MSB,
        connection_proof, verify_reset_decision_proof,
    },
    forwarding::{ForwardUpdate, PortForwardManager},
    proto::{
        self, CatchupBuffer, ConnectAuth, ConnectRequest, ConnectResponse, ConnectStatus,
        EtPacketType, InitialPayload, InitialResponse, MAX_CATCHUP_BYTES, MAX_HANDSHAKE_BYTES,
        Packet, SequenceHeader, TerminalBuffer, TerminalCommand, TerminalExitStatus, TerminalInfo,
        TerminalPacketType, malformed, read_proto, write_proto,
    },
};
use oxideterm_et::{
    EtConnectionState, EtIpFamily, EtSessionCredentials, EtShutdownOutcome,
    wire::{self, Event, Request},
};
use std::{collections::VecDeque, io, time::Duration};
use tokio::{
    net::{TcpStream, lookup_host},
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const PING_INTERVAL: Duration = Duration::from_secs(5);
const KILL_TIMEOUT: Duration = Duration::from_secs(5);
const KILL_ACK: &[u8] = b"ET_SESSION_KILLED_V1";
const INPUT_QUEUE_BYTES: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum EtClientError {
    #[error("Invalid ET helper start request")]
    InvalidStart,
    #[error("etserver rejected the session credentials")]
    InvalidKey,
    #[error("etserver uses an incompatible ET protocol version")]
    Incompatible,
    #[error("etserver did not authenticate the ET connection")]
    InvalidProof,
    #[error("etserver declined terminal or tunnel initialization")]
    InitialRejected,
    #[error("ET session history cannot be resumed")]
    Recovery,
    #[error("Invalid ET protocol message")]
    Protocol,
    #[error("ET helper pipe closed")]
    PipeClosed,
}

pub struct EtClient {
    host: String,
    port: u16,
    family: EtIpFamily,
    credentials: EtSessionCredentials,
    initial: Option<InitialPayload>,
    resize: (u16, u16),
    resize_pending: bool,
    opened: bool,
    initialized: bool,
    reader: BackedReader,
    writer: BackedWriter,
    forward: PortForwardManager,
    events: VecDeque<Event>,
    input: VecDeque<Zeroizing<Vec<u8>>>,
    input_bytes: usize,
}

impl EtClient {
    pub fn new(start: Request, cancel: &CancellationToken) -> Result<Self, EtClientError> {
        let Request::Start {
            version: wire::PROTOCOL_VERSION,
            host,
            port,
            ip_family,
            columns,
            rows,
            client_id,
            passkey,
            disconnect_timeout_secs,
            local_tunnels,
            reverse_tunnels,
            env,
            jumphost,
        } = start
        else {
            return Err(EtClientError::InvalidStart);
        };
        if host.is_empty()
            || host.chars().any(|c| c.is_control() || c.is_whitespace())
            || port == 0
            || columns == 0
            || rows == 0
        {
            return Err(EtClientError::InvalidStart);
        }
        let credentials = EtSessionCredentials::new(client_id, passkey)
            .map_err(|_| EtClientError::InvalidStart)?;
        let forward = PortForwardManager::new(local_tunnels, reverse_tunnels, cancel)
            .map_err(|_| EtClientError::InvalidStart)?;
        let initial = InitialPayload {
            jumphost: Some(jumphost),
            reversetunnels: forward.reverse_requests(),
            environmentvariables: env,
            no_pty: None,
            command: None,
            supports_exit_status: Some(true),
            no_shell: None,
            disconnect_timeout_seconds: disconnect_timeout_secs
                .map(i32::try_from)
                .transpose()
                .map_err(|_| EtClientError::InvalidStart)?,
            x11: None,
        };
        let key = credentials
            .passkey()
            .as_bytes()
            .try_into()
            .map_err(|_| EtClientError::InvalidStart)?;
        let reader = BackedReader::new(EtCrypto::new(key, SERVER_CLIENT_NONCE_MSB));
        let writer = BackedWriter::new(EtCrypto::new(key, CLIENT_SERVER_NONCE_MSB));
        Ok(Self {
            host,
            port,
            family: ip_family,
            credentials,
            initial: Some(initial),
            resize: (columns, rows),
            resize_pending: true,
            opened: false,
            initialized: false,
            reader,
            writer,
            forward,
            events: VecDeque::new(),
            input: VecDeque::new(),
            input_bytes: 0,
        })
    }

    pub async fn run(
        mut self,
        mut requests: mpsc::Receiver<Request>,
        mut shutdown: watch::Receiver<Option<bool>>,
        events: mpsc::Sender<Event>,
        cancel: CancellationToken,
    ) -> Result<(), EtClientError> {
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            result = self.run_session(&mut requests, &mut shutdown, &events) => Some(result),
        };
        let closed_tunnels = self.forward.shutdown().await;
        let Some(result) = result else {
            return Ok(());
        };
        if result.is_err() {
            self.state(EtConnectionState::Interrupted);
        }
        self.events.extend(closed_tunnels);
        if let Ok(outcome) = result {
            self.events.push_back(Event::Closed(outcome));
        }
        for event in self.events {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(()),
                result = events.send(event) => { result.map_err(|_| EtClientError::PipeClosed)?; }
            }
        }
        result.map(|_| ())
    }

    async fn run_session(
        &mut self,
        requests: &mut mpsc::Receiver<Request>,
        shutdown: &mut watch::Receiver<Option<bool>>,
        events: &mpsc::Sender<Event>,
    ) -> Result<EtShutdownOutcome, EtClientError> {
        self.state(EtConnectionState::Connecting);
        let mut dial_at = Instant::now();
        let mut backoff = Duration::from_millis(250);
        let initial_deadline = Instant::now() + Duration::from_secs(60);
        let mut kill_deadline = None;
        loop {
            let result = {
                // Leave the TCP attempt alive while stdio accepts input and emits state.
                let attempt = async {
                    sleep_until(dial_at).await;
                    timeout(
                        IO_TIMEOUT,
                        connect(&self.host, self.port, self.family, &self.credentials),
                    )
                    .await
                };
                tokio::pin!(attempt);
                loop {
                    tokio::select! {
                        result = &mut attempt => break result,
                        kill_remote = shutdown_signal(shutdown), if kill_deadline.is_none() => {
                            if !kill_remote { return Ok(EtShutdownOutcome::Detached); }
                            kill_deadline = Some(Instant::now() + KILL_TIMEOUT);
                        }
                        _ = deadline(kill_deadline) => return Ok(EtShutdownOutcome::TimedOut),
                        _ = sleep_until(initial_deadline), if !self.initialized => return Err(EtClientError::Recovery),
                        event = events.reserve(), if !self.events.is_empty() => {
                            event.map_err(|_| EtClientError::PipeClosed)?.send(self.events.pop_front().unwrap());
                        }
                        request = requests.recv(), if self.input_bytes < INPUT_QUEUE_BYTES && kill_deadline.is_none() => {
                            accept_request(request, &mut self.input, &mut self.input_bytes, &mut self.resize, &mut self.resize_pending)?;
                        }
                    }
                }
            };
            let (mut stream, status, salt) = match result {
                Ok(Ok(Some(connected))) => connected,
                Ok(Err(error)) => return Err(error),
                Ok(Ok(None)) | Err(_) => {
                    dial_at = Instant::now() + backoff;
                    backoff = (backoff * 2).min(Duration::from_secs(5));
                    continue;
                }
            };
            let setup = async {
                match status {
                    ConnectStatus::NewClient if !self.opened && salt.is_none() => {
                        self.opened = true;
                    }
                    ConnectStatus::ReturningClient => {
                        self.opened = true;
                        self.recover(&mut stream, salt.as_ref()).await?;
                    }
                    _ => return Err(malformed()),
                }
                if let Some(initial) = self.initial.take()
                    && !self.initialized
                {
                    let payload = Packet::message(EtPacketType::InitialPayload, &initial);
                    drop(initial);
                    self.writer.write(&mut stream, payload).await?;
                }
                Ok::<_, io::Error>(())
            };
            let setup_result = {
                let setup = timeout(IO_TIMEOUT, setup);
                tokio::pin!(setup);
                loop {
                    tokio::select! {
                        result = &mut setup => break result,
                        kill_remote = shutdown_signal(shutdown), if kill_deadline.is_none() => {
                            if !kill_remote { return Ok(EtShutdownOutcome::Detached); }
                            kill_deadline = Some(Instant::now() + KILL_TIMEOUT);
                        }
                        _ = deadline(kill_deadline) => return Ok(EtShutdownOutcome::TimedOut),
                    }
                }
            };
            match setup_result {
                Ok(Ok(())) => {}
                Ok(Err(e)) if e.kind() == io::ErrorKind::InvalidData => {
                    return Err(EtClientError::Recovery);
                }
                _ => {
                    self.state(EtConnectionState::Reconnecting);
                    dial_at = Instant::now() + backoff;
                    backoff = (backoff * 2).min(Duration::from_secs(5));
                    continue;
                }
            }
            if self.initialized {
                self.state(EtConnectionState::Connected);
            }
            match self
                .connected(stream, requests, shutdown, events, &mut kill_deadline)
                .await?
            {
                Some(outcome) => return Ok(outcome),
                None => {
                    self.state(EtConnectionState::Reconnecting);
                    dial_at = Instant::now() + Duration::from_millis(250);
                    backoff = Duration::from_millis(500);
                }
            }
        }
    }

    async fn recover(
        &mut self,
        stream: &mut TcpStream,
        salt: Option<&[u8; EPOCH_SALT_BYTES]>,
    ) -> io::Result<()> {
        let header = SequenceHeader {
            sequence_number: Some(if salt.is_some() {
                0
            } else {
                self.reader.sequence()
            }),
            reset: salt.map(|_| true),
            reset_salt: salt.map(|salt| salt.to_vec()),
        };
        write_proto(stream, &header, MAX_HANDSHAKE_BYTES).await?;
        let peer: SequenceHeader = read_proto(stream, MAX_HANDSHAKE_BYTES).await?;
        if let Some(salt) = salt {
            if peer.reset != Some(true)
                || peer.sequence_number.unwrap_or(0) != 0
                || peer.reset_salt.as_deref() != Some(salt.as_slice())
            {
                return Err(malformed());
            }
            write_proto(stream, &CatchupBuffer::default(), MAX_CATCHUP_BYTES).await?;
            let peer: CatchupBuffer = read_proto(stream, MAX_CATCHUP_BYTES).await?;
            if !peer.buffer.is_empty() {
                return Err(malformed());
            }
            self.reader.reset(salt);
            self.writer.reset(salt);
            self.resize_pending = true;
            if !std::mem::replace(&mut self.initialized, true) {
                self.events.extend(self.forward.bind_local().await);
            }
            self.state(EtConnectionState::Interrupted);
            self.events.extend(self.forward.reset());
        } else {
            if peer.reset == Some(true)
                || peer
                    .reset_salt
                    .as_ref()
                    .is_some_and(|salt| !salt.is_empty())
            {
                return Err(malformed());
            }
            let local = self.writer.recover(peer.sequence_number.unwrap_or(0))?;
            // The server sends first so large catchups cannot deadlock both TCP writers.
            let incoming = read_proto(stream, MAX_CATCHUP_BYTES).await?;
            write_proto(stream, &local, MAX_CATCHUP_BYTES).await?;
            self.reader.revive(incoming);
            self.writer.revive();
        }
        Ok(())
    }

    async fn connected(
        &mut self,
        mut stream: TcpStream,
        requests: &mut mpsc::Receiver<Request>,
        shutdown: &mut watch::Receiver<Option<bool>>,
        events: &mpsc::Sender<Event>,
        kill_deadline: &mut Option<Instant>,
    ) -> Result<Option<EtShutdownOutcome>, EtClientError> {
        let (mut read, mut write) = stream.split();
        let mut ping_due = Instant::now() + PING_INTERVAL;
        let mut ping_sent = None;
        let mut kill_sent = false;
        let mut write_pending: Option<PendingWrite> = None;
        let mut write_queued = None;
        let mut write_due = None;
        let initial_timeout = Instant::now() + IO_TIMEOUT;
        loop {
            let output_stalled = !self.events.is_empty();
            let write_ready = write_pending.is_none();
            let tunnel_stalled = self.forward.receiving_blocked();
            let may_read = (!output_stalled || kill_deadline.is_some())
                && (!tunnel_stalled || kill_deadline.is_some())
                && write_queued.is_none();
            let send_input = self.initialized
                && kill_deadline.is_none()
                && write_ready
                && (self.resize_pending || !self.input.is_empty());
            let poll_tunnels = self.initialized
                && !output_stalled
                && kill_deadline.is_none()
                && write_queued.is_none();
            let to_send = tokio::select! {
                _ = deadline(*kill_deadline) => return Ok(Some(EtShutdownOutcome::TimedOut)),
                _ = deadline(write_due) => return Ok(None),
                result = send_pending(&mut write_pending, &mut write), if !write_ready => {
                    if result.is_err() { return Ok(None); }
                    write_pending = write_queued.take();
                    write_due = write_pending.as_ref().map(|_| Instant::now() + IO_TIMEOUT);
                    None
                }
                kill_remote = shutdown_signal(shutdown), if kill_deadline.is_none() => {
                    if !kill_remote { return Ok(Some(EtShutdownOutcome::Detached)); }
                    *kill_deadline = Some(Instant::now() + KILL_TIMEOUT);
                    None
                }
                permit = events.reserve(), if output_stalled => {
                    permit.map_err(|_| EtClientError::PipeClosed)?.send(self.events.pop_front().unwrap());
                    None
                }
                _ = sleep_until(initial_timeout), if !self.initialized => return Ok(None),
                packet = self.reader.read(&mut read), if may_read => {
                    let Ok(packet) = packet else { return Ok(None); };
                    if !self.initialized {
                        if packet.kind != EtPacketType::InitialResponse as u8 { return Err(EtClientError::Protocol); }
                        let response: InitialResponse = packet.decode().map_err(|_| EtClientError::Protocol)?;
                        if response.error.is_some() {
                            self.events.extend(self.forward.reverse_ready(false));
                            return Err(EtClientError::InitialRejected);
                        }
                        self.initialized = true;
                        self.state(EtConnectionState::Connected);
                        self.events.extend(self.forward.bind_local().await);
                        self.events.extend(self.forward.reverse_ready(true));
                        ping_due = Instant::now() + PING_INTERVAL;
                        None
                    } else {
                        match TerminalPacketType::try_from(i32::from(packet.kind)) {
                            Ok(TerminalPacketType::KeepAlive) => {
                                if kill_deadline.is_some() && packet.payload.as_slice() == KILL_ACK {
                                    return Ok(Some(EtShutdownOutcome::Acknowledged));
                                }
                                if packet.payload.is_empty() && let Some(sent) = ping_sent.take() {
                                    let ms = Instant::now().saturating_duration_since(sent).as_millis().min(u128::from(u16::MAX));
                                    self.events.push_back(Event::RoundTripEstimate(ms as u16));
                                }
                                None
                            }
                            Ok(TerminalPacketType::TerminalBuffer) => {
                                // For a kill request, a blocked host reader must
                                // not keep us from processing the kill ack.
                                if !output_stalled {
                                    let mut data: TerminalBuffer = packet.decode().map_err(|_| EtClientError::Protocol)?;
                                    let bytes = Zeroizing::new(data.buffer.take().unwrap_or_default());
                                    if bytes.len() <= wire::MAX_FRAME_BYTES {
                                        self.events.push_back(Event::Output(bytes));
                                    } else {
                                        self.events.extend(bytes.chunks(wire::MAX_FRAME_BYTES).map(|chunk| Event::Output(Zeroizing::new(chunk.to_vec()))));
                                    }
                                }
                                None
                            }
                            Ok(TerminalPacketType::TerminalExitStatus) => {
                                let status: TerminalExitStatus = packet.decode().map_err(|_| EtClientError::Protocol)?;
                                if let Some(status) = status.exitcode {
                                    self.events.push_back(Event::ExitStatus(status));
                                    if kill_deadline.is_none() { return Ok(Some(EtShutdownOutcome::PeerRequested)); }
                                }
                                None
                            }
                            Ok(TerminalPacketType::TerminalClose) => return Ok(Some(EtShutdownOutcome::PeerRequested)),
                            Ok(TerminalPacketType::PortForwardDestinationRequest | TerminalPacketType::PortForwardDestinationResponse | TerminalPacketType::PortForwardData) => {
                                if kill_deadline.is_some() {
                                    None
                                } else {
                                    let update = self.forward.on_packet(packet).map_err(|_| EtClientError::Protocol)?;
                                    self.forward_update(update)
                                }
                            }
                            _ if packet.kind == EtPacketType::Heartbeat as u8 => {
                                ping_sent = None;
                                ping_due = Instant::now() + PING_INTERVAL;
                                None
                            }
                            _ => return Err(EtClientError::Protocol),
                        }
                    }
                }
                event = self.forward.next_or_deliver(poll_tunnels), if poll_tunnels || (tunnel_stalled && kill_deadline.is_none()) => {
                    if let Some(event) = event {
                        let update = self.forward.on_socket(event);
                        self.forward_update(update)
                    } else { None }
                }
                request = requests.recv(), if self.input_bytes < INPUT_QUEUE_BYTES && kill_deadline.is_none() => {
                    accept_request(request, &mut self.input, &mut self.input_bytes, &mut self.resize, &mut self.resize_pending)?;
                    None
                }
                _ = std::future::ready(()), if kill_deadline.is_some() && !kill_sent && write_ready => {
                    kill_sent = true;
                    Some(kill_packet())
                }
                _ = std::future::ready(()), if send_input => Some(self.next_input()),
                _ = sleep_until(ping_due), if self.initialized && kill_deadline.is_none() && write_ready => {
                    ping_due = Instant::now() + PING_INTERVAL;
                    self.events.extend(self.forward.expire_pending(Instant::now()));
                    if output_stalled || tunnel_stalled {
                        ping_sent = None;
                        None
                    } else {
                        if ping_sent.is_some() { return Ok(None); }
                        ping_sent = Some(Instant::now());
                        Some(Packet::empty(TerminalPacketType::KeepAlive))
                    }
                }
            };
            if let Some(packet) = to_send {
                let packet = self
                    .writer
                    .stage(packet)
                    .map_err(|_| EtClientError::Protocol)?;
                if write_pending.is_some() {
                    write_queued = Some(packet);
                } else {
                    write_pending = Some(packet);
                    write_due = Some(Instant::now() + IO_TIMEOUT);
                }
            }
        }
    }

    fn next_input(&mut self) -> Packet {
        if self.resize_pending {
            self.resize_pending = false;
            return Packet::message(
                TerminalPacketType::TerminalInfo,
                &TerminalInfo {
                    column: Some(i32::from(self.resize.0)),
                    row: Some(i32::from(self.resize.1)),
                    ..Default::default()
                },
            );
        }
        let mut bytes = self.input.pop_front().expect("pending terminal input");
        self.input_bytes -= bytes.len();
        Packet::message(
            TerminalPacketType::TerminalBuffer,
            &TerminalBuffer {
                buffer: Some(std::mem::take(&mut *bytes)),
                is_stderr: None,
            },
        )
    }

    fn state(&mut self, state: EtConnectionState) {
        self.events.push_back(Event::ConnectionStateChanged(state));
    }

    fn forward_update(&mut self, update: ForwardUpdate) -> Option<Packet> {
        self.events.extend(update.event);
        update.packet
    }
}

async fn send_pending(
    pending: &mut Option<PendingWrite>,
    writer: &mut (impl tokio::io::AsyncWrite + Unpin),
) -> io::Result<()> {
    pending
        .as_mut()
        .expect("write is pending")
        .send(writer)
        .await
}

async fn connect(
    host: &str,
    port: u16,
    family: EtIpFamily,
    credentials: &EtSessionCredentials,
) -> Result<Option<(TcpStream, ConnectStatus, Option<[u8; EPOCH_SALT_BYTES]>)>, EtClientError> {
    let open = async {
        let addresses: Vec<_> = lookup_host((host, port))
            .await?
            .filter(|addr| match family {
                EtIpFamily::Auto => true,
                EtIpFamily::Ipv4 => addr.is_ipv4(),
                EtIpFamily::Ipv6 => addr.is_ipv6(),
            })
            .collect();
        let socket = TcpStream::connect(addresses.as_slice()).await?;
        socket.set_nodelay(true)?;
        Ok::<_, io::Error>(socket)
    };
    let Ok(mut stream) = open.await else {
        return Ok(None);
    };
    match handshake(&mut stream, credentials).await {
        Ok(Some((status, salt))) => Ok(Some((stream, status, salt))),
        Ok(None) | Err(HandshakeError::Io) => Ok(None),
        Err(HandshakeError::Rejected(error)) => Err(error),
    }
}

fn accept_request(
    request: Option<Request>,
    input: &mut VecDeque<Zeroizing<Vec<u8>>>,
    input_bytes: &mut usize,
    resize: &mut (u16, u16),
    resize_pending: &mut bool,
) -> Result<(), EtClientError> {
    match request {
        Some(Request::Input(bytes)) => {
            if !bytes.is_empty() {
                *input_bytes += bytes.len();
                input.push_back(bytes);
            }
        }
        Some(Request::Resize { columns, rows }) if columns > 0 && rows > 0 => {
            *resize = (columns, rows);
            *resize_pending = true;
        }
        None => return Err(EtClientError::PipeClosed),
        _ => return Err(EtClientError::Protocol),
    }
    Ok(())
}

async fn shutdown_signal(signal: &mut watch::Receiver<Option<bool>>) -> bool {
    loop {
        if let Some(kill) = *signal.borrow_and_update() {
            return kill;
        }
        if signal.changed().await.is_err() {
            return false;
        }
    }
}

async fn deadline(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[derive(Debug)]
enum HandshakeError {
    Io,
    Rejected(EtClientError),
}

impl From<io::Error> for HandshakeError {
    fn from(err: io::Error) -> Self {
        if err.kind() == io::ErrorKind::InvalidData {
            Self::Rejected(EtClientError::Protocol)
        } else {
            Self::Io
        }
    }
}

async fn handshake(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    credentials: &EtSessionCredentials,
) -> Result<Option<(ConnectStatus, Option<[u8; EPOCH_SALT_BYTES]>)>, HandshakeError> {
    let request = ConnectRequest {
        client_id: Some(credentials.client_id().into()),
        version: Some(proto::PROTOCOL_VERSION),
        reset_intent: Some(false),
        supports_challenge: Some(true),
        client_software: Some("oxideterm-et".into()),
    };
    let key = credentials
        .passkey()
        .as_bytes()
        .try_into()
        .map_err(|_| HandshakeError::Rejected(EtClientError::InvalidStart))?;
    write_proto(stream, &request, MAX_HANDSHAKE_BYTES).await?;
    let mut response: ConnectResponse = read_proto(stream, MAX_HANDSHAKE_BYTES).await?;
    let challenge = response.auth_challenge.take().map(Zeroizing::new);
    if let Some(challenge) = &challenge {
        let challenge = challenge
            .as_slice()
            .try_into()
            .map_err(|_| HandshakeError::Rejected(EtClientError::InvalidProof))?;
        let proof = connection_proof(
            key,
            credentials.client_id(),
            proto::PROTOCOL_VERSION,
            challenge,
            false,
        );
        let auth = ConnectAuth {
            proof: Some(proof.to_vec()),
        };
        write_proto(stream, &auth, MAX_HANDSHAKE_BYTES).await?;
        response = read_proto(stream, MAX_HANDSHAKE_BYTES).await?;
        if response.auth_challenge.is_some() {
            return Err(HandshakeError::Rejected(EtClientError::InvalidProof));
        }
    }
    let status = response
        .status
        .and_then(|status| ConnectStatus::try_from(status).ok())
        .ok_or(HandshakeError::Rejected(EtClientError::Protocol))?;
    match status {
        ConnectStatus::RetryLater => return Ok(None),
        ConnectStatus::InvalidKey => {
            return Err(HandshakeError::Rejected(EtClientError::InvalidKey));
        }
        ConnectStatus::MismatchedProtocol => {
            return Err(HandshakeError::Rejected(EtClientError::Incompatible));
        }
        ConnectStatus::NewClient | ConnectStatus::ReturningClient => {}
    }
    let reset = response.reset_required.unwrap_or(false);
    let salt = response.reset_salt.as_deref().unwrap_or_default();
    let proof = response.reset_proof.as_deref().unwrap_or_default();
    let valid = if let Some(challenge) = &challenge {
        verify_reset_decision_proof(
            proof,
            key,
            credentials.client_id(),
            proto::PROTOCOL_VERSION,
            challenge
                .as_slice()
                .try_into()
                .expect("challenge length was validated"),
            status as i32,
            reset,
            salt,
        )
    } else {
        !reset && salt.is_empty() && proof.is_empty()
    };
    if !valid || (reset && status != ConnectStatus::ReturningClient) {
        return Err(HandshakeError::Rejected(EtClientError::InvalidProof));
    }
    Ok(Some((
        status,
        reset.then(|| salt.try_into().expect("authenticated salt length")),
    )))
}

fn kill_packet() -> Packet {
    Packet::message(
        TerminalPacketType::TerminalInfo,
        &TerminalInfo {
            command: Some(TerminalCommand::KillSession as i32),
            commandversion: Some(1),
            ..Default::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handshake_accepts_classic_v6_and_requires_an_authenticated_epoch_reset() {
        let id = "EtClient12345678";
        let key = "0123456789abcdefghijklmnopqrstuv";
        let credentials =
            EtSessionCredentials::new(Zeroizing::new(id.into()), Zeroizing::new(key.into()))
                .unwrap();
        let salt = std::array::from_fn::<_, 32, _>(|i| 32 + i as u8);
        for (challenged, corrupt) in [(false, false), (true, false), (true, true)] {
            let (mut client, mut peer) = tokio::io::duplex(4096);
            let server = async {
                let request: ConnectRequest =
                    read_proto(&mut peer, MAX_HANDSHAKE_BYTES).await.unwrap();
                assert_eq!(request.client_id.as_deref(), Some(id));
                assert_eq!(request.version, Some(6));
                assert_eq!(request.supports_challenge, Some(true));
                assert_eq!(request.reset_intent, Some(false));
                let mut response = ConnectResponse::default();
                if challenged {
                    response.auth_challenge = Some((0..32).collect());
                    write_proto(&mut peer, &response, MAX_HANDSHAKE_BYTES)
                        .await
                        .unwrap();
                    let auth: ConnectAuth =
                        read_proto(&mut peer, MAX_HANDSHAKE_BYTES).await.unwrap();
                    assert_eq!(
                        auth.proof.as_deref().unwrap(),
                        [
                            0xb5, 0xd5, 0x6c, 0xdd, 0xba, 0xdf, 0x00, 0xd7, 0xd0, 0xc9, 0xc1, 0xcd,
                            0x14, 0xea, 0xc3, 0x3e, 0xa8, 0x7a, 0xed, 0x05, 0xed, 0x10, 0x17, 0xec,
                            0x6c, 0x41, 0x7f, 0x0e, 0x1e, 0x0c, 0xa6, 0x55
                        ]
                    );
                    response.auth_challenge = None;
                    response.status = Some(2);
                    response.reset_required = Some(true);
                    response.reset_salt = Some(salt.to_vec());
                    let mut proof = [
                        0x6d, 0x9b, 0xd8, 0x07, 0x29, 0xca, 0xbe, 0x93, 0x6d, 0x5e, 0x92, 0x8d,
                        0xf7, 0x27, 0x31, 0x11, 0xe4, 0x45, 0x3e, 0xdd, 0x01, 0x22, 0xea, 0x1a,
                        0x46, 0x4a, 0xe9, 0x65, 0x55, 0x05, 0xaf, 0x07,
                    ];
                    if corrupt {
                        proof[0] ^= 1;
                    }
                    response.reset_proof = Some(proof.to_vec());
                } else {
                    response.status = Some(1);
                }
                write_proto(&mut peer, &response, MAX_HANDSHAKE_BYTES)
                    .await
                    .unwrap();
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(handshake(&mut client, &credentials), server)
            })
            .await
            .unwrap();
            if corrupt {
                assert!(matches!(
                    result,
                    Err(HandshakeError::Rejected(EtClientError::InvalidProof))
                ));
            } else if challenged {
                assert_eq!(
                    result.unwrap(),
                    Some((ConnectStatus::ReturningClient, Some(salt)))
                );
            } else {
                assert_eq!(result.unwrap(), Some((ConnectStatus::NewClient, None)));
            }
        }
    }
}
