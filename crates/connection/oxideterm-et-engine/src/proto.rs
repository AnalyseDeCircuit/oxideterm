// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Eternal Terminal proto2 schema and SocketHandler framing.

use prost::Message;
use std::{collections::HashMap, io};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const PROTOCOL_VERSION: i32 = 6;
pub const MAX_PACKET_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_HANDSHAKE_BYTES: usize = 4 * 1024;
pub(crate) const MAX_CATCHUP_BYTES: usize = 144 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, prost::Enumeration)]
#[repr(i32)]
pub enum EtPacketType {
    Heartbeat = 254,
    InitialPayload = 253,
    InitialResponse = 252,
}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct ConnectRequest {
    #[prost(string, optional, tag = "1")]
    pub client_id: Option<String>,
    #[prost(int32, optional, tag = "2")]
    pub version: Option<i32>,
    #[prost(bool, optional, default = "false", tag = "3")]
    pub reset_intent: Option<bool>,
    #[prost(bool, optional, default = "false", tag = "4")]
    pub supports_challenge: Option<bool>,
    #[prost(string, optional, tag = "5")]
    pub client_software: Option<String>,
}

impl Drop for ConnectRequest {
    fn drop(&mut self) {
        self.client_id.zeroize();
    }
}

impl ZeroizeOnDrop for ConnectRequest {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, prost::Enumeration)]
#[repr(i32)]
pub enum ConnectStatus {
    NewClient = 1,
    ReturningClient = 2,
    InvalidKey = 3,
    MismatchedProtocol = 4,
    RetryLater = 5,
}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct ConnectResponse {
    #[prost(enumeration = "ConnectStatus", optional, tag = "1")]
    pub status: Option<i32>,
    #[prost(string, optional, tag = "2")]
    pub error: Option<String>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub auth_challenge: Option<Vec<u8>>,
    #[prost(bool, optional, default = "false", tag = "4")]
    pub reset_required: Option<bool>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub reset_proof: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "6")]
    pub reset_salt: Option<Vec<u8>>,
    #[prost(string, optional, tag = "7")]
    pub server_software: Option<String>,
}

impl Drop for ConnectResponse {
    fn drop(&mut self) {
        self.error.zeroize();
        self.auth_challenge.zeroize();
        self.reset_proof.zeroize();
        self.reset_salt.zeroize();
    }
}

impl ZeroizeOnDrop for ConnectResponse {}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct ConnectAuth {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub proof: Option<Vec<u8>>,
}

impl Drop for ConnectAuth {
    fn drop(&mut self) {
        self.proof.zeroize();
    }
}

impl ZeroizeOnDrop for ConnectAuth {}

