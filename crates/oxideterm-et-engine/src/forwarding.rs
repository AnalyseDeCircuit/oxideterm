// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::proto::{
    Packet, PortForwardData, PortForwardDestinationRequest, PortForwardDestinationResponse,
    PortForwardSourceRequest, SocketEndpoint, TerminalPacketType, malformed,
};
use oxideterm_et::{EtTunnelEndpoint, EtTunnelSpec, EtTunnelState, wire::Event};
use std::{collections::HashMap, io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const MAX_CONNECTIONS: usize = 256;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CHUNK_BYTES: usize = 16 * 1024;

pub(crate) trait ForwardStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> ForwardStream for T {}
type Stream = Box<dyn ForwardStream>;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) struct SocketKey {
    id: i32,
    local_source: bool,
}

enum ToSocket {
    Data(Zeroizing<Vec<u8>>),
    HalfClose,
    Close,
}

struct Bridge {
    rule: usize,
    generation: i32,
    writer: mpsc::Sender<ToSocket>,
    cancel: CancellationToken,
    peer_closed: bool,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub(crate) enum SocketEvent {
    Accepted {
        rule: usize,
        stream: Stream,
    },
    ListenerFailed(usize),
    Dialed {
        epoch: u64,
        rule: usize,
        fd: i32,
        stream: io::Result<Stream>,
    },
    Data {
        key: SocketKey,
        generation: i32,
        data: PortForwardData,
    },
    Ended {
        key: SocketKey,
        generation: i32,
        failed: bool,
    },
}

struct Pending {
    rule: usize,
    stream: Stream,
    deadline: Instant,
}

struct Delivery {
    writer: mpsc::Sender<ToSocket>,
    message: Option<ToSocket>,
}

struct Rule {
    spec: EtTunnelSpec,
    state: EtTunnelState,
}

#[derive(Default)]
pub(crate) struct ForwardUpdate {
    pub packet: Option<Packet>,
    pub event: Option<Event>,
}

/// Owns listener tasks, pending opens, and connected forwarding sockets.
pub struct PortForwardManager {
    cancel: CancellationToken,
    epoch_cancel: CancellationToken,
    epoch: u64,
    tasks: JoinSet<()>,
    tx: mpsc::Sender<SocketEvent>,
    rx: mpsc::Receiver<SocketEvent>,
    rules: Vec<Rule>,
    local_count: usize,
    next_id: i32,
    pending: HashMap<i32, Pending>,
    dials: usize,
    bridges: HashMap<SocketKey, Bridge>,
    delivery: Option<Delivery>,
}

impl Drop for PortForwardManager {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl PortForwardManager {
    pub fn new(
        local: Vec<EtTunnelSpec>,
        reverse: Vec<EtTunnelSpec>,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        if local.iter().any(|rule| rule.validate(false).is_err())
            || reverse.iter().any(|rule| rule.validate(true).is_err())
        {
            return Err(malformed());
        }
        let cancel = cancel.child_token();
        let (tx, rx) = mpsc::channel(32);
        let local_count = local.len();
        Ok(Self {
            epoch_cancel: cancel.child_token(),
            cancel,
            epoch: 0,
            tasks: JoinSet::new(),
            tx,
            rx,
            local_count,
            next_id: 1,
            rules: local
                .into_iter()
                .chain(reverse)
                .map(|spec| Rule {
                    spec,
                    state: EtTunnelState::Closed,
                })
                .collect(),
            pending: HashMap::new(),
            dials: 0,
            bridges: HashMap::new(),
            delivery: None,
        })
    }

    pub fn reverse_requests(&self) -> Vec<PortForwardSourceRequest> {
        self.rules[self.local_count..]
            .iter()
            .map(|rule| PortForwardSourceRequest {
                source: rule.spec.source.as_ref().map(endpoint),
                destination: Some(endpoint(&rule.spec.destination)),
                environmentvariable: rule.spec.environment_variable.clone(),
            })
            .collect()
    }

