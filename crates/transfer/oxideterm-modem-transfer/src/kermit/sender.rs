// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};

use super::attributes::{KermitAttributeReply, KermitFileAttributes};
use super::encoding::{encode_packet_data, encode_shifted};
use super::negotiation::{KermitInitParams, KermitSessionParams};
use super::packet::{KermitPacket, encode_packet};
use super::text::{KermitCharset, Transcoder};
use super::window::{SendWindow, next};
use super::{
    CR, KermitCheckType, KermitConfig, KermitPacketType::*, KermitTransferMode, MAX_RETRIES,
    read_peer, validate_name,
};
use crate::{ModemError, ModemIo, ModemTransferError};

#[derive(Debug)]
pub struct KermitSendStreamEntry<R> {
    pub file_name: String,
    pub file_size: u64,
    pub mtime_utc: Option<String>,
    pub identity: Option<String>,
    pub permissions: Option<u32>,
    pub mode: KermitTransferMode,
    pub reader: R,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KermitSendReport {
    /// Source bytes transferred for completed files, excluding resumed prefixes.
    pub bytes_sent: u64,
    pub completed_files: u64,
    pub skipped_files: Vec<String>,
}

pub fn send_kermit_stream<I: ModemIo, R: Read + Seek>(
    io: &mut I,
    entries: &mut [KermitSendStreamEntry<R>],
    config: &KermitConfig,
) -> Result<u64, ModemTransferError> {
    Ok(send_kermit_stream_with_report(io, entries, config)?.bytes_sent)
}

fn wire_timeout(
    config: &KermitConfig,
    idle: std::time::Duration,
    bytes: usize,
) -> std::time::Duration {
    if config.baud_rate.is_some() {
        super::packet::frame_budget(bytes, idle, config.baud_rate)
    } else {
        idle
    }
}

fn exchange(
    io: &mut impl ModemIo,
    config: &KermitConfig,
    session: Option<&KermitSessionParams>,
    packet: KermitPacket,
) -> Result<Vec<u8>, ModemTransferError> {
    let (wire, check) = match session {
        Some(s) => (s.wire(&packet)?, s.check_type),
        None => (
            encode_packet(&packet, KermitCheckType::Type1, CR, 0, 0, false)?,
            KermitCheckType::Type1,
        ),
    };
    let timeout = wire_timeout(
        config,
        session.map_or(config.timeout, |s| s.read_timeout),
        wire.len(),
    );
    for _ in 0..=MAX_RETRIES {
        io.write_all(&wire)?;
        loop {
            match read_peer(io, config, timeout, check) {
                Ok(p) if session.is_some_and(|s| s.streaming) && p.packet_type == Nak => {
                    return Err(ModemTransferError::UnexpectedFrame);
                }
                Ok(p) if p.seq != packet.seq => continue,
                Ok(p) if p.packet_type == Ack => return Ok(p.data),
                Ok(p) if p.packet_type == Nak => break,
                Err(ModemTransferError::Protocol(_) | ModemTransferError::Timeout) => break,
                Err(e) => return Err(e),
                _ => return Err(ModemTransferError::UnexpectedFrame),
            }
        }
    }
    Err(ModemTransferError::Timeout)
}

pub fn send_kermit_stream_with_report<I: ModemIo, R: Read + Seek>(
    io: &mut I,
    entries: &mut [KermitSendStreamEntry<R>],
    config: &KermitConfig,
) -> Result<KermitSendReport, ModemTransferError> {
    for entry in entries.iter() {
        validate_name(&entry.file_name, config.recursive)?;
    }
    let init = KermitPacket {
        seq: 0,
        packet_type: SendInit,
        data: KermitInitParams::from_config(config).encode()?,
    };
    let ack = exchange(io, config, None, init)?;
    let peer = KermitInitParams::decode(&ack)?;
    let session = KermitSessionParams::negotiate(config, &peer, true);
    let mut report = KermitSendReport::default();
    let mut seq = 1;
    let name_params = session.encoding(session.send_qctl, KermitTransferMode::Binary);
    for entry in entries {
        let (name, used) = encode_packet_data(entry.file_name.as_bytes(), &name_params, &mut false);
        if used != entry.file_name.len() {
            return Err(ModemError::InvalidLength.into());
        }
        let header = KermitPacket {
            seq,
            packet_type: FileHeader,
            data: name,
        };
        exchange(io, config, Some(&session), header)?;
        seq = next(seq);
        let mut offset = 0;
        let mut skip = false;
        if session.attributes_enabled {
            let resume = config.request_resume
                && session.resend_enabled
                && entry.mode == KermitTransferMode::Binary
                && entry.file_size != 0;
            let mut attrs = KermitFileAttributes {
                file_type: Some(entry.mode),
                size_bytes: Some(entry.file_size),
                size_kb: Some(entry.file_size.div_ceil(1024)),
                mtime_utc: entry.mtime_utc.clone(),
                disposition: resume.then_some('R'),
                identity: entry.identity.clone().filter(|_| resume),
                permissions: entry.permissions,
                charset: (entry.mode == KermitTransferMode::Text
                    && config.charset != KermitCharset::Transparent)
                    .then_some(KermitCharset::Utf8),
            };
            // A short-packet peer can still accept a fresh transfer without our
            // optional content identifier. Never truncate an attribute field.
            let mut data = attrs.encode()?;
            if data.len() > session.send_max_data_len {
                attrs.identity = None;
                attrs.size_kb = None;
                data = attrs.encode()?;
            }
            let packet = KermitPacket {
                seq,
                packet_type: Attributes,
                data,
            };
            let ack = exchange(io, config, Some(&session), packet)?;
            seq = next(seq);
            match KermitAttributeReply::decode(&ack)? {
                KermitAttributeReply::Accept => {}
                KermitAttributeReply::Reject(_) => skip = true,
                KermitAttributeReply::ResendFrom(pos) => {
                    if !resume || pos > entry.file_size {
                        session.reply(io, seq, Error, vec![])?;
                        return Err(ModemTransferError::UnexpectedFrame);
                    }
                    offset = pos;
                }
            }
        }
        if !skip {
            if entry.reader.seek(SeekFrom::Start(offset))? != offset {
                return Err(ModemError::InvalidLength.into());
            }
            (seq, skip) = send_data(io, config, &session, seq, entry, offset)?;
        }
        let eof = KermitPacket {
            seq,
            packet_type: Eof,
            data: if skip { vec![b'D'] } else { vec![] },
        };
        exchange(io, config, Some(&session), eof)?;
        seq = next(seq);
        if skip {
            report.skipped_files.push(entry.file_name.clone());
        } else {
            report.completed_files += 1;
            report.bytes_sent += entry.file_size - offset;
        }
    }
    let end = KermitPacket {
        seq,
        packet_type: Break,
        data: vec![],
    };
    exchange(io, config, Some(&session), end)?;
    Ok(report)
}

fn send_data(
    io: &mut impl ModemIo,
    config: &KermitConfig,
    session: &KermitSessionParams,
    seq: u8,
    entry: &mut KermitSendStreamEntry<impl Read>,
    offset: u64,
) -> Result<(u8, bool), ModemTransferError> {
    let mut params = session.encoding(session.send_qctl, entry.mode);
    let mut window = SendWindow::new(seq, session.window_size, MAX_RETRIES);
    let mut remaining = entry.file_size - offset;
    let buf_capacity = params.max_data_len.clamp(8192, 16384);
    let mut reader = BufReader::with_capacity(buf_capacity, (&mut entry.reader).take(remaining));
    let mut prev_was_cr = false;
    let mut shifted = false;
    let mut codec = Transcoder::default();
    let mut converted = None::<Vec<u8>>;
    let mut source_len = 0;
    let mut valid_len = 0;
    let mut cursor = 0;
    let convert = session.attributes_enabled
        && entry.mode == KermitTransferMode::Text
        && config.charset != KermitCharset::Transparent;
    let mut timeout = session.read_timeout;
    let mut streaming_seq = seq;
    let mut clean = 0usize;
    let mut interrupted = false;
    loop {
        // A single-slot window naturally waits after every D. Larger windows
        // fill before a blocking read, including after a partial ACK drain.
        while !interrupted && remaining > 0 && !window.is_full() {
            let chunk = reader.fill_buf()?;
            if chunk.is_empty() {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            }
            if cursor == 0 {
                source_len = chunk.len();
                valid_len = source_len;
                converted = None;
                if convert {
                    match codec.convert(chunk, config.charset, KermitCharset::Utf8)? {
                        std::borrow::Cow::Borrowed(bytes) => valid_len = bytes.len(),
                        std::borrow::Cow::Owned(bytes) => converted = Some(bytes),
                    }
                    if remaining == source_len as u64 {
                        codec.finish()?;
                    }
                }
            }
            // Keep the validated prefix in BufReader until its final packet is sent.
            let input = &converted.as_deref().unwrap_or(&chunk[..valid_len])[cursor..];
            if input.is_empty() {
                reader.consume(source_len);
                remaining -= source_len as u64;
                continue;
            }
            let (data, used) = encode_shifted(
                input,
                &params,
                &mut prev_was_cr,
                session.locking_shift.then_some(&mut shifted),
            );
            if used == 0 {
                return Err(ModemError::InvalidLength.into());
            }
            cursor += used;
            if used == input.len() {
                reader.consume(source_len);
                remaining -= source_len as u64;
                cursor = 0;
            }
            let packet = KermitPacket {
                seq: if session.streaming {
                    streaming_seq
                } else {
                    window.next_seq()
                },
                packet_type: Data,
                data,
            };
            if session.streaming && io.peer_packet_waiting() {
                let feedback = read_peer(io, config, session.read_timeout, session.check_type)?;
                if feedback.packet_type == Ack && feedback.data.starts_with(b"X") {
                    interrupted = true;
                    break;
                }
                if feedback.packet_type == Ack && feedback.data.starts_with(b"Z") {
                    return Err(ModemTransferError::Cancelled);
                }
                return Err(ModemTransferError::UnexpectedFrame);
            }
            let wire = session.wire(&packet)?;
            io.write_all(&wire)?;
            if session.streaming {
                streaming_seq = next(streaming_seq);
            } else {
                window.push(packet, wire)?;
            }
        }
        if window.is_empty() {
            return Ok((
                if session.streaming {
                    streaming_seq
                } else {
                    window.next_seq()
                },
                interrupted,
            ));
        }
        let retry = match read_peer(
            io,
            config,
            wire_timeout(config, timeout, window.pending_wire_len()),
            session.check_type,
        ) {
            Ok(p) if p.packet_type == Ack => {
                if window.on_ack(p.seq) {
                    clean += 1;
                    if clean >= 4 {
                        params.max_data_len = (params.max_data_len + params.max_data_len / 4 + 1)
                            .min(session.send_max_data_len);
                        timeout = (timeout / 2).max(session.read_timeout);
                        clean = 0;
                    }
                    if p.data.starts_with(b"Z") {
                        return Err(ModemTransferError::Cancelled);
                    }
                    if p.data.starts_with(b"X") {
                        interrupted = true;
                    }
                }
                None
            }
            Ok(p) if p.packet_type == Nak => window.on_nak(p.seq)?,
            Err(ModemTransferError::Protocol(_) | ModemTransferError::Timeout) => {
                window.unacked_oldest()?
            }
            Err(e) => return Err(e),
            _ => return Err(ModemTransferError::UnexpectedFrame),
        };
        if let Some(wire) = retry {
            // In-flight packets keep their original bytes. Adapt only fresh data.
            clean = 0;
            params.max_data_len = (params.max_data_len / 2)
                .max(64)
                .min(session.send_max_data_len);
            timeout = timeout
                .saturating_mul(2)
                .min(session.read_timeout.saturating_mul(4));
            io.write_all(wire)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModemConsumer;
    use crate::kermit::packet::decode_packet;
    use std::io::Cursor;

    #[test]
    fn loadb_six_byte_ack_limits_firmware_to_short_type_one_packets() {
        let mut consumer = ModemConsumer::new();
        consumer.process_server_output(
            b"## Ready for binary (kermit) download to 0x80000000 at 115200 bps...\r\n",
        );
        let mut io = consumer.take_active_transfer().unwrap();
        // Fixed replies for S, F, three D packets, Z and B; no extension fields.
        consumer.process_server_output(
            b"\x01) Y~% @-#X\r\x01#!Y?\r\x01#\"Y@\r\x01##YA\r\x01#$YB\r\x01#%YC\r\x01#&YD\r",
        );
        let mut firmware = vec![b'a'; 182];
        firmware.extend_from_slice(b"\x00\x01\xff#");
        let mut source = firmware.clone();
        source.extend_from_slice(b"outside declared length");
        let entry = KermitSendStreamEntry {
            file_name: "boot.bin".into(),
            identity: None,
            permissions: None,
            file_size: firmware.len() as u64,
            mtime_utc: None,
            mode: KermitTransferMode::Binary,
            reader: Cursor::new(source),
        };
        let config = KermitConfig {
            timeout: std::time::Duration::from_millis(100),
            ..Default::default()
        };
        assert_eq!(
            send_kermit_stream(&mut io, &mut [entry], &config).unwrap(),
            186
        );
        let mut delivered = vec![];
        for (seq, kind) in [SendInit, FileHeader, Data, Data, Data, Eof, Break]
            .into_iter()
            .enumerate()
        {
            let raw = io.take_server_write().unwrap();
            assert!((b'#'..=b'~').contains(&raw[1]));
            let p = decode_packet(&raw, KermitCheckType::Type1).unwrap();
            assert_eq!((p.seq, p.packet_type), (seq as u8, kind));
            if kind == Data {
                let mut bytes = p.data.into_iter();
                while let Some(byte) = bytes.next() {
                    delivered.push(if byte == b'#' {
                        match bytes.next().unwrap() {
                            b'#' => b'#',
                            operand => operand ^ 0x40,
                        }
                    } else {
                        byte
                    });
                }
            }
        }
        assert_eq!(delivered, firmware);
    }
}
