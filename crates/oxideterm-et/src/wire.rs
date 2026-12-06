// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Private host/helper stdio protocol. This is distinct from ET's TCP wire.

use crate::EtTunnelSpec;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt, io};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::{ZeroizeOnDrop, Zeroizing};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 128 * 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum EtIpFamily {
    #[default]
    Auto,
    Ipv4,
    Ipv6,
}

#[derive(Debug, thiserror::Error)]
#[error("Invalid ET session credentials")]
pub struct EtCredentialError;

#[derive(ZeroizeOnDrop)]
pub struct EtSessionCredentials {
    client_id: Zeroizing<String>,
    passkey: Zeroizing<String>,
}

impl EtSessionCredentials {
    pub fn new(
        client_id: Zeroizing<String>,
        passkey: Zeroizing<String>,
    ) -> Result<Self, EtCredentialError> {
        if client_id.len() != 16
            || passkey.len() != 32
            || !client_id
                .bytes()
                .chain(passkey.bytes())
                .all(|b| b.is_ascii_alphanumeric())
        {
            return Err(EtCredentialError);
        }
        Ok(Self { client_id, passkey })
    }

    pub fn parse(line: &str) -> Result<Self, EtCredentialError> {
        let (id, key) = line
            .strip_prefix("IDPASSKEY:")
            .and_then(|line| line.split_once('/'))
            .ok_or(EtCredentialError)?;
        Self::new(Zeroizing::new(id.into()), Zeroizing::new(key.into()))
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }
    pub fn passkey(&self) -> &str {
        &self.passkey
    }

    #[cfg(feature = "host")]
    pub(crate) fn into_parts(mut self) -> (Zeroizing<String>, Zeroizing<String>) {
        (
            std::mem::take(&mut self.client_id),
            std::mem::take(&mut self.passkey),
        )
    }
}

impl fmt::Debug for EtSessionCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EtSessionCredentials([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EtConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EtTunnelState {
    Listening,
    Active,
    Failed,
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EtShutdownOutcome {
    Detached,
    Acknowledged,
    PeerRequested,
    TimedOut,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Start {
        version: u32,
        host: String,
        port: u16,
        ip_family: EtIpFamily,
        columns: u16,
        rows: u16,
        client_id: Zeroizing<String>,
        passkey: Zeroizing<String>,
        disconnect_timeout_secs: Option<u32>,
        local_tunnels: Vec<EtTunnelSpec>,
        reverse_tunnels: Vec<EtTunnelSpec>,
        env: HashMap<String, String>,
        #[serde(default)]
        jumphost: bool,
    },
    Resize {
        columns: u16,
        rows: u16,
    },
    Shutdown {
        kill_remote: bool,
    },
    #[serde(skip)]
    Input(Zeroizing<Vec<u8>>),
}

#[derive(Serialize, Deserialize)]
pub enum Event {
    Ready {
        version: u32,
    },
    ConnectionStateChanged(EtConnectionState),
    RoundTripEstimate(u16),
    TunnelStateChanged {
        tunnel_id: usize,
        active_connections: usize,
        state: EtTunnelState,
        error: Option<String>,
    },
    ExitStatus(i32),
    Closed(EtShutdownOutcome),
    Failed(String),
    #[serde(skip)]
    Output(Zeroizing<Vec<u8>>),
}

pub trait Frame: Sized + Serialize + for<'de> Deserialize<'de> {
    fn raw(&self) -> Option<(u8, &[u8])>;
    fn from_raw(kind: u8, bytes: Zeroizing<Vec<u8>>) -> io::Result<Self>;
}

impl Frame for Request {
    fn raw(&self) -> Option<(u8, &[u8])> {
        match self {
            Self::Input(bytes) => Some((1, bytes)),
            _ => None,
        }
    }
    fn from_raw(kind: u8, bytes: Zeroizing<Vec<u8>>) -> io::Result<Self> {
        if kind == 1 {
            Ok(Self::Input(bytes))
        } else {
            Err(invalid())
        }
    }
}

impl Frame for Event {
    fn raw(&self) -> Option<(u8, &[u8])> {
        match self {
            Self::Output(bytes) => Some((2, bytes)),
            _ => None,
        }
    }
    fn from_raw(kind: u8, bytes: Zeroizing<Vec<u8>>) -> io::Result<Self> {
        if kind == 2 {
            Ok(Self::Output(bytes))
        } else {
            Err(invalid())
        }
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid ET plugin frame")
}

pub async fn write_frame<W: AsyncWrite + Unpin, T: Frame>(
    writer: &mut W,
    value: &T,
) -> io::Result<()> {
    let mut json = Zeroizing::new(Vec::new());
    let (kind, bytes) = match value.raw() {
        Some(raw) => raw,
        None => {
            serde_json::to_writer(&mut *json, value).map_err(|_| invalid())?;
            (0, json.as_slice())
        }
    };
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(invalid());
    }
    writer.write_u8(kind).await?;
    writer.write_u32(bytes.len() as u32).await?;
    writer.write_all(bytes).await?;
    writer.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin, T: Frame>(reader: &mut R) -> io::Result<T> {
    let kind = reader.read_u8().await?;
    let length = reader.read_u32().await? as usize;
    if kind > 2 || length > MAX_FRAME_BYTES {
        return Err(invalid());
    }
    let mut bytes = Zeroizing::new(vec![0; length]);
    reader.read_exact(&mut bytes).await?;
    if kind == 0 {
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    } else {
        T::from_raw(kind, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stdio_frames_keep_binary_directions_and_size_limits() {
        let mut encoded = Vec::new();
        write_frame(
            &mut encoded,
            &Request::Input(Zeroizing::new(vec![0xff, 0, 0x1b])),
        )
        .await
        .unwrap();
        assert_eq!(encoded, [1, 0, 0, 0, 3, 0xff, 0, 0x1b]);
        let ready_output = [2, 0, 0, 0, 3, 0xff, 0, 0x1b];
        let Event::Output(output) = read_frame(&mut ready_output.as_slice()).await.unwrap() else {
            panic!("expected a binary output frame");
        };
        assert_eq!(*output, [0xff, 0, 0x1b]);
        for invalid in [
            encoded.as_slice(),
            &[2, 0, 2, 0, 1],
            b"\0\0\0\0\x0f{\"Output\":[32]}",
        ] {
            assert_eq!(
                read_frame::<_, Event>(&mut &*invalid)
                    .await
                    .err()
                    .unwrap()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
