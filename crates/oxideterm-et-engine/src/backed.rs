// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    crypto::{EPOCH_SALT_BYTES, EtCrypto, TAG_BYTES},
    proto::{CatchupBuffer, MAX_PACKET_BYTES, Packet, malformed},
};
use bytes::{Buf, Bytes, BytesMut};
use std::{collections::VecDeque, io};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const BACKUP_BYTES: usize = 64 * 1024 * 1024;
const HEADER_BYTES: usize = 2;
const MIN_PACKET_BYTES: usize = HEADER_BYTES + TAG_BYTES;

pub struct BackedWriter {
    crypto: EtCrypto,
    sequence: i32,
    backup: VecDeque<Bytes>,
    backup_bytes: usize,
}

impl BackedWriter {
    pub fn new(crypto: EtCrypto) -> Self {
        Self {
            crypto,
            sequence: 0,
            backup: VecDeque::new(),
            backup_bytes: 0,
        }
    }

    pub fn sequence(&self) -> i32 {
        self.sequence
    }

    pub(crate) async fn write(
        &mut self,
        stream: &mut (impl AsyncWrite + Unpin),
        packet: Packet,
    ) -> io::Result<()> {
        self.stage(packet)?.send(stream).await
    }

    pub(crate) fn stage(&mut self, packet: Packet) -> io::Result<PendingWrite> {
        if packet.payload.len() > BACKUP_BYTES - MIN_PACKET_BYTES {
            return Err(malformed());
        }
        let length = packet.payload.len() + MIN_PACKET_BYTES;
        self.sequence = self.sequence.checked_add(1).ok_or_else(malformed)?;
        let mut frame = Vec::with_capacity(length);
        frame.extend_from_slice(&[1, packet.kind]);
        frame.extend_from_slice(&self.crypto.encrypt(&packet.payload));
        self.backup_bytes += frame.len();
        // Retain the complete ciphertext even if the socket writes only a prefix.
        let frame = Bytes::from(frame);
        self.backup.push_back(frame.clone());
        self.revive();
        Ok(PendingWrite {
            prefix: (length as u32).to_be_bytes(),
            frame,
            offset: 0,
        })
    }

    pub fn recover(&self, last_valid_seq: i32) -> io::Result<CatchupBuffer> {
        let count = self
            .sequence
            .checked_sub(last_valid_seq)
            .filter(|_| last_valid_seq >= 0)
            .and_then(|count| usize::try_from(count).ok())
            .filter(|count| *count <= self.backup.len())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ET recovery history is unavailable",
                )
            })?;
        let skip = self.backup.len() - count;
        Ok(CatchupBuffer {
            buffer: self
                .backup
                .iter()
                .skip(skip)
                .map(|frame| frame.to_vec())
                .collect(),
        })
    }

    pub fn revive(&mut self) {
        while self.backup_bytes > BACKUP_BYTES {
            self.backup_bytes -= self.backup.pop_front().expect("nonempty backup").len();
        }
    }

    pub fn reset(&mut self, salt: &[u8; EPOCH_SALT_BYTES]) {
        self.crypto.rekey(salt);
        self.sequence = 0;
        self.backup.clear();
        self.backup_bytes = 0;
    }
}

pub(crate) struct PendingWrite {
    prefix: [u8; 4],
    frame: Bytes,
    offset: usize,
}

impl PendingWrite {
    pub(crate) async fn send(&mut self, stream: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
        let end = self.prefix.len() + self.frame.len();
        while self.offset < end {
            let bytes = if self.offset < self.prefix.len() {
                &self.prefix[self.offset..]
            } else {
                &self.frame[self.offset - self.prefix.len()..]
            };
            // Unlike write_all, write lets the event loop keep the offset when
            // a read or stdio command wins the select.
            let count = stream.write(bytes).await?;
            if count == 0 {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            self.offset += count;
        }
        Ok(())
    }
}

pub struct BackedReader {
    crypto: EtCrypto,
    sequence: i32,
    partial: BytesMut,
    pending: VecDeque<Vec<u8>>,
}

impl BackedReader {
    pub fn new(crypto: EtCrypto) -> Self {
        Self {
            crypto,
            sequence: 0,
            partial: BytesMut::new(),
            pending: VecDeque::new(),
        }
    }

