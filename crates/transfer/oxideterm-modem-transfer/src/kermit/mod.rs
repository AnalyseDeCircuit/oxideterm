// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

pub mod attributes;
pub mod checksum;
pub mod encoding;
pub mod negotiation;
pub mod packet;
pub mod receiver;
pub mod sender;
mod text;
pub mod window;

pub use receiver::{
    KermitFileHeader, KermitReceiveTarget, receive_kermit, receive_kermit_detected,
};
pub use sender::{
    KermitSendReport, KermitSendStreamEntry, send_kermit_stream, send_kermit_stream_with_report,
};
pub use text::KermitCharset;

use std::time::Duration;

use crate::{ModemError, ModemIo, ModemTransferError};
use encoding::KermitEncodingParams;
use negotiation::KermitSessionParams;
use packet::KermitPacket;

const MAX_RETRIES: usize = 10;
pub(crate) const KERMIT_CANCEL_BYTES: &[u8] = b"\x01, ECancelled,\r";
// U-Boot's k_recv exits on Ctrl+C rather than a Kermit Error packet.
pub(crate) const KERMIT_UBOOT_CANCEL_BYTES: &[u8] = b"\x03\x03\x03";

fn validate_name(name: &str, recursive: bool) -> Result<(), ModemError> {
    if (!recursive && name.contains('/'))
        || name.contains(['\\', '\0', ':'])
        || name.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(ModemError::InvalidFileName);
    }
    Ok(())
}

// The transport can cancel without access to the negotiated check type.
// MARK cannot occur inside encoded data, so this Type-1 abort is unambiguous.
struct CancelAware<'a, I> {
    io: &'a mut I,
    matched: usize,
}

impl<I: ModemIo> ModemIo for CancelAware<'_, I> {
    fn read_byte(&mut self, timeout: Duration) -> Result<u8, ModemTransferError> {
        let byte = self.io.read_byte(timeout)?;
        if byte == KERMIT_CANCEL_BYTES[self.matched] {
            self.matched += 1;
            // The packet reader stops at CHECK, before the optional CR.
            if self.matched == KERMIT_CANCEL_BYTES.len() - 1 {
                return Err(ModemTransferError::Cancelled);
            }
        } else {
            self.matched = usize::from(byte == SOH);
        }
        Ok(byte)
    }

    fn read_buffered(&mut self, out: &mut Vec<u8>, limit: usize, stop: impl Fn(u8) -> bool) {
        // A partially matched abort must continue through read_byte. Otherwise only
        // MARK can start one; leave it queued for cancellation and resynchronization.
        if self.matched == 0 {
            self.io
                .read_buffered(out, limit, |byte| byte == SOH || stop(byte));
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), ModemTransferError> {
        self.io.write_all(bytes)
    }
}

fn read_peer(
    io: &mut impl ModemIo,
    config: &KermitConfig,
    timeout: Duration,
    check: KermitCheckType,
) -> Result<KermitPacket, ModemTransferError> {
    let mut input = CancelAware { io, matched: 0 };
    let packet = packet::read_packet(
        &mut input,
        timeout,
        config.baud_rate,
        check,
        config.max_packet_len,
        SOH,
    )?;
    if packet.packet_type == KermitPacketType::Error {
        return Err(ModemTransferError::Cancelled);
    }
    Ok(packet)
}

impl KermitSessionParams {
    fn encoding(&self, qctl: u8, mode: KermitTransferMode) -> KermitEncodingParams {
        KermitEncodingParams {
            qctl,
            mode,
            qbin: self.qbin,
            rept: self.rept,
            max_data_len: self.send_max_data_len,
        }
    }

    fn wire(&self, packet: &KermitPacket) -> Result<Vec<u8>, ModemError> {
        if packet.data.len() > self.send_max_data_len {
            return Err(ModemError::InvalidLength);
        }
        packet::encode_packet(
            packet,
            self.check_type,
            self.send_eol,
            self.send_npad,
            self.send_padc,
            self.long_packets,
        )
    }

    fn reply(
        &self,
        io: &mut impl ModemIo,
        seq: u8,
        packet_type: KermitPacketType,
        data: Vec<u8>,
    ) -> Result<(), ModemTransferError> {
        io.write_all(&self.wire(&KermitPacket {
            seq,
            packet_type,
            data,
        })?)
    }
}

pub const SOH: u8 = 1;
pub const CR: u8 = 13;
pub const DEFAULT_CTL: u8 = b'#';
pub const DEFAULT_QBIN: u8 = b'&';
pub const DEFAULT_REPT: u8 = b'~';
pub const MAX_PACKET_LEN: usize = 9024;
pub const SHORT_MAX: usize = 94;
// Official Kermit short-packet LEN counts SEQ + TYPE + DATA + CHECK (bytes after LEN).
const SHORT_OVERHEAD: usize = 2;

pub fn tochar(x: u8) -> Result<u8, ModemError> {
    match x {
        0..=94 => Ok(x + 32),
        _ => Err(ModemError::InvalidLength),
    }
}

pub fn unchar(c: u8) -> Result<u8, ModemError> {
    match c {
        32..=126 => Ok(c - 32),
        _ => Err(ModemError::InvalidLength),
    }
}