#[derive(Clone, PartialEq, Message)]
pub struct SequenceHeader {
    #[prost(int32, optional, tag = "1")]
    pub sequence_number: Option<i32>,
    #[prost(bool, optional, tag = "2")]
    pub reset: Option<bool>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub reset_salt: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct CatchupBuffer {
    #[prost(bytes = "bytes", repeated, tag = "1")]
    pub buffer: Vec<bytes::Bytes>,
}

impl CatchupBuffer {
    /// The only repeated field is tag 1 (length-delimited). Batch small records
    /// without materializing a second contiguous copy of the entire replay.
    pub(crate) async fn write_to(&self, stream: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
        const BATCH: usize = 32 * 1024;
        let length = self.encoded_len();
        if length > MAX_CATCHUP_BYTES {
            return Err(malformed());
        }
        let mut buf = Zeroizing::new(Vec::with_capacity((length + 8).min(BATCH)));
        buf.extend_from_slice(&(length as i64).to_ne_bytes());
        for frame in &self.buffer {
            let header = 1 + prost::length_delimiter_len(frame.len());
            if buf.len() + header > BATCH {
                stream.write_all(&buf).await?;
                buf.clear();
            }
            buf.push(0x0a);
            prost::encode_length_delimiter(frame.len(), &mut *buf).map_err(|_| malformed())?;
            if buf.len() + frame.len() > BATCH {
                stream.write_all(&buf).await?;
                buf.clear();
            }
            if frame.len() >= BATCH {
                stream.write_all(frame).await?;
            } else {
                buf.extend_from_slice(frame);
            }
        }
        stream.write_all(&buf).await
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct SocketEndpoint {
    #[prost(string, optional, tag = "1")]
    pub name: Option<String>,
    #[prost(int32, optional, tag = "2")]
    pub port: Option<i32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, prost::Enumeration)]
#[repr(i32)]
pub enum TerminalPacketType {
    KeepAlive = 0,
    TerminalBuffer = 1,
    TerminalInfo = 2,
    PortForwardDestinationRequest = 5,
    PortForwardDestinationResponse = 6,
    PortForwardData = 7,
    TerminalUserInfo = 8,
    TerminalInit = 9,
    JumphostInit = 10,
    TerminalClose = 11,
    TerminalExitStatus = 12,
    TerminalSocketConnect = 13,
}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct TerminalBuffer {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub buffer: Option<Vec<u8>>,
    #[prost(bool, optional, default = "false", tag = "2")]
    pub is_stderr: Option<bool>,
}

impl Drop for TerminalBuffer {
    fn drop(&mut self) {
        self.buffer.zeroize();
    }
}

impl ZeroizeOnDrop for TerminalBuffer {}

#[derive(Clone, PartialEq, Message)]
pub struct TerminalExitStatus {
    #[prost(int32, optional, tag = "1")]
    pub exitcode: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct TerminalInfo {
    #[prost(string, optional, tag = "1")]
    pub id: Option<String>,
    #[prost(int32, optional, tag = "2")]
    pub row: Option<i32>,
    #[prost(int32, optional, tag = "3")]
    pub column: Option<i32>,
    #[prost(int32, optional, tag = "4")]
    pub width: Option<i32>,
    #[prost(int32, optional, tag = "5")]
    pub height: Option<i32>,
    #[prost(enumeration = "TerminalCommand", optional, default = "None", tag = "6")]
    pub command: Option<i32>,
    #[prost(int32, optional, default = "0", tag = "7")]
    pub commandversion: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PortForwardSourceRequest {
    #[prost(message, optional, tag = "1")]
    pub source: Option<SocketEndpoint>,
    #[prost(message, optional, tag = "2")]
    pub destination: Option<SocketEndpoint>,
    #[prost(string, optional, tag = "3")]
    pub environmentvariable: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PortForwardSourceResponse {
    #[prost(string, optional, tag = "1")]
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PortForwardDestinationRequest {
    #[prost(message, optional, tag = "1")]
    pub destination: Option<SocketEndpoint>,
    #[prost(int32, optional, tag = "2")]
    pub fd: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PortForwardDestinationResponse {
    #[prost(int32, optional, tag = "1")]
    pub clientfd: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub socketid: Option<i32>,
    #[prost(string, optional, tag = "3")]
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct PortForwardData {
    #[prost(bool, optional, tag = "1")]
    pub sourcetodestination: Option<bool>,
    #[prost(int32, optional, tag = "2")]
    pub socketid: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub buffer: Option<Vec<u8>>,
    #[prost(string, optional, tag = "4")]
    pub error: Option<String>,
    #[prost(bool, optional, tag = "5")]
    pub closed: Option<bool>,
    #[prost(bool, optional, tag = "6")]
    pub half_close: Option<bool>,
}

impl Drop for PortForwardData {
    fn drop(&mut self) {
        self.buffer.zeroize();
        self.error.zeroize();
    }
}

impl ZeroizeOnDrop for PortForwardData {}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct X11ForwardRequest {
    #[prost(string, optional, tag = "1")]
    pub destination: Option<String>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub cookie: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "3")]
    pub screen: Option<i32>,
}

impl Drop for X11ForwardRequest {
    fn drop(&mut self) {
        self.cookie.zeroize();
    }
}

impl ZeroizeOnDrop for X11ForwardRequest {}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct InitialPayload {
    #[prost(bool, optional, default = "false", tag = "1")]
    pub jumphost: Option<bool>,
    #[prost(message, repeated, tag = "2")]
    pub reversetunnels: Vec<PortForwardSourceRequest>,
    #[prost(map = "string, string", tag = "3")]
    pub environmentvariables: HashMap<String, String>,
    #[prost(bool, optional, default = "false", tag = "4")]
    pub no_pty: Option<bool>,
    #[prost(string, optional, tag = "5")]
    pub command: Option<String>,
    #[prost(bool, optional, default = "false", tag = "6")]
    pub supports_exit_status: Option<bool>,
    #[prost(bool, optional, default = "false", tag = "7")]
    pub no_shell: Option<bool>,
    #[prost(int32, optional, tag = "8")]
    pub disconnect_timeout_seconds: Option<i32>,
    #[prost(message, optional, tag = "9")]
    pub x11: Option<X11ForwardRequest>,
}

impl Drop for InitialPayload {
    fn drop(&mut self) {
        for value in self.environmentvariables.values_mut() {
            value.zeroize();
        }
        self.command.zeroize();
    }
}

impl ZeroizeOnDrop for InitialPayload {}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct InitialResponse {
    #[prost(string, optional, tag = "1")]
    pub error: Option<String>,
    #[prost(bool, optional, tag = "2")]
    pub x11_ready: Option<bool>,
}

impl Drop for InitialResponse {
    fn drop(&mut self) {
        self.error.zeroize();
    }
}

impl ZeroizeOnDrop for InitialResponse {}

#[derive(Clone, PartialEq, Message)]
pub struct ConfigParams {
    #[prost(int32, optional, tag = "1")]
    pub vlevel: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub minloglevel: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct TermInit {
    #[prost(string, repeated, tag = "1")]
    pub environmentnames: Vec<String>,
    #[prost(string, repeated, tag = "2")]
    pub environmentvalues: Vec<String>,
    #[prost(bool, optional, default = "false", tag = "3")]
    pub no_pty: Option<bool>,
    #[prost(string, optional, tag = "4")]
    pub command: Option<String>,
    #[prost(bool, optional, default = "false", tag = "5")]
    pub no_shell: Option<bool>,
    #[prost(bool, optional, default = "false", tag = "6")]
    pub hadreversetunnels: Option<bool>,
    #[prost(int32, optional, tag = "7")]
    pub disconnect_timeout_seconds: Option<i32>,
}

impl Drop for TermInit {
    fn drop(&mut self) {
        self.environmentvalues.zeroize();
        self.command.zeroize();
    }
}

impl ZeroizeOnDrop for TermInit {}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
pub struct TerminalUserInfo {
    #[prost(string, optional, tag = "1")]
    pub id: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub passkey: Option<String>,
    #[prost(int64, optional, tag = "3")]
    pub uid: Option<i64>,
    #[prost(int64, optional, tag = "4")]
    pub gid: Option<i64>,
    #[prost(int64, optional, tag = "5")]
    pub fd: Option<i64>,
    #[prost(bool, optional, tag = "6")]
    pub ptyactive: Option<bool>,
    #[prost(bool, optional, default = "false", tag = "7")]
    pub hadreversetunnels: Option<bool>,
    #[prost(int32, optional, tag = "8")]
    pub disconnect_timeout_seconds: Option<i32>,
    #[prost(bool, optional, tag = "9")]
    pub supports_socket_connect: Option<bool>,
}

impl Drop for TerminalUserInfo {
    fn drop(&mut self) {
        self.id.zeroize();
        self.passkey.zeroize();
    }
}

impl ZeroizeOnDrop for TerminalUserInfo {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, prost::Enumeration)]
#[repr(i32)]
pub enum TerminalCommand {
    None = 0,
    KillSession = 1,
}

pub(crate) fn malformed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid ET protocol message")
}

// SocketHandler writes the native signed length directly. BackedReader
// uses a different wire format with an int32 in network order.
pub(crate) async fn read_proto<T: Message + Default>(
    stream: &mut (impl AsyncRead + Unpin),
    limit: usize,
) -> io::Result<T> {
    let mut prefix = [0; 8];
    stream.read_exact(&mut prefix).await?;
    let length = usize::try_from(i64::from_ne_bytes(prefix)).map_err(|_| malformed())?;
    if length > limit {
        return Err(malformed());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(length.min(8192)));
    if stream.take(length as u64).read_to_end(&mut bytes).await? != length {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    T::decode(bytes.as_slice()).map_err(|_| malformed())
}

pub(crate) async fn write_proto<T: Message>(
    stream: &mut (impl AsyncWrite + Unpin),
    message: &T,
    limit: usize,
) -> io::Result<()> {
    let length = message.encoded_len();
    if length > limit {
        return Err(malformed());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(length));
    message.encode(&mut *bytes).map_err(|_| malformed())?;
    stream.write_all(&(length as i64).to_ne_bytes()).await?;
    stream.write_all(&bytes).await
}

pub(crate) struct Packet {
    pub kind: u8,
    pub payload: Zeroizing<Vec<u8>>,
}

impl Packet {
    pub fn empty(kind: impl Into<u8>) -> Self {
        Self {
            kind: kind.into(),
            payload: Zeroizing::new(Vec::new()),
        }
    }

    pub fn message(kind: impl Into<u8>, message: &impl Message) -> Self {
        Self {
            kind: kind.into(),
            payload: Zeroizing::new(message.encode_to_vec()),
        }
    }

    pub fn decode<T: Message + Default>(&self) -> io::Result<T> {
        T::decode(self.payload.as_slice()).map_err(|_| malformed())
    }
}

impl From<TerminalPacketType> for u8 {
    fn from(kind: TerminalPacketType) -> Self {
        kind as u8
    }
}

impl From<EtPacketType> for u8 {
    fn from(kind: EtPacketType) -> Self {
        kind as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sequence_header_uses_native_int64_length_and_proto2_field_tags() {
        let header = SequenceHeader {
            sequence_number: Some(150),
            reset: Some(true),
            reset_salt: Some(vec![0xff, 0]),
        };
        let mut wire = Vec::new();
        write_proto(&mut wire, &header, MAX_HANDSHAKE_BYTES)
            .await
            .unwrap();
        assert_eq!(&wire[..8], &9i64.to_ne_bytes());
        assert_eq!(&wire[8..], &[8, 0x96, 1, 16, 1, 26, 2, 0xff, 0]);
        assert_eq!(
            read_proto::<SequenceHeader>(&mut [0xff; 8].as_slice(), MAX_HANDSHAKE_BYTES)
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData,
        );
    }
}
