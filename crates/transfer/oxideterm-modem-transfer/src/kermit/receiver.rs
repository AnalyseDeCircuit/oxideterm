// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::io::Write;

use super::attributes::{KermitAttributeReply, KermitFileAttributes};
use super::encoding::{decode_packet_data, decode_shifted, flush_pending_cr};
use super::negotiation::{KermitInitParams, KermitSessionParams, build_ack_params};
use super::packet::{KermitPacket, encode_packet};
use super::text::{KermitCharset, Transcoder};
use super::window::{RecvResult, RecvWindow, next};
use super::{
    CR, KermitCheckType, KermitConfig, KermitPacketType::*, KermitTransferMode, MAX_RETRIES,
    read_peer, validate_name,
};
use crate::{ModemError, ModemReceiveIo, ModemTransferError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KermitFileHeader {
    pub file_name: String,
    pub file_size: Option<u64>,
    pub mtime_utc: Option<String>,
    pub mode: KermitTransferMode,
    /// Only an attribute ACK can tell the sender to skip an existing prefix.
    pub can_resume: bool,
    pub resume_offset: u64,
    pub identity: Option<String>,
    pub permissions: Option<u32>,
}

pub enum KermitReceiveTarget<W> {
    Write(W),
    /// Requires can_resume and a writer positioned at offset.
    Resume {
        writer: W,
        offset: u64,
    },
    Skip,
}

struct PendingFile<W> {
    header: KermitFileHeader,
    target: Option<KermitReceiveTarget<W>>,
    pending_cr: bool,
    shifted: bool,
    charset: KermitCharset,
    codec: Transcoder,
    written: u64,
    started: bool,
}

impl<W: Write> PendingFile<W> {
    fn skipped(&self) -> bool {
        matches!(self.target, Some(KermitReceiveTarget::Skip))
    }

    fn writer(&mut self) -> Option<&mut W> {
        match self.target.as_mut()? {
            KermitReceiveTarget::Write(w) | KermitReceiveTarget::Resume { writer: w, .. } => {
                Some(w)
            }
            KermitReceiveTarget::Skip => None,
        }
    }

    fn open(
        &mut self,
        open_target: &mut impl FnMut(
            &KermitFileHeader,
        ) -> Result<KermitReceiveTarget<W>, ModemTransferError>,
        allow_resume: bool,
    ) -> Result<KermitAttributeReply, ModemTransferError> {
        if self.target.is_some() {
            return Ok(if self.skipped() {
                KermitAttributeReply::Reject(None)
            } else {
                KermitAttributeReply::Accept
            });
        }
        self.header.can_resume = allow_resume;
        let target = open_target(&self.header)?;
        let reply = match &target {
            KermitReceiveTarget::Skip => KermitAttributeReply::Reject(None),
            KermitReceiveTarget::Resume { offset, .. }
                if allow_resume && self.header.file_size.is_some_and(|len| *offset <= len) =>
            {
                self.header.resume_offset = *offset;
                KermitAttributeReply::ResendFrom(*offset)
            }
            KermitReceiveTarget::Resume { .. } => return Err(ModemTransferError::UnexpectedFrame),
            KermitReceiveTarget::Write(_) if allow_resume => KermitAttributeReply::ResendFrom(0),
            KermitReceiveTarget::Write(_) => KermitAttributeReply::Accept,
        };
        self.written = self.header.resume_offset;
        self.target = Some(target);
        Ok(reply)
    }
}

pub fn receive_kermit<I, F, W>(
    io: &mut I,
    config: &KermitConfig,
    open_target: F,
) -> Result<Vec<KermitFileHeader>, ModemTransferError>
where
    I: ModemReceiveIo,
    F: FnMut(&KermitFileHeader) -> Result<KermitReceiveTarget<W>, ModemTransferError>,
    W: Write,
{
    receive_kermit_detected(io, config, open_target)
}

fn handshake(
    io: &mut impl ModemReceiveIo,
    config: &KermitConfig,
) -> Result<(KermitSessionParams, Vec<u8>), ModemTransferError> {
    let nak = KermitPacket {
        seq: 0,
        packet_type: Nak,
        data: vec![],
    };
    for attempt in 0..=MAX_RETRIES {
        if attempt > 0 {
            io.write_all(&encode_packet(
                &nak,
                KermitCheckType::Type1,
                CR,
                0,
                0,
                false,
            )?)?;
        }
        let init = match read_peer(io, config, config.timeout, KermitCheckType::Type1) {
            Ok(p) if p.seq == 0 && p.packet_type == SendInit => p,
            Ok(_) | Err(ModemTransferError::Timeout | ModemTransferError::Protocol(_)) => continue,
            Err(e) => return Err(e),
        };
        let Ok(peer) = KermitInitParams::decode(&init.data) else {
            continue;
        };
        let session = KermitSessionParams::negotiate(config, &peer, false);
        let ack = KermitPacket {
            seq: 0,
            packet_type: Ack,
            data: build_ack_params(config, &peer).encode()?,
        };
        let wire = encode_packet(
            &ack,
            KermitCheckType::Type1,
            peer.eol,
            peer.npad,
            peer.padc,
            false,
        )?;
        io.write_all(&wire)?;
        return Ok((session, wire));
    }
    Err(ModemTransferError::Timeout)
}

fn read_after_break(
    io: &mut impl ModemReceiveIo,
    frame: &[u8],
    timeout: std::time::Duration,
) -> Result<bool, ModemTransferError> {
    let start = std::time::Instant::now();
    let mut matched = 0;
    let mut terminator = true;
    loop {
        let result = io.read_byte(timeout.saturating_sub(start.elapsed()));
        match result {
            Ok(CR) if terminator => terminator = false,
            Ok(byte) if byte == frame[matched] => {
                terminator = false;
                matched += 1;
                if matched == frame.len() {
                    return Ok(true);
                }
            }
            Ok(byte) => {
                let mut trailing = frame[..matched].to_vec();
                trailing.push(byte);
                io.unread_bytes(&trailing);
                return Ok(false);
            }
            Err(error) => {
                io.unread_bytes(&frame[..matched]);
                return Err(error);
            }
        }
    }
}

/// Detection queues the complete S packet, so both entry points wait for S.
pub fn receive_kermit_detected<I, F, W>(
    io: &mut I,
    config: &KermitConfig,
    mut open_target: F,
) -> Result<Vec<KermitFileHeader>, ModemTransferError>
where
    I: ModemReceiveIo,
    F: FnMut(&KermitFileHeader) -> Result<KermitReceiveTarget<W>, ModemTransferError>,
    W: Write,
{
    let (session, init_ack) = handshake(io, config)?;
    let mut received = Vec::new();
    let mut file: Option<PendingFile<W>> = None;
    let mut window = RecvWindow::new(1, session.window_size);
    let mut last_control: Option<(super::KermitPacketType, u8, Vec<u8>)> = None;
    let mut retries = 0;
    loop {
        let expected = window.expected_seq();
        if retries > MAX_RETRIES {
            return Err(ModemTransferError::Timeout);
        }
        retries += 1;
        let packet = match read_peer(io, config, session.read_timeout, session.check_type) {
            Ok(p) => p,
            Err(ModemTransferError::Timeout) if session.streaming && last_control.is_some() => {
                // The reliable transport owns pacing. Each wait is still cancellable.
                retries = 0;
                continue;
            }
            Err(e @ (ModemTransferError::Timeout | ModemTransferError::Protocol(_))) => {
                if session.streaming && last_control.is_some() {
                    session.reply(io, expected, Error, vec![])?;
                    return Err(e);
                }
                session.reply(io, expected, Nak, vec![])?;
                continue;
            }
            Err(e) => return Err(e),
        };
        let seq = packet.seq;
        if packet.packet_type == SendInit && seq == 0 {
            io.write_all(&init_ack)?;
            continue;
        }
        if session.streaming && last_control.is_some() && seq != expected {
            session.reply(io, expected, Error, vec![])?;
            return Err(ModemTransferError::UnexpectedFrame);
        }
        if packet.packet_type == Data
            && let Some(f) = file.as_mut()
        {
            let ordered = match window.accept(packet) {
                RecvResult::OutOfWindow => {
                    session.reply(io, expected, Nak, vec![])?;
                    continue;
                }
                RecvResult::Duplicate => {
                    retries = 0;
                    vec![]
                }
                RecvResult::Ordered(packets) => {
                    retries = 0;
                    f.started = true;
                    f.open(&mut open_target, false)?;
                    packets
                }
            };
            if f.skipped() {
                if !session.streaming {
                    session.reply(io, seq, Ack, vec![b'X'])?;
                }
                continue;
            }
            let params = session.encoding(session.recv_qctl, f.header.mode);
            for p in ordered {
                let bytes = decode_shifted(
                    &p.data,
                    &params,
                    &mut f.pending_cr,
                    session.locking_shift.then_some(&mut f.shifted),
                )?;
                let bytes = if f.header.mode == KermitTransferMode::Text {
                    f.codec.convert(&bytes, f.charset, config.charset)?
                } else {
                    f.written = f
                        .written
                        .checked_add(bytes.len() as u64)
                        .ok_or(ModemError::InvalidLength)?;
                    if f.header.file_size.is_some_and(|n| f.written > n) {
                        session.reply(io, seq, Error, vec![])?;
                        return Err(ModemError::InvalidLength.into());
                    }
                    std::borrow::Cow::Borrowed(bytes.as_slice())
                };
                if let Some(writer) = f.writer() {
                    writer.write_all(&bytes)?;
                }
            }
            if !session.streaming {
                session.reply(io, seq, Ack, vec![])?;
            }
            continue;
        }
        if seq != expected || window.has_gaps() {
            // Losing an attribute ACK must not change a resume into a fresh write.
            if let Some((kind, previous, ref wire)) = last_control
                && (kind, previous) == (packet.packet_type, seq)
            {
                io.write_all(wire)?;
            } else {
                session.reply(io, expected, Nak, vec![])?;
            }
            continue;
        }
        let mut data = vec![];
        // Some senders omit discard EOF after a rejected attribute.
        let between_files = file.as_ref().is_none_or(PendingFile::skipped);
        match packet.packet_type {
            FileHeader if between_files => {
                let params = session.encoding(session.recv_qctl, KermitTransferMode::Binary);
                let name = decode_packet_data(&packet.data, &params, &mut false)
                    .and_then(|bytes| {
                        String::from_utf8(bytes).map_err(|_| ModemError::InvalidFileName)
                    })
                    .and_then(|name| validate_name(&name, config.recursive).map(|()| name));
                let Ok(file_name) = name else {
                    session.reply(io, seq, Error, vec![])?;
                    return Err(ModemError::InvalidFileName.into());
                };
                file = Some(PendingFile {
                    header: KermitFileHeader {
                        file_name,
                        file_size: None,
                        mtime_utc: None,
                        mode: config.mode,
                        can_resume: false,
                        resume_offset: 0,
                        identity: None,
                        permissions: None,
                    },
                    target: None,
                    pending_cr: false,
                    shifted: false,
                    written: 0,
                    charset: KermitCharset::Transparent,
                    codec: Transcoder::default(),
                    started: false,
                });
            }
            Attributes if session.attributes_enabled => {
                let f = file
                    .as_mut()
                    .filter(|f| !f.started)
                    .ok_or(ModemTransferError::UnexpectedFrame)?;
                let attrs = KermitFileAttributes::decode(&packet.data)?;
                if f.target.is_some()
                    && (attrs.file_type.is_some_and(|mode| mode != f.header.mode)
                        || attrs
                            .size_bytes
                            .is_some_and(|len| f.header.file_size.is_some_and(|prev| prev != len))
                        || attrs.disposition == Some('R')
                        || attrs.identity.is_some())
                {
                    session.reply(io, seq, Error, vec![])?;
                    return Err(ModemTransferError::UnexpectedFrame);
                }
                f.header.mode = attrs.file_type.unwrap_or(f.header.mode);
                f.header.file_size = attrs.size_bytes.or(f.header.file_size);
                if attrs.mtime_utc.is_some() {
                    f.header.mtime_utc = attrs.mtime_utc;
                }
                f.header.identity = attrs.identity.or(f.header.identity.take());
                f.header.permissions = attrs.permissions.or(f.header.permissions);
                f.charset = attrs.charset.unwrap_or(f.charset);
                // CAPAS only permits a request. Disposition R is the request itself.
                let resume = session.resend_enabled
                    && attrs.disposition == Some('R')
                    && f.header.mode == KermitTransferMode::Binary
                    && f.header.file_size.is_some();
                if attrs.disposition == Some('R') && !resume {
                    f.target = Some(KermitReceiveTarget::Skip);
                    data = KermitAttributeReply::Reject(Some(b'+')).encode()?;
                } else {
                    data = f.open(&mut open_target, resume)?.encode()?;
                }
            }
            Eof => {
                let mut f = file.take().ok_or(ModemTransferError::UnexpectedFrame)?;
                if !packet.data.starts_with(b"D") {
                    f.open(&mut open_target, false)?;
                    if !f.skipped()
                        && f.header.mode == KermitTransferMode::Binary
                        && f.header.file_size.is_some_and(|n| n != f.written)
                    {
                        session.reply(io, seq, Error, vec![])?;
                        return Err(ModemError::InvalidLength.into());
                    }
                    f.codec.finish()?;
                    let tail = flush_pending_cr(&mut f.pending_cr);
                    if let Some(writer) = f.writer() {
                        if let Some(cr) = tail {
                            writer.write_all(&[cr])?;
                        }
                        writer.flush()?;
                        received.push(f.header);
                    }
                }
            }
            Break if between_files => {}
            _ => return Err(ModemTransferError::UnexpectedFrame),
        }
        let wire = session.wire(&KermitPacket {
            seq,
            packet_type: Ack,
            data,
        })?;
        io.write_all(&wire)?;
        if packet.packet_type == Break {
            if !config.final_ack_linger.is_zero() {
                let mut frame = encode_packet(&packet, session.check_type, CR, 0, 0, false)?;
                frame.pop();
                let lifetime = session
                    .read_timeout
                    .saturating_mul(2)
                    .saturating_add(config.final_ack_linger);
                if io.defer_final_ack(&frame, &wire, lifetime) {
                    return Ok(received);
                }
                for _ in 0..MAX_RETRIES {
                    match read_after_break(io, &frame, config.final_ack_linger) {
                        Ok(true) => {
                            io.write_all(&wire)?;
                        }
                        Ok(_)
                        | Err(
                            ModemTransferError::Timeout
                            | ModemTransferError::Cancelled
                            | ModemTransferError::Protocol(_),
                        ) => break,
                        Err(e) => return Err(e),
                    }
                }
            }
            return Ok(received);
        }
        last_control = Some((packet.packet_type, seq, wire));
        window = RecvWindow::new(next(seq), session.window_size);
        retries = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kermit::{
        KermitSendReport, KermitSendStreamEntry, packet::decode_packet,
        send_kermit_stream_with_report,
    };
    use crate::{MemoryModemIo, ModemIo};
    use std::collections::VecDeque;
    use std::io::Cursor;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    struct Link {
        tx: Sender<Vec<u8>>,
        rx: Receiver<Vec<u8>>,
        input: VecDeque<u8>,
        data: Vec<Vec<u8>>,
        faults: bool,
        drop_ack: Option<Vec<u8>>,
    }

    impl Link {
        fn new(tx: Sender<Vec<u8>>, rx: Receiver<Vec<u8>>) -> Self {
            Self {
                tx,
                rx,
                input: VecDeque::new(),
                data: vec![],
                faults: false,
                drop_ack: None,
            }
        }
    }

    impl ModemIo for Link {
        fn read_byte(&mut self, timeout: Duration) -> Result<u8, ModemTransferError> {
            if self.input.is_empty() {
                self.input = self
                    .rx
                    .recv_timeout(timeout)
                    .map_err(|e| match e {
                        std::sync::mpsc::RecvTimeoutError::Timeout => ModemTransferError::Timeout,
                        std::sync::mpsc::RecvTimeoutError::Disconnected => {
                            ModemTransferError::Cancelled
                        }
                    })?
                    .into();
                // An empty delivery advances the peer to its timeout without a timer race.
                if self.input.is_empty() {
                    return Err(ModemTransferError::Timeout);
                }
            }
            Ok(self.input.pop_front().unwrap())
        }

        fn write_all(&mut self, bytes: &[u8]) -> Result<(), ModemTransferError> {
            if self.drop_ack.as_deref() == Some(bytes) {
                self.drop_ack = None;
                self.tx.send(vec![]).unwrap();
                return Ok(());
            }
            if bytes[3] == b'D' {
                self.data.push(bytes.to_vec());
                if self.faults {
                    match self.data.len() {
                        2 | 3 => return Ok(()),
                        4 => {
                            self.tx.send(bytes.to_vec()).unwrap();
                            self.tx.send(self.data[2].clone()).unwrap();
                            return Ok(());
                        }
                        5 => {
                            // Once the window spans the hole, expire only the receiver's
                            // next read. Negotiation gives both peers the same timeout.
                            self.tx.send(bytes.to_vec()).unwrap();
                            self.tx.send(vec![]).unwrap();
                            return Ok(());
                        }
                        _ => {}
                    }
                }
            }
            self.tx.send(bytes.to_vec()).unwrap();
            Ok(())
        }
    }

    impl ModemReceiveIo for Link {
        fn unread_bytes(&mut self, bytes: &[u8]) {
            for &byte in bytes.iter().rev() {
                self.input.push_front(byte);
            }
        }
    }

    type Entry = KermitSendStreamEntry<Cursor<Vec<u8>>>;

    fn entry(name: &str, bytes: &[u8]) -> Entry {
        Entry {
            file_name: name.into(),
            identity: None,
            permissions: None,
            file_size: bytes.len() as u64,
            mtime_utc: Some("20261215 10:20:30".into()),
            mode: KermitTransferMode::Binary,
            reader: Cursor::new(bytes.to_vec()),
        }
    }

    fn transfer<W: Write>(
        mut entries: Vec<Entry>,
        config: KermitConfig,
        faults: bool,
        open: impl FnMut(&KermitFileHeader) -> Result<KermitReceiveTarget<W>, ModemTransferError>,
    ) -> (Vec<KermitFileHeader>, KermitSendReport, Vec<Vec<u8>>) {
        let (a, b) = channel();
        let (c, d) = channel();
        let mut sender = Link::new(a, d);
        let mut receiver = Link::new(c, b);
        sender.faults = faults;
        let local = config.clone();
        let worker = std::thread::spawn(move || {
            let report =
                send_kermit_stream_with_report(&mut sender, &mut entries, &config).unwrap();
            (report, sender.data)
        });
        let headers = receive_kermit(&mut receiver, &local, open).unwrap();
        let (report, data) = worker.join().unwrap();
        (headers, report, data)
    }

    #[test]
    fn dropped_break_ack_is_replayed_without_reopening_the_file() {
        let (a, b) = channel();
        let (c, d) = channel();
        let mut sender = Link::new(a, d);
        let mut receiver = Link::new(c, b);
        // S, F, A, D, Z, B put the final Type-1 ACK at sequence 5.
        receiver.drop_ack = Some(b"\x01#%YC\r".to_vec());
        let config = KermitConfig {
            check_type: KermitCheckType::Type1,
            timeout: Duration::from_millis(50),
            final_ack_linger: Duration::from_millis(300),
            ..Default::default()
        };
        let local = config.clone();
        let worker = std::thread::spawn(move || {
            send_kermit_stream_with_report(&mut sender, &mut [entry("x", b"abcdef")], &config)
        });
        let mut out = vec![];
        let mut writer = Some(&mut out);
        let headers = receive_kermit(&mut receiver, &local, |_| {
            Ok(KermitReceiveTarget::Write(writer.take().unwrap()))
        })
        .unwrap();
        let report = worker.join().unwrap().unwrap();
        assert!(receiver.drop_ack.is_none());
        assert_eq!((report.completed_files, report.bytes_sent), (1, 6));
        assert_eq!(headers[0].file_name, "x");
        assert_eq!(out, b"abcdef");
    }

    #[test]
    fn type_one_wire_accepts_explicit_yes_and_resumes_only_after_attributes() {
        // Fixed peer transcripts keep CAPAS, checks and offsets independent of our encoder.
        let init = b"\x010 S~% @-#Y1~>$~~=\r";
        let ack = b"\x010 Y~% @-#Y1~>$~~C\r";
        let header = b"\x01$!Fx#\r";
        let attrs = b"\x01,\"A!!1\"!B1!6/\r";
        let end = b"\x01#$ZC\r\x01#%B,\r";
        let config = KermitConfig {
            check_type: KermitCheckType::Type1,
            ..Default::default()
        };
        let cases: [(&[u8], &[u8], u64); 2] = [
            (b"\x01$\"YY[\r", b"\x01)#DabcdefH\r", 6),
            (b"\x01&\"Y1!3F\r", b"\x01&#Ddef^\r", 3),
        ];
        let recovery = b"\x01/\"A!!1\"!B1!6+!RR\r";
        for (reply, data, count) in cases {
            let attrs = if count == 3 {
                recovery.as_slice()
            } else {
                attrs.as_slice()
            };
            let config = KermitConfig {
                request_resume: count == 3,
                ..config.clone()
            };
            let replies = [
                ack.as_slice(),
                b"\x01#!Y?\r",
                reply,
                b"\x01##YA\r\x01#$YB\r\x01#%YC\r",
            ]
            .concat();
            let mut io = MemoryModemIo::with_input(replies.clone());
            let mut file = entry("x", b"abcdef");
            file.mtime_utc = None;
            let report = send_kermit_stream_with_report(&mut io, &mut [file], &config).unwrap();
            assert_eq!(report.bytes_sent, count);
            let transcript = [init.as_slice(), header, attrs, data, end].concat();
            assert_eq!(io.take_output(), transcript);
            if count == 3 {
                let mut io = MemoryModemIo::with_input(transcript);
                io.push_input(b"$ ");
                let mut out = b"abc".to_vec();
                let mut writer = Some(&mut out);
                let files = receive_kermit(&mut io, &config, |h| {
                    assert!(h.can_resume);
                    Ok(KermitReceiveTarget::Resume {
                        writer: writer.take().unwrap(),
                        offset: 3,
                    })
                })
                .unwrap();
                assert_eq!(files[0].resume_offset, 3);
                assert_eq!(out, b"abcdef");
                assert_eq!(io.take_output(), replies);
                assert_eq!(io.read_byte(Duration::ZERO).unwrap(), b'$');
            }
        }

        for (next, enable_resend) in [
            (attrs.as_slice(), false),
            (attrs.as_slice(), true),
            (b"\x01&\"Ddef]\r".as_slice(), true),
        ] {
            let mut io = MemoryModemIo::with_input([init.as_slice(), header, next].concat());
            let mut local = config.clone();
            local.enable_resend = enable_resend;
            let result = receive_kermit(&mut io, &local, |h| {
                assert!(!h.can_resume);
                Ok(KermitReceiveTarget::Resume {
                    writer: std::io::sink(),
                    offset: 3,
                })
            });
            assert!(matches!(result, Err(ModemTransferError::UnexpectedFrame)));
        }
    }

    #[test]
    fn exact_binary_size_rejects_truncation_overrun_and_invalid_resume() {
        let init = b"\x010 S~% @-#Y1~>$~~=\r\x01$!Fx#\r";
        let attr = b"\x01,\"A!!1\"!B1!6/\r";
        for frame in [b"\x01'#Dabcd8\r".as_slice(), b"\x01*#Dabcdefg.\r"] {
            let mut input =
                MemoryModemIo::with_input([init.as_slice(), attr, frame, b"\x01#$ZC\r"].concat());
            let result = receive_kermit(&mut input, &KermitConfig::default(), |_| {
                Ok(KermitReceiveTarget::Write(std::io::sink()))
            });
            assert!(matches!(
                result,
                Err(ModemTransferError::Protocol(ModemError::InvalidLength))
            ));
        }
        let mut input =
            MemoryModemIo::with_input([init.as_slice(), b"\x01/\"A!!1\"!B1!6+!RR\r"].concat());
        let result = receive_kermit(&mut input, &KermitConfig::default(), |_| {
            Ok(KermitReceiveTarget::Resume {
                writer: std::io::sink(),
                offset: 7,
            })
        });
        assert!(matches!(result, Err(ModemTransferError::UnexpectedFrame)));
    }

    #[test]
    fn long_crc_batch_wraps_with_repeats_metadata_and_empty_second_file() {
        let mut source = vec![b'a'; 94];
        source.extend((0..=255).cycle().take(100_000));
        let mut first = Vec::new();
        let mut second = Vec::new();
        let mut outputs = [&mut first, &mut second].into_iter();
        let (headers, report, frames) = transfer(
            vec![entry("a#~", &source), entry("empty", &[])],
            KermitConfig {
                max_packet_len: 1200,
                ..Default::default()
            },
            false,
            |_| Ok(KermitReceiveTarget::Write(outputs.next().unwrap())),
        );
        drop(outputs);
        assert_eq!(first, source);
        assert_eq!(second, Vec::<u8>::new());
        assert_eq!(report.completed_files, 2);
        assert_eq!(report.bytes_sent, 100_094);
        assert_eq!(
            headers
                .iter()
                .map(|h| (h.file_name.as_str(), h.file_size, h.mtime_utc.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("a#~", Some(100_094), Some("20261215 10:20:30")),
                ("empty", Some(0), Some("20261215 10:20:30")),
            ]
        );
        assert_eq!(frames[0][1], b' ');
        let first = decode_packet(&frames[0], KermitCheckType::Type3).unwrap();
        assert!(first.data.len() > 1000);
        assert_eq!(&first.data[..3], b"~~a");
        assert_eq!((frames[60][2], frames[61][2], frames[64][2]), (95, 32, 35));
    }

    #[test]
    fn seven_bit_wire_transfers_every_octet_without_high_bits() {
        let bytes: Vec<u8> = (0..=255).collect();
        let mut output = vec![];
        let mut writer = Some(&mut output);
        let (_, _, frames) = transfer(
            vec![entry("octets", &bytes)],
            KermitConfig {
                seven_bit: true,
                ..Default::default()
            },
            false,
            |_| Ok(KermitReceiveTarget::Write(writer.take().unwrap())),
        );
        assert!(frames.iter().all(|frame| frame.is_ascii()));
        assert!(frames[0].windows(4).any(|w| w == b"#N#@"));
        assert!(frames[0].windows(4).any(|w| w == b"#P#N"));
        assert!(frames[0].windows(4).any(|w| w == b"#P#P"));
        assert_eq!(output, bytes);
    }

    #[test]
    fn text_wire_expands_lf_and_flushes_final_lone_cr() {
        let mut text = entry("lines", b"one\ntwo\rthree\r");
        text.mode = KermitTransferMode::Text;
        let mut output = vec![];
        let mut writer = Some(&mut output);
        let (_, _, frames) = transfer(vec![text], KermitConfig::default(), false, |_| {
            Ok(KermitReceiveTarget::Write(writer.take().unwrap()))
        });
        assert_eq!(
            decode_packet(&frames[0], KermitCheckType::Type3)
                .unwrap()
                .data,
            b"one#M#Jtwo#Mthree#M"
        );
        assert_eq!(output, b"one\ntwo\rthree\r");

        let mut latin = entry("folder/cafe", b"caf\xe9\n");
        latin.mode = KermitTransferMode::Text;
        let mut converted = Vec::new();
        let mut sink = Some(&mut converted);
        let (_, _, packets) = transfer(
            vec![latin],
            KermitConfig {
                charset: KermitCharset::Latin1,
                streaming: true,
                recursive: true,
                ..Default::default()
            },
            false,
            |h| {
                assert_eq!(h.file_name, "folder/cafe");
                Ok(KermitReceiveTarget::Write(sink.take().unwrap()))
            },
        );
        assert_eq!(
            decode_packet(&packets[0], KermitCheckType::Type3)
                .unwrap()
                .data,
            b"caf\xc3\xa9#M#J"
        );
        assert_eq!(converted, b"caf\xe9\n");

        // Split a scalar at both the disk read and packet boundaries.
        let mut utf8 = vec![b'a'; 8191];
        utf8.extend_from_slice("终端\n".as_bytes());
        let mut file = entry("utf8", &utf8);
        file.mode = KermitTransferMode::Text;
        let mut output = Vec::new();
        let mut writer = Some(&mut output);
        transfer(
            vec![file],
            KermitConfig {
                charset: KermitCharset::Utf8,
                max_packet_len: 94,
                enable_repeat_compression: false,
                ..Default::default()
            },
            false,
            |_| Ok(KermitReceiveTarget::Write(writer.take().unwrap())),
        );
        assert_eq!(output, utf8);
    }

    #[test]
    fn lost_second_and_reversed_successors_retransmit_only_the_hole() {
        let bytes: Vec<u8> = (0..=255).cycle().take(600).collect();
        let mut output = vec![];
        let mut writer = Some(&mut output);
        let (_, _, frames) = transfer(
            vec![entry("lost", &bytes)],
            KermitConfig {
                max_packet_len: 94,
                window_size: 4,
                ..Default::default()
            },
            true,
            |_| Ok(KermitReceiveTarget::Write(writer.take().unwrap())),
        );
        assert_eq!(output, bytes);
        assert_eq!(frames[5], frames[1]);
        let seqs: Vec<_> = frames.iter().map(|f| f[2] - 32).collect();
        assert_eq!(&seqs[..6], &[3, 4, 5, 6, 7, 4]);
        assert!(seqs[6..].iter().copied().eq(8..8 + (seqs.len() - 6) as u8));
    }

    #[test]
    fn rejected_file_is_discarded_and_resume_sends_only_missing_suffix() {
        let mut out = b"abc".to_vec();
        let mut writer = Some(&mut out);
        let (headers, report, frames) = transfer(
            vec![entry("skip", b"ignore"), entry("partial", b"abcdef")],
            KermitConfig {
                request_resume: true,
                ..Default::default()
            },
            false,
            |h| match h.file_name.as_str() {
                "skip" => Ok(KermitReceiveTarget::Skip),
                "partial" => Ok(KermitReceiveTarget::Resume {
                    writer: writer.take().unwrap(),
                    offset: 3,
                }),
                _ => panic!("unexpected file"),
            },
        );
        assert_eq!(out, b"abcdef");
        assert_eq!(report.skipped_files, ["skip"]);
        assert_eq!((report.completed_files, report.bytes_sent), (1, 3));
        assert_eq!(headers.len(), 1);
        assert_eq!(headers[0].file_name, "partial");
        assert_eq!(headers[0].resume_offset, 3);
        assert_eq!(
            decode_packet(&frames[0], KermitCheckType::Type3)
                .unwrap()
                .data,
            b"def"
        );
    }
}