    pub(crate) async fn bind_local(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for rule in 0..self.local_count {
            let source = self.rules[rule]
                .spec
                .source
                .as_ref()
                .expect("validated local rule");
            match tokio::time::timeout(CONNECT_TIMEOUT, Listener::bind(source)).await {
                Ok(Ok(listener)) => {
                    let tx = self.tx.clone();
                    let cancel = self.cancel.clone();
                    self.tasks.spawn(async move {
                        tokio::select! {
                            _ = cancel.cancelled() => {}
                            () = async {
                                loop {
                                    let accepted = match listener.accept().await {
                                        Ok(stream) => SocketEvent::Accepted { rule, stream },
                                        Err(_) => {
                                            let _ = tx.send(SocketEvent::ListenerFailed(rule)).await;
                                            break;
                                        }
                                    };
                                    if tx.send(accepted).await.is_err() { break; }
                                }
                            } => {}
                        }
                    });
                    self.rules[rule].state = EtTunnelState::Listening;
                    events.push(self.status(rule, None));
                }
                _ => {
                    self.rules[rule].state = EtTunnelState::Failed;
                    events.push(self.status(rule, Some("Could not bind local ET tunnel")));
                }
            }
        }
        events
    }

    pub(crate) fn reverse_ready(&mut self, ready: bool) -> Vec<Event> {
        (self.local_count..self.rules.len())
            .map(|rule| {
                self.rules[rule].state = if ready {
                    EtTunnelState::Listening
                } else {
                    EtTunnelState::Failed
                };
                self.status(
                    rule,
                    (!ready).then_some("Remote ET listeners are unavailable"),
                )
            })
            .collect()
    }

    pub(crate) fn reset(&mut self) -> Vec<Event> {
        self.epoch_cancel.cancel();
        self.epoch_cancel = self.cancel.child_token();
        self.epoch += 1;
        self.pending.clear();
        self.bridges.clear();
        self.delivery = None;
        self.dials = 0;
        let mut events = self.reverse_ready(false);
        events.extend((0..self.local_count).map(|rule| self.status(rule, None)));
        events
    }

    pub async fn shutdown(&mut self) -> Vec<Event> {
        self.cancel.cancel();
        self.pending.clear();
        self.bridges.clear();
        self.delivery = None;
        self.rx.close();
        while self.rx.try_recv().is_ok() {}
        while self.tasks.join_next().await.is_some() {}
        (0..self.rules.len())
            .map(|rule| {
                self.rules[rule].state = EtTunnelState::Closed;
                self.status(rule, None)
            })
            .collect()
    }

    pub(crate) fn expire_pending(&mut self, now: Instant) -> Vec<Event> {
        let mut expired = Vec::new();
        self.pending.retain(|_, pending| {
            if pending.deadline > now {
                return true;
            }
            expired.push(pending.rule);
            false
        });
        expired.sort_unstable();
        expired.dedup();
        expired
            .into_iter()
            .map(|rule| self.status(rule, Some("ET tunnel connection timed out")))
            .collect()
    }

    pub(crate) fn receiving_blocked(&self) -> bool {
        self.delivery.is_some()
    }

    pub(crate) async fn next_or_deliver(&mut self, socket_events: bool) -> Option<SocketEvent> {
        loop {
            tokio::select! {
                _ = flush_delivery(&mut self.delivery), if self.delivery.is_some() => {
                    self.delivery = None;
                    return None;
                }
                event = self.rx.recv(), if socket_events => return event,
                _ = self.tasks.join_next(), if !self.tasks.is_empty() => {}
                else => return std::future::pending().await,
            }
        }
    }