    pub fn sequence(&self) -> i32 {
        self.sequence
    }

    pub fn revive(&mut self, catchup: CatchupBuffer) {
        self.partial.clear();
        // Only authenticated packets are counted; unconsumed catchup is replayed
        // by the peer if this socket also disappears.
        self.pending = catchup.buffer.into();
    }

    pub fn reset(&mut self, salt: &[u8; EPOCH_SALT_BYTES]) {
        self.crypto.rekey(salt);
        self.sequence = 0;
        self.revive(CatchupBuffer::default());
    }

    pub(crate) async fn read(
        &mut self,
        stream: &mut (impl AsyncRead + Unpin),
    ) -> io::Result<Packet> {
        if let Some(frame) = self.pending.pop_front() {
            return self.decode(&frame);
        }
        self.read_to(stream, 4).await?;
        let size = u32::from_be_bytes(self.partial[..4].try_into().unwrap()) as usize;
        if !(MIN_PACKET_BYTES..=MAX_PACKET_BYTES).contains(&size) {
            return Err(malformed());
        }
        self.read_to(stream, 4 + size).await?;
        self.partial.advance(4);
        let frame = self.partial.split_to(size);
        self.decode(&frame)
    }

    async fn read_to(
        &mut self,
        stream: &mut (impl AsyncRead + Unpin),
        length: usize,
    ) -> io::Result<()> {
        while self.partial.len() < length {
            let remaining = length - self.partial.len();
            self.partial.reserve(remaining.min(8192));
            // read_buf is cancel-safe; a losing select branch leaves the prefix here.
            if (&mut *stream)
                .take(remaining as u64)
                .read_buf(&mut self.partial)
                .await?
                == 0
            {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
        }
        Ok(())
    }

    fn decode(&mut self, frame: &[u8]) -> io::Result<Packet> {
        if !(MIN_PACKET_BYTES..=MAX_PACKET_BYTES).contains(&frame.len()) || frame[0] == 0 {
            return Err(malformed());
        }
        let sequence = self.sequence.checked_add(1).ok_or_else(malformed)?;
        let payload = self.crypto.decrypt(&frame[HEADER_BYTES..])?;
        self.sequence = sequence;
        Ok(Packet {
            kind: frame[1],
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::TerminalPacketType;
    use zeroize::Zeroizing;

    #[tokio::test]
    async fn catchup_replays_only_unacknowledged_packets_after_partial_frame() {
        let key = b"0123456789abcdefghijklmnopqrstuv";
        let mut writer = BackedWriter::new(EtCrypto::new(key, 0));
        let mut reader = BackedReader::new(EtCrypto::new(key, 0));
        let mut first = Vec::new();
        let mut lost = Vec::new();
        for (body, wire) in [(b"first", &mut first), (b"later", &mut lost)] {
            writer
                .write(
                    wire,
                    Packet {
                        kind: TerminalPacketType::TerminalBuffer as u8,
                        payload: Zeroizing::new(body.to_vec()),
                    },
                )
                .await
                .unwrap();
        }
        assert_eq!(&first[..6], &[0, 0, 0, 23, 1, 1]);
        assert_eq!(
            reader
                .read(&mut first.as_slice())
                .await
                .unwrap()
                .payload
                .as_slice(),
            b"first"
        );
        assert_eq!(
            reader.read(&mut &lost[..7]).await.err().unwrap().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(reader.sequence(), 1);
        let catchup = writer.recover(reader.sequence()).unwrap();
        assert_eq!(catchup.buffer, [lost[4..].to_vec()]);
        assert_eq!(
            writer.recover(3).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        reader.revive(catchup);
        assert_eq!(
            reader
                .read(&mut [].as_slice())
                .await
                .unwrap()
                .payload
                .as_slice(),
            b"later"
        );
        assert_eq!(reader.sequence(), 2);
        assert_eq!(writer.recover(2).unwrap().buffer, Vec::<Vec<u8>>::new());
    }
}