pub const fn ctl(b: u8) -> u8 {
    b ^ 0x40
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum KermitPacketType {
    SendInit = b'S',
    Ack = b'Y',
    Nak = b'N',
    FileHeader = b'F',
    Data = b'D',
    Eof = b'Z',
    Break = b'B',
    Error = b'E',
    Attributes = b'A',
    ReceiveInit = b'R',
    ServerInit = b'I',
    TextHeader = b'X',
}

impl From<KermitPacketType> for u8 {
    fn from(value: KermitPacketType) -> Self {
        value as u8
    }
}

impl TryFrom<u8> for KermitPacketType {
    type Error = ModemError;

    fn try_from(value: u8) -> Result<Self, ModemError> {
        match value {
            b'S' => Ok(Self::SendInit),
            b'Y' => Ok(Self::Ack),
            b'N' => Ok(Self::Nak),
            b'F' => Ok(Self::FileHeader),
            b'D' => Ok(Self::Data),
            b'Z' => Ok(Self::Eof),
            b'B' => Ok(Self::Break),
            b'E' => Ok(Self::Error),
            b'A' => Ok(Self::Attributes),
            b'R' => Ok(Self::ReceiveInit),
            b'I' => Ok(Self::ServerInit),
            b'X' => Ok(Self::TextHeader),
            _ => Err(ModemError::InvalidFrameType),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KermitTransferMode {
    Binary,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KermitCheckType {
    Type1 = 1,
    Type2 = 2,
    Type3 = 3,
}

impl KermitCheckType {
    pub const fn wire_char(self) -> u8 {
        b'0' + self as u8
    }

    pub const fn byte_len(self) -> usize {
        self as usize
    }
}

impl TryFrom<u8> for KermitCheckType {
    type Error = ModemError;

    fn try_from(value: u8) -> Result<Self, ModemError> {
        match value {
            b'1' => Ok(Self::Type1),
            b'2' => Ok(Self::Type2),
            b'3' => Ok(Self::Type3),
            _ => Err(ModemError::InvalidFrameEncoding),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KermitConfig {
    pub request_resume: bool,
    pub recursive: bool,
    pub streaming: bool,
    pub charset: KermitCharset,
    pub max_packet_len: usize,
    pub timeout: Duration,
    pub baud_rate: Option<u32>,
    pub final_ack_linger: Duration,
    pub window_size: u8,
    pub check_type: KermitCheckType,
    pub enable_long_packets: bool,
    pub enable_sliding_window: bool,
    pub enable_attributes: bool,
    pub enable_resend: bool,
    pub enable_repeat_compression: bool,
    pub enable_8bit_quoting_if_needed: bool,
    pub seven_bit: bool,
    pub mode: KermitTransferMode,
}

impl Default for KermitConfig {
    fn default() -> Self {
        Self {
            request_resume: false,
            recursive: false,
            streaming: false,
            charset: KermitCharset::Transparent,
            max_packet_len: MAX_PACKET_LEN,
            timeout: Duration::from_secs(5),
            baud_rate: None,
            final_ack_linger: Duration::from_millis(500),
            window_size: 4,
            check_type: KermitCheckType::Type3,
            enable_long_packets: true,
            enable_sliding_window: true,
            enable_attributes: true,
            enable_resend: true,
            enable_repeat_compression: true,
            enable_8bit_quoting_if_needed: true,
            seven_bit: false,
            mode: KermitTransferMode::Binary,
        }
    }
}

impl KermitConfig {
    pub fn basic_uboot() -> Self {
        Self {
            max_packet_len: MAX_PACKET_LEN,
            final_ack_linger: Duration::from_millis(250),
            window_size: 1,
            check_type: KermitCheckType::Type1,
            enable_long_packets: true,
            enable_sliding_window: false,
            enable_attributes: false,
            enable_resend: false,
            enable_repeat_compression: false,
            enable_8bit_quoting_if_needed: false,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffered_body_stops_before_peer_abort_and_leaves_shell_output() {
        let mut transfer = crate::ModemTransfer::new(b"body\x01, ECancelled,\rprompt");
        let mut io = CancelAware {
            io: &mut transfer,
            matched: 0,
        };
        let mut out = Vec::new();
        io.read_buffered(&mut out, 64, |_| false);
        assert_eq!(out, b"body");
        assert!(matches!(
            packet::read_packet(
                &mut io,
                Duration::ZERO,
                None,
                KermitCheckType::Type3,
                MAX_PACKET_LEN,
                SOH
            ),
            Err(ModemTransferError::Cancelled)
        ));
        assert_eq!(transfer.drain_remote_output(), b"\rprompt");
    }

    #[test]
    fn length_digits_stop_at_printable_ascii() {
        assert_eq!(tochar(94), Ok(b'~'));
        assert_eq!(tochar(95), Err(ModemError::InvalidLength));
        assert_eq!(unchar(b' '), Ok(0));
        for byte in [31, 127] {
            assert_eq!(unchar(byte), Err(ModemError::InvalidLength));
        }
    }
}