    pub(crate) fn on_socket(&mut self, event: SocketEvent) -> ForwardUpdate {
        match event {
            SocketEvent::Accepted { rule, stream } => {
                let Some(fd) = self.allocate_id() else {
                    return ForwardUpdate {
                        event: Some(self.status(rule, Some("ET tunnel connection limit reached"))),
                        packet: None,
                    };
                };
                self.pending.insert(
                    fd,
                    Pending {
                        rule,
                        stream,
                        deadline: Instant::now() + CONNECT_TIMEOUT,
                    },
                );
                ForwardUpdate {
                    packet: Some(Packet::message(
                        TerminalPacketType::PortForwardDestinationRequest,
                        &PortForwardDestinationRequest {
                            destination: Some(endpoint(&self.rules[rule].spec.destination)),
                            fd: Some(fd),
                        },
                    )),
                    event: None,
                }
            }
            SocketEvent::ListenerFailed(rule) => {
                self.rules[rule].state = EtTunnelState::Failed;
                ForwardUpdate {
                    event: Some(self.status(rule, Some("ET tunnel listener stopped"))),
                    packet: None,
                }
            }
            SocketEvent::Dialed {
                epoch,
                rule,
                fd,
                stream,
            } if epoch == self.epoch => {
                self.dials -= 1;
                if let Ok(stream) = stream
                    && let Some(id) = self.allocate_id()
                {
                    self.bridge(
                        rule,
                        SocketKey {
                            id,
                            local_source: false,
                        },
                        id,
                        stream,
                    );
                    ForwardUpdate {
                        packet: Some(destination_response(fd, Some(id), None)),
                        event: Some(self.status(rule, None)),
                    }
                } else {
                    let error = "Could not connect to local ET tunnel destination";
                    ForwardUpdate {
                        packet: Some(destination_response(fd, None, Some(error))),
                        event: Some(self.status(rule, Some(error))),
                    }
                }
            }
            SocketEvent::Data {
                key,
                generation,
                data,
            } if self
                .bridges
                .get(&key)
                .is_some_and(|bridge| bridge.generation == generation && !bridge.peer_closed) =>
            {
                ForwardUpdate {
                    packet: Some(Packet::message(TerminalPacketType::PortForwardData, &data)),
                    event: None,
                }
            }
            SocketEvent::Ended {
                key,
                generation,
                failed,
            } if self.is_current(key, generation) => {
                let bridge = self.bridges.remove(&key).expect("current bridge");
                let error = failed.then_some("ET tunnel socket failed");
                ForwardUpdate {
                    packet: (!bridge.peer_closed).then(|| close_packet(key, error)),
                    event: Some(self.status(bridge.rule, error)),
                }
            }
            _ => ForwardUpdate::default(),
        }
    }

    pub(crate) fn on_packet(&mut self, packet: Packet) -> io::Result<ForwardUpdate> {
        match TerminalPacketType::try_from(i32::from(packet.kind)) {
            Ok(TerminalPacketType::PortForwardDestinationRequest) => {
                let request: PortForwardDestinationRequest = packet.decode()?;
                Ok(self.dial(
                    request.fd.ok_or_else(malformed)?,
                    request.destination.as_ref(),
                ))
            }
            Ok(TerminalPacketType::PortForwardDestinationResponse) => {
                self.open_source(packet.decode()?)
            }
            Ok(TerminalPacketType::PortForwardData) => self.deliver(packet.decode()?),
            _ => Err(malformed()),
        }
    }

