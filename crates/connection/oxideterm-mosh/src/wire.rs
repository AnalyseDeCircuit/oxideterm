// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Versioned private pipe between the terminal owner and the Mosh engine.

use crate::MoshIpFamily;
use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShutdownOutcome {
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
        family: MoshIpFamily,
        columns: u16,
        rows: u16,
        key: Zeroizing<String>,
    },
    Input {
        prediction_id: u64,
        bytes: Zeroizing<Vec<u8>>,
    },
    Resize {
        columns: u16,
        rows: u16,
    },
    NetworkResume,
    Shutdown,
}

#[derive(Serialize, Deserialize)]
pub enum Event {
    Ready {
        version: u32,
        #[serde(default)]
        network_resume: bool,
    },
    Output(Zeroizing<Vec<u8>>),
    RemoteResize {
        columns: u16,
        rows: u16,
    },
    ConnectionStateChanged(ConnectionState),
    RoundTripEstimate(u16),
    PredictionAcknowledged(u64),
    RemoteStateAdvanced(u64),
    Closed(ShutdownOutcome),
    Failed,
}

// Input and output stay raw bytes; JSON is used only for small control frames.
pub trait Frame: Sized + Serialize + for<'de> Deserialize<'de> {
    fn raw(&self) -> Option<(u8, Option<u64>, &[u8])>;
    fn from_raw(kind: u8, bytes: Zeroizing<Vec<u8>>) -> io::Result<Self>;
}

impl Frame for Request {
    fn raw(&self) -> Option<(u8, Option<u64>, &[u8])> {
        match self {
            Self::Input {
                prediction_id,
                bytes,
            } => Some((1, Some(*prediction_id), bytes)),
            _ => None,
        }
    }

    fn from_raw(kind: u8, bytes: Zeroizing<Vec<u8>>) -> io::Result<Self> {
        if kind != 1 || bytes.len() < 8 {
            return Err(invalid());
        }
        Ok(Self::Input {
            prediction_id: u64::from_be_bytes(bytes[..8].try_into().unwrap()),
            bytes: Zeroizing::new(bytes[8..].to_vec()),
        })
    }
}

impl Frame for Event {
    fn raw(&self) -> Option<(u8, Option<u64>, &[u8])> {
        match self {
            Self::Output(bytes) => Some((2, None, bytes)),
            _ => None,
        }
    }
    fn from_raw(kind: u8, bytes: Zeroizing<Vec<u8>>) -> io::Result<Self> {
        if kind != 2 {
            return Err(invalid());
        }
        Ok(Self::Output(bytes))
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid Mosh plugin frame")
}

pub async fn write_frame<W: AsyncWrite + Unpin, T: Frame>(
    writer: &mut W,
    value: &T,
) -> io::Result<()> {
    let json;
    let (kind, prediction, bytes) = match value.raw() {
        Some(raw) => raw,
        None => {
            json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| invalid())?);
            (0, None, json.as_slice())
        }
    };
    let length = bytes
        .len()
        .saturating_add(if prediction.is_some() { 8 } else { 0 });
    if length > MAX_FRAME_BYTES {
        return Err(invalid());
    }
    let mut header = [0; 13];
    header[0] = kind;
    header[1..5].copy_from_slice(&(length as u32).to_be_bytes());
    let end = if let Some(id) = prediction {
        header[5..].copy_from_slice(&id.to_be_bytes());
        13
    } else {
        5
    };
    writer.write_all(&header[..end]).await?;
    writer.write_all(bytes).await?;
    writer.flush().await
}

pub async fn read_frame<R: AsyncRead + Unpin, T: Frame>(reader: &mut R) -> io::Result<T> {
    let kind = reader.read_u8().await?;
    let length = reader.read_u32().await? as usize;
    if length > MAX_FRAME_BYTES {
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
    async fn raw_input_has_a_fixed_binary_contract_and_rejects_oversized_frames() {
        let request = Request::Input {
            prediction_id: 7,
            bytes: Zeroizing::new(vec![0, 0xff, 0x1b]),
        };
        let mut encoded = Vec::new();
        write_frame(&mut encoded, &request).await.unwrap();
        assert_eq!(
            encoded,
            [1, 0, 0, 0, 11, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0xff, 0x1b]
        );
        let oversized = [2, 0, 1, 0, 1];
        assert_eq!(
            read_frame::<_, Event>(&mut oversized.as_slice())
                .await
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
        let truncated = [1, 0, 0, 0, 2, 1, 2];
        assert_eq!(
            read_frame::<_, Request>(&mut truncated.as_slice())
                .await
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