    fn dial(&mut self, fd: i32, destination: Option<&SocketEndpoint>) -> ForwardUpdate {
        // The peer may connect only to destinations explicitly configured for -r.
        // ET does not transmit a source-rule ID, so identical destinations route
        // to the first matching rule.
        let rule = (self.local_count..self.rules.len()).find(|&rule| {
            matches!(self.rules[rule].state, EtTunnelState::Listening)
                && destination
                    .is_some_and(|dest| *dest == endpoint(&self.rules[rule].spec.destination))
        });
        let Some(rule) = rule.filter(|_| self.has_capacity()) else {
            return ForwardUpdate {
                packet: Some(destination_response(
                    fd,
                    None,
                    Some("ET tunnel destination is unavailable"),
                )),
                event: None,
            };
        };
        self.dials += 1;
        let tx = self.tx.clone();
        let cancel = self.epoch_cancel.clone();
        let epoch = self.epoch;
        let destination = self.rules[rule].spec.destination.clone();
        self.tasks.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                () = async {
                    let stream = match tokio::time::timeout(CONNECT_TIMEOUT, connect(&destination)).await {
                        Ok(result) => result,
                        Err(_) => Err(io::Error::from(io::ErrorKind::TimedOut)),
                    };
                    let _ = tx.send(SocketEvent::Dialed { epoch, rule, fd, stream }).await;
                } => {}
            }
        });
        ForwardUpdate::default()
    }

    fn open_source(
        &mut self,
        response: PortForwardDestinationResponse,
    ) -> io::Result<ForwardUpdate> {
        let fd = response.clientfd.ok_or_else(malformed)?;
        let key = response.socketid.map(|id| SocketKey {
            id,
            local_source: true,
        });
        let Some(pending) = self.pending.remove(&fd) else {
            // A response for an expired open still needs to close the peer's socket.
            let packet = key
                .filter(|key| response.error.is_none() && !self.bridges.contains_key(key))
                .map(|key| close_packet(key, None));
            return Ok(ForwardUpdate {
                packet,
                event: None,
            });
        };
        let error = if response.error.is_some() {
            Some("Remote ET tunnel destination rejected the connection")
        } else if let Some(key) = key.filter(|key| !self.bridges.contains_key(key)) {
            self.bridge(pending.rule, key, fd, pending.stream);
            None
        } else {
            Some("Invalid ET tunnel destination response")
        };
        Ok(ForwardUpdate {
            packet: None,
            event: Some(self.status(pending.rule, error)),
        })
    }

    fn deliver(&mut self, mut data: PortForwardData) -> io::Result<ForwardUpdate> {
        let key = SocketKey {
            id: data.socketid.ok_or_else(malformed)?,
            local_source: !data.sourcetodestination.unwrap_or(false),
        };
        let Some(bridge) = self
            .bridges
            .get_mut(&key)
            .filter(|bridge| !bridge.peer_closed)
        else {
            return Ok(ForwardUpdate::default());
        };
        let rule = bridge.rule;
        let message = if data.half_close == Some(true) {
            ToSocket::HalfClose
        } else if data.error.is_some() {
            self.bridges.remove(&key);
            return Ok(ForwardUpdate {
                packet: None,
                event: Some(self.status(rule, Some("Remote ET tunnel socket failed"))),
            });
        } else if data.closed.is_some() {
            // Preserve data the peer sent just before closing the socket.
            bridge.peer_closed = true;
            ToSocket::Close
        } else {
            let bytes = Zeroizing::new(data.buffer.take().unwrap_or_default());
            if bytes.len() > oxideterm_et::wire::MAX_FRAME_BYTES {
                return Err(malformed());
            }
            ToSocket::Data(bytes)
        };
        if let Err(mpsc::error::TrySendError::Full(message)) = bridge.writer.try_send(message) {
            self.delivery = Some(Delivery {
                writer: bridge.writer.clone(),
                message: Some(message),
            });
        }
        Ok(ForwardUpdate::default())
    }

    fn bridge(&mut self, rule: usize, key: SocketKey, generation: i32, stream: Stream) {
        let (writer, inbound) = mpsc::channel(16);
        let cancel = self.epoch_cancel.child_token();
        self.bridges.insert(
            key,
            Bridge {
                rule,
                generation,
                writer,
                cancel: cancel.clone(),
                peer_closed: false,
            },
        );
        let tx = self.tx.clone();
        self.tasks.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                () = async {
                    let failed = bridge_stream(stream, inbound, &tx, key, generation).await.is_err();
                    let _ = tx.send(SocketEvent::Ended { key, generation, failed }).await;
                } => {}
            }
        });
    }

    fn has_capacity(&self) -> bool {
        self.pending.len() + self.bridges.len() + self.dials < MAX_CONNECTIONS
    }

    fn allocate_id(&mut self) -> Option<i32> {
        if !self.has_capacity() {
            return None;
        }
        let id = self.next_id;
        self.next_id = id.checked_add(1)?;
        Some(id)
    }

    fn is_current(&self, key: SocketKey, generation: i32) -> bool {
        self.bridges
            .get(&key)
            .is_some_and(|bridge| bridge.generation == generation)
    }

    fn status(&self, rule: usize, error: Option<&str>) -> Event {
        let active_connections = self
            .bridges
            .values()
            .filter(|bridge| bridge.rule == rule)
            .count();
        let state = match self.rules[rule].state {
            EtTunnelState::Listening if active_connections > 0 => EtTunnelState::Active,
            state => state,
        };
        Event::TunnelStateChanged {
            tunnel_id: rule,
            active_connections,
            state,
            error: error.map(str::to_owned),
        }
    }
}

async fn flush_delivery(pending: &mut Option<Delivery>) {
    let delivery = pending.as_mut().expect("pending tunnel delivery");
    if let Ok(permit) = delivery.writer.reserve().await {
        permit.send(delivery.message.take().expect("pending tunnel message"));
    }
}

async fn bridge_stream(
    stream: Stream,
    mut inbound: mpsc::Receiver<ToSocket>,
    tx: &mpsc::Sender<SocketEvent>,
    key: SocketKey,
    generation: i32,
) -> io::Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (eof, mut read_eof) = oneshot::channel();
    let read = async {
        let mut buffer = Zeroizing::new(vec![0; CHUNK_BYTES]);
        loop {
            let len = reader.read(&mut buffer).await?;
            let mut data = forward_data(key);
            if len == 0 {
                data.half_close = Some(true);
            } else {
                data.buffer = Some(buffer[..len].to_vec());
            }
            tx.send(SocketEvent::Data {
                key,
                generation,
                data,
            })
            .await
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
            if len == 0 {
                let _ = eof.send(());
                return Ok::<_, io::Error>(());
            }
        }
    };
    let write = async {
        let mut local_eof = false;
        let mut peer_eof = false;
        while !(local_eof && peer_eof) {
            tokio::select! {
                _ = &mut read_eof, if !local_eof => local_eof = true,
                message = inbound.recv() => match message {
                    Some(ToSocket::Data(bytes)) => writer.write_all(&bytes).await?,
                    Some(ToSocket::HalfClose) => {
                        writer.shutdown().await?;
                        peer_eof = true;
                    }
                    Some(ToSocket::Close) | None => return writer.shutdown().await,
                },
            }
        }
        Ok(())
    };
    tokio::pin!(read, write);
    tokio::select! {
        result = &mut read => { result?; write.await },
        result = &mut write => result,
    }
}

fn forward_data(key: SocketKey) -> PortForwardData {
    let mut data = PortForwardData::default();
    data.socketid = Some(key.id);
    data.sourcetodestination = Some(key.local_source);
    data
}

fn close_packet(key: SocketKey, error: Option<&str>) -> Packet {
    let mut data = forward_data(key);
    if let Some(error) = error {
        data.error = Some(error.into());
    } else {
        data.closed = Some(true);
    }
    Packet::message(TerminalPacketType::PortForwardData, &data)
}

fn destination_response(fd: i32, id: Option<i32>, error: Option<&str>) -> Packet {
    Packet::message(
        TerminalPacketType::PortForwardDestinationResponse,
        &PortForwardDestinationResponse {
            clientfd: Some(fd),
            socketid: id,
            error: error.map(str::to_owned),
        },
    )
}

fn endpoint(endpoint: &EtTunnelEndpoint) -> SocketEndpoint {
    match endpoint {
        EtTunnelEndpoint::Tcp { host, port } => SocketEndpoint {
            name: Some(host.clone()),
            port: Some(i32::from(*port)),
        },
        EtTunnelEndpoint::Unix { path } => SocketEndpoint {
            name: Some(path.clone()),
            port: None,
        },
    }
}

async fn connect(endpoint: &EtTunnelEndpoint) -> io::Result<Stream> {
    match endpoint {
        EtTunnelEndpoint::Tcp { host, port } => {
            let stream = TcpStream::connect((host.as_str(), *port)).await?;
            stream.set_nodelay(true)?;
            Ok(Box::new(stream))
        }
        #[cfg(unix)]
        EtTunnelEndpoint::Unix { path } => {
            Ok(Box::new(tokio::net::UnixStream::connect(path).await?))
        }
        #[cfg(not(unix))]
        EtTunnelEndpoint::Unix { .. } => Err(io::Error::from(io::ErrorKind::Unsupported)),
    }
}

enum Listener {
    Tcp(TcpListener),
    #[cfg(unix)]
    Unix(tokio::net::UnixListener, UnixSocketPath),
}

impl Listener {
    async fn bind(endpoint: &EtTunnelEndpoint) -> io::Result<Self> {
        match endpoint {
            EtTunnelEndpoint::Tcp { host, port } => {
                Ok(Self::Tcp(TcpListener::bind((host.as_str(), *port)).await?))
            }
            #[cfg(unix)]
            EtTunnelEndpoint::Unix { path } => {
                use std::os::unix::fs::MetadataExt;
                let listener = tokio::net::UnixListener::bind(path)?;
                let metadata = std::fs::symlink_metadata(path)?;
                Ok(Self::Unix(
                    listener,
                    UnixSocketPath {
                        path: path.into(),
                        identity: (metadata.dev(), metadata.ino()),
                    },
                ))
            }
            #[cfg(not(unix))]
            EtTunnelEndpoint::Unix { .. } => Err(io::Error::from(io::ErrorKind::Unsupported)),
        }
    }

    async fn accept(&self) -> io::Result<Stream> {
        match self {
            Self::Tcp(listener) => {
                let (stream, _) = listener.accept().await?;
                Ok(Box::new(stream))
            }
            #[cfg(unix)]
            Self::Unix(listener, _path) => Ok(Box::new(listener.accept().await?.0)),
        }
    }
}

#[cfg(unix)]
struct UnixSocketPath {
    path: std::path::PathBuf,
    identity: (u64, u64),
}

#[cfg(unix)]
impl Drop for UnixSocketPath {
    fn drop(&mut self) {
        use std::os::unix::fs::MetadataExt;
        // Do not unlink a socket another process installed in our place.
        if std::fs::symlink_metadata(&self.path).is_ok_and(|m| (m.dev(), m.ino()) == self.identity)
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reverse_tcp_rejects_unconfigured_destinations_and_preserves_half_close() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let spec = format!("9999:127.0.0.1:{port}").parse().unwrap();
        let mut manager =
            PortForwardManager::new(vec![], vec![spec], &CancellationToken::new()).unwrap();
        manager.reverse_ready(true);
        let request = |host: &str| {
            Packet::message(
                TerminalPacketType::PortForwardDestinationRequest,
                &PortForwardDestinationRequest {
                    destination: Some(SocketEndpoint {
                        name: Some(host.into()),
                        port: Some(i32::from(port)),
                    }),
                    fd: Some(81),
                },
            )
        };
        let rejected: PortForwardDestinationResponse = manager
            .on_packet(request("localhost"))
            .unwrap()
            .packet
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(rejected.clientfd, Some(81));
        assert_eq!(
            rejected.error.as_deref(),
            Some("ET tunnel destination is unavailable")
        );

        tokio::time::timeout(Duration::from_secs(3), async {
            manager.on_packet(request("127.0.0.1")).unwrap();
            let (mut peer, _) = listener.accept().await.unwrap();
            let dialed = manager.next_or_deliver(true).await.unwrap();
            let update = manager.on_socket(dialed);
            let response: PortForwardDestinationResponse = update.packet.unwrap().decode().unwrap();
            let id = response.socketid.unwrap();
            assert_eq!(response.clientfd, Some(81));
            assert!(matches!(
                update.event,
                Some(Event::TunnelStateChanged {
                    tunnel_id: 0,
                    active_connections: 1,
                    state: EtTunnelState::Active,
                    error: None,
                })
            ));
            let mut data = PortForwardData::default();
            data.sourcetodestination = Some(true);
            data.socketid = Some(id);
            data.buffer = Some(b"request".to_vec());
            manager
                .on_packet(Packet::message(TerminalPacketType::PortForwardData, &data))
                .unwrap();
            data.buffer = None;
            data.half_close = Some(true);
            manager
                .on_packet(Packet::message(TerminalPacketType::PortForwardData, &data))
                .unwrap();
            let mut received = Vec::new();
            peer.read_to_end(&mut received).await.unwrap();
            assert_eq!(received, b"request");

            peer.write_all(b"reply after EOF").await.unwrap();
            let message = manager.next_or_deliver(true).await.unwrap();
            let reply: PortForwardData =
                manager.on_socket(message).packet.unwrap().decode().unwrap();
            assert_eq!(reply.sourcetodestination, Some(false));
            assert_eq!(reply.socketid, Some(id));
            assert_eq!(reply.buffer.as_deref(), Some(b"reply after EOF".as_slice()));
            assert!(matches!(
                manager.shutdown().await.as_slice(),
                [Event::TunnelStateChanged {
                    tunnel_id: 0,
                    active_connections: 0,
                    state: EtTunnelState::Closed,
                    error: None,
                }]
            ));
        })
        .await
        .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_unix_listener_assigns_peer_socket_and_unlinks_on_shutdown() {
        let path = std::env::temp_dir().join(format!("oxide-et-{}.sock", std::process::id()));
        let spec = EtTunnelSpec {
            source: Some(EtTunnelEndpoint::Unix {
                path: path.to_str().unwrap().into(),
            }),
            destination: EtTunnelEndpoint::Tcp {
                host: "127.0.0.1".into(),
                port: 22,
            },
            environment_variable: None,
        };
        let mut manager =
            PortForwardManager::new(vec![spec], vec![], &CancellationToken::new()).unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            manager.bind_local().await;
            let mut local = tokio::net::UnixStream::connect(&path).await.unwrap();
            let accepted = manager.next_or_deliver(true).await.unwrap();
            let packet = manager.on_socket(accepted).packet.unwrap();
            assert_eq!(packet.kind, 5);
            let request: PortForwardDestinationRequest = packet.decode().unwrap();
            assert_eq!(
                request.destination,
                Some(SocketEndpoint {
                    name: Some("127.0.0.1".into()),
                    port: Some(22)
                })
            );
            manager
                .on_packet(destination_response(request.fd.unwrap(), Some(908), None))
                .unwrap();
            local.write_all(b"x").await.unwrap();
            let event = manager.next_or_deliver(true).await.unwrap();
            let data: PortForwardData = manager.on_socket(event).packet.unwrap().decode().unwrap();
            assert_eq!(data.socketid, Some(908));
            assert_eq!(data.sourcetodestination, Some(true));
            assert_eq!(data.buffer.as_deref(), Some(b"x".as_slice()));
            let mut reply = PortForwardData::default();
            reply.socketid = Some(908);
            reply.sourcetodestination = Some(false);
            reply.buffer = Some(b"tail".to_vec());
            manager
                .on_packet(Packet::message(TerminalPacketType::PortForwardData, &reply))
                .unwrap();
            reply.buffer = None;
            reply.closed = Some(true);
            manager
                .on_packet(Packet::message(TerminalPacketType::PortForwardData, &reply))
                .unwrap();
            let mut tail = Vec::new();
            local.read_to_end(&mut tail).await.unwrap();
            assert_eq!(tail, b"tail");
            manager.shutdown().await;
            assert_eq!(
                std::fs::symlink_metadata(&path).unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
        })
        .await
        .unwrap();
    }
}
