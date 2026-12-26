// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use crate::error::ModemTransferError;
use crate::io::ModemIo;
use crate::xymodem::{
    ACK, CAN, CPMEOF, EOT, NAK, WANT_CRC, XyBlock, XyBlockSize, YmodemFileHeader,
};

const XYMODEM_TIMEOUT: Duration = Duration::from_secs(10);
const XYMODEM_RETRIES: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XmodemBlockMode {
    Bytes128,
    Bytes1024,
}

impl XmodemBlockMode {
    const fn block_size(self) -> XyBlockSize {
        match self {
            Self::Bytes128 => XyBlockSize::Bytes128,
            Self::Bytes1024 => XyBlockSize::Bytes1024,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YmodemSendEntry {
    pub file_name: String,
    pub file_size: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct YmodemSendStreamEntry<R> {
    pub file_name: String,
    pub file_size: u64,
    pub reader: R,
}

pub fn send_xmodem<I: ModemIo, R: Read>(
    io: &mut I,
    reader: &mut R,
    block_mode: XmodemBlockMode,
) -> Result<u64, ModemTransferError> {
    let use_crc = wait_for_xymodem_start(io)?;
    let bytes_sent = send_xymodem_blocks(io, reader, block_mode.block_size(), use_crc)?;
    finish_xymodem_send(io)?;
    Ok(bytes_sent)
}

pub fn receive_xmodem<I: ModemIo, W: Write>(
    io: &mut I,
    writer: &mut W,
    use_crc: bool,
) -> Result<u64, ModemTransferError> {
    io.write_all(&[if use_crc { WANT_CRC } else { NAK }])?;
    receive_xymodem_blocks(io, writer, use_crc, None, false)
}

pub fn send_ymodem<I: ModemIo>(
    io: &mut I,
    entries: &[YmodemSendEntry],
) -> Result<u64, ModemTransferError> {
    let mut stream_entries = entries
        .iter()
        .map(|entry| YmodemSendStreamEntry {
            file_name: entry.file_name.clone(),
            file_size: entry.file_size,
            reader: entry.bytes.as_slice(),
        })
        .collect::<Vec<_>>();
    send_ymodem_stream(io, &mut stream_entries)
}

pub fn send_ymodem_stream<I, R>(
    io: &mut I,
    entries: &mut [YmodemSendStreamEntry<R>],
) -> Result<u64, ModemTransferError>
where
    I: ModemIo,
    R: Read,
{
    let mut total = 0u64;
    for entry in entries {
        let _ = wait_for_xymodem_start(io)?;
        let header = YmodemFileHeader::new(entry.file_name.clone(), Some(entry.file_size))?;
        send_xymodem_block(
            io,
            0,
            XyBlockSize::Bytes128,
            &header.encode_block0_payload()?,
            true,
        )?;
        expect_byte_or_cancel(io, WANT_CRC)?;
        // The block-zero metadata is authoritative, so do not send bytes past
        // the declared size if the local file changes during the transfer.
        let mut limited_reader = (&mut entry.reader).take(entry.file_size);
        let entry_bytes =
            send_xymodem_blocks(io, &mut limited_reader, XyBlockSize::Bytes1024, true)?;
        if entry_bytes != entry.file_size {
            return Err(ModemTransferError::UnexpectedFrame);
        }
        total += entry_bytes;
        finish_xymodem_send(io)?;
    }

    let _ = wait_for_xymodem_start(io)?;
    send_xymodem_block(io, 0, XyBlockSize::Bytes128, &[0u8; 128], true)?;
    Ok(total)
}

pub fn receive_ymodem<I, F, W>(
    io: &mut I,
    mut open_writer: F,
) -> Result<Vec<YmodemFileHeader>, ModemTransferError>
where
    I: ModemIo,
    F: FnMut(&YmodemFileHeader) -> Result<W, ModemTransferError>,
    W: Write,
{
    let mut received = Vec::new();
    let mut retries = 0;
    loop {
        io.write_all(&[WANT_CRC])?;
        let header_block = match read_xymodem_packet(io, true)? {
            XymodemPacket::Block(block) if block.number == 0 => block,
            _ if retries < XYMODEM_RETRIES => {
                retries += 1;
                io.write_all(&[NAK])?;
                continue;
            }
            _ => return Err(ModemTransferError::UnexpectedFrame),
        };
        retries = 0;
        let header = YmodemFileHeader::parse_block0_payload(&header_block.payload)?;
        io.write_all(&[ACK])?;
        let Some(header) = header else {
            break;
        };

        io.write_all(&[WANT_CRC])?;
        let mut writer = open_writer(&header)?;
        receive_xymodem_blocks(io, &mut writer, true, header.file_size, true)?;
        received.push(header);
    }
    Ok(received)
}

fn send_xymodem_blocks<I: ModemIo, R: Read>(
    io: &mut I,
    reader: &mut R,
    block_size: XyBlockSize,
    use_crc: bool,
) -> Result<u64, ModemTransferError> {
    let mut number = 1u8;
    let mut total = 0u64;
    let mut buffer = vec![CPMEOF; block_size.len()];
    loop {
        buffer.fill(CPMEOF);
        let read = read_padded(reader, &mut buffer)?;
        if read == 0 {
            break;
        }
        send_xymodem_block(io, number, block_size, &buffer, use_crc)?;
        number = number.wrapping_add(1);
        total += read as u64;
    }
    Ok(total)
}

fn receive_xymodem_blocks<I: ModemIo, W: Write>(
    io: &mut I,
    writer: &mut W,
    use_crc: bool,
    expected_size: Option<u64>,
    use_ymodem_eot_handshake: bool,
) -> Result<u64, ModemTransferError> {
    let mut expected = 1u8;
    let mut total = 0u64;
    let mut retries = 0usize;
    loop {
        match read_xymodem_packet(io, use_crc) {
            Ok(XymodemPacket::EndOfTransmission) => {
                if expected_size.is_some_and(|size| total != size) {
                    return Err(ModemTransferError::UnexpectedFrame);
                }
                if use_ymodem_eot_handshake {
                    // YMODEM confirms EOT with NAK/EOT/ACK, unlike XMODEM's
                    // single EOT/ACK exchange.
                    io.write_all(&[NAK])?;
                    expect_byte_or_cancel(io, EOT)?;
                }
                writer.flush()?;
                io.write_all(&[ACK])?;
                return Ok(total);
            }
            Ok(XymodemPacket::Block(block)) => {
                if block.number == expected {
                    if expected_size == Some(total) {
                        return Err(ModemTransferError::UnexpectedFrame);
                    }
                    retries = 0;
                    let write_len = expected_size
                        .map(|size| size.saturating_sub(total).min(block.payload.len() as u64))
                        .unwrap_or(block.payload.len() as u64)
                        as usize;
                    if write_len > 0 {
                        writer.write_all(&block.payload[..write_len])?;
                        total += write_len as u64;
                    }
                    expected = expected.wrapping_add(1);
                } else {
                    // A lost ACK warrants another ACK, not another write or a renewed budget.
                    if retries >= XYMODEM_RETRIES {
                        return Err(ModemTransferError::UnexpectedFrame);
                    }
                    retries += 1;
                    if block.number != expected.wrapping_sub(1) {
                        io.write_all(&[NAK])?;
                        continue;
                    }
                }
                io.write_all(&[ACK])?;
            }
            Err(ModemTransferError::Cancelled) => return Err(ModemTransferError::Cancelled),
            Err(error @ ModemTransferError::InputBufferOverflow(_)) => return Err(error),
            Err(_) if retries < XYMODEM_RETRIES => {
                retries += 1;
                io.write_all(&[NAK])?;
            }
            Err(error) => return Err(error),
        }
    }
}

fn send_xymodem_block<I: ModemIo>(
    io: &mut I,
    number: u8,
    block_size: XyBlockSize,
    payload: &[u8],
    use_crc: bool,
) -> Result<(), ModemTransferError> {
    let block = XyBlock::new(number, block_size, payload)?;
    let encoded = if use_crc {
        block.encode_crc()
    } else {
        block.encode_checksum()
    };
    for _ in 0..XYMODEM_RETRIES {
        io.write_all(&encoded)?;
        match io.read_byte(XYMODEM_TIMEOUT) {
            Ok(ACK) => return Ok(()),
            Ok(NAK | WANT_CRC) | Err(ModemTransferError::Timeout) => continue,
            Ok(CAN) => {
                if io.read_byte(XYMODEM_TIMEOUT)? == CAN {
                    return Err(ModemTransferError::Cancelled);
                }
            }
            Ok(byte) => return Err(ModemTransferError::UnexpectedByte(byte)),
            Err(error) => return Err(error),
        }
    }
    Err(ModemTransferError::Timeout)
}

enum XymodemPacket {
    Block(XyBlock),
    EndOfTransmission,
}

fn read_xymodem_packet<I: ModemIo>(
    io: &mut I,
    use_crc: bool,
) -> Result<XymodemPacket, ModemTransferError> {
    let marker = io.read_byte(XYMODEM_TIMEOUT)?;
    match marker {
        EOT => Ok(XymodemPacket::EndOfTransmission),
        CAN => {
            if io.read_byte(XYMODEM_TIMEOUT)? == CAN {
                Err(ModemTransferError::Cancelled)
            } else {
                Err(ModemTransferError::UnexpectedByte(CAN))
            }
        }
        marker => {
            let size = XyBlockSize::from_marker(marker)
                .ok_or(ModemTransferError::UnexpectedByte(marker))?;
            let frame_len = 3 + size.len() + if use_crc { 2 } else { 1 };
            let mut raw = Vec::with_capacity(frame_len);
            raw.push(marker);
            while raw.len() < frame_len {
                let remaining = frame_len - raw.len();
                io.read_buffered(&mut raw, remaining, |_| false);
                if raw.len() < frame_len {
                    raw.push(io.read_byte(XYMODEM_TIMEOUT)?);
                }
            }
            let block = if use_crc {
                XyBlock::parse_crc(&raw)?
            } else {
                XyBlock::parse_checksum(&raw)?
            };
            Ok(XymodemPacket::Block(block))
        }
    }
}

fn wait_for_xymodem_start<I: ModemIo>(io: &mut I) -> Result<bool, ModemTransferError> {
    // Bootloaders may print status text before negotiation; it must not consume retries
    // or extend the time allowed for the receiver to start.
    let deadline = Instant::now() + XYMODEM_TIMEOUT;
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(ModemTransferError::Timeout)?;
        match io.read_byte(remaining)? {
            WANT_CRC => return Ok(true),
            NAK => return Ok(false),
            CAN => {
                if io.read_byte(deadline.saturating_duration_since(Instant::now()))? == CAN {
                    return Err(ModemTransferError::Cancelled);
                }
            }
            _ => {}
        }
    }
}

fn finish_xymodem_send<I: ModemIo>(io: &mut I) -> Result<(), ModemTransferError> {
    for _ in 0..XYMODEM_RETRIES {
        io.write_all(&[EOT])?;
        match io.read_byte(XYMODEM_TIMEOUT) {
            Ok(ACK) => return Ok(()),
            Ok(NAK) | Err(ModemTransferError::Timeout) => continue,
            Ok(CAN) => {
                if io.read_byte(XYMODEM_TIMEOUT)? == CAN {
                    return Err(ModemTransferError::Cancelled);
                }
            }
            Ok(byte) => return Err(ModemTransferError::UnexpectedByte(byte)),
            Err(error) => return Err(error),
        }
    }
    Err(ModemTransferError::Timeout)
}

fn expect_byte_or_cancel<I: ModemIo>(io: &mut I, expected: u8) -> Result<(), ModemTransferError> {
    match io.read_byte(XYMODEM_TIMEOUT)? {
        byte if byte == expected => Ok(()),
        CAN => {
            if io.read_byte(XYMODEM_TIMEOUT)? == CAN {
                Err(ModemTransferError::Cancelled)
            } else {
                Err(ModemTransferError::UnexpectedByte(CAN))
            }
        }
        byte => Err(ModemTransferError::UnexpectedByte(byte)),
    }
}

fn read_padded<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, ModemTransferError> {
    let mut total = 0usize;
    while total < buffer.len() {
        let read = reader.read(&mut buffer[total..])?;
        if read == 0 {
            break;
        }
        total += read;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::MemoryModemIo;
    use std::collections::VecDeque;

    struct ScriptedModemIo {
        input: VecDeque<Result<u8, ModemTransferError>>,
        writes: Vec<Vec<u8>>,
    }

    impl ModemIo for ScriptedModemIo {
        fn read_byte(&mut self, _timeout: Duration) -> Result<u8, ModemTransferError> {
            self.input
                .pop_front()
                .unwrap_or(Err(ModemTransferError::Timeout))
        }

        fn write_all(&mut self, bytes: &[u8]) -> Result<(), ModemTransferError> {
            self.writes.push(bytes.to_vec());
            Ok(())
        }
    }

    #[test]
    fn xmodem_send_emits_crc_blocks_and_eot() {
        let mut input = b"Bootloader waiting for firmware upload\r\n".to_vec();
        input.push(WANT_CRC);
        input.extend([ACK, ACK]);
        let mut io = MemoryModemIo::with_input(input);
        let sent = send_xmodem(&mut io, &mut b"hello".as_slice(), XmodemBlockMode::Bytes128)
            .expect("xmodem send");
        let output = io.take_output();
        assert_eq!(sent, 5);
        assert_eq!(output[0], crate::xymodem::SOH);
        assert_eq!(output[1], 1);
        assert_eq!(*output.last().unwrap(), EOT);
    }

    #[test]
    fn xmodem_send_supports_checksum_negotiation() {
        let mut input = Vec::new();
        input.push(NAK);
        input.extend([ACK, ACK]);
        let mut io = MemoryModemIo::with_input(input);
        let sent = send_xmodem(&mut io, &mut b"hello".as_slice(), XmodemBlockMode::Bytes128)
            .expect("xmodem send");
        let output = io.take_output();
        let block_len = 3 + XyBlockSize::Bytes128.len() + 1;
        let block = XyBlock::parse_checksum(&output[..block_len]).expect("checksum block");
        assert_eq!(sent, 5);
        assert_eq!(block.number, 1);
        assert_eq!(&block.payload[..5], b"hello");
        assert_eq!(output[block_len], EOT);
    }

    #[test]
    fn xmodem_send_retries_timed_out_blocks_and_eot() {
        for (start, check) in [(WANT_CRC, &[0x74, 0x90][..]), (NAK, &[0x92][..])] {
            let mut io = ScriptedModemIo {
                input: [
                    Ok(start),
                    Err(ModemTransferError::Timeout),
                    Ok(ACK),
                    Err(ModemTransferError::Timeout),
                    Ok(ACK),
                ]
                .into(),
                writes: Vec::new(),
            };

            let sent = send_xmodem(&mut io, &mut b"hello".as_slice(), XmodemBlockMode::Bytes128)
                .expect("recovered acknowledgements should finish the upload");

            let mut expected_block = b"\x01\x01\xfehello".to_vec();
            expected_block.resize(131, 0x1a);
            expected_block.extend_from_slice(check);
            assert_eq!(sent, 5);
            assert_eq!(
                io.writes,
                [expected_block.clone(), expected_block, vec![EOT], vec![EOT]]
            );
        }
    }

    #[test]
    fn xmodem_send_bounds_block_and_eot_timeout_retries() {
        for eot in [false, true] {
            let mut io = ScriptedModemIo {
                input: VecDeque::from([Ok(WANT_CRC)]),
                writes: Vec::new(),
            };
            if eot {
                io.input.push_back(Ok(ACK));
            }

            let result = send_xmodem(&mut io, &mut b"hello".as_slice(), XmodemBlockMode::Bytes128);

            assert!(matches!(result, Err(ModemTransferError::Timeout)));
            let mut expected_block = b"\x01\x01\xfehello".to_vec();
            expected_block.resize(131, 0x1a);
            expected_block.extend_from_slice(&[0x74, 0x90]);
            let expected = if eot {
                let mut writes = vec![expected_block];
                writes.extend(vec![vec![EOT]; XYMODEM_RETRIES]);
                writes
            } else {
                vec![expected_block; XYMODEM_RETRIES]
            };
            assert_eq!(io.writes, expected);
        }
    }

    #[test]
    fn xmodem_send_stops_on_cancellation_and_transport_errors() {
        for eot in [false, true] {
            for cancelled in [false, true] {
                let mut io = ScriptedModemIo {
                    input: VecDeque::from([Ok(WANT_CRC)]),
                    writes: Vec::new(),
                };
                if eot {
                    io.input.push_back(Ok(ACK));
                }
                io.input.push_back(Err(if cancelled {
                    ModemTransferError::Cancelled
                } else {
                    std::io::Error::from(std::io::ErrorKind::BrokenPipe).into()
                }));

                let result =
                    send_xmodem(&mut io, &mut b"hello".as_slice(), XmodemBlockMode::Bytes128);

                if cancelled {
                    assert!(matches!(result, Err(ModemTransferError::Cancelled)));
                } else {
                    assert!(matches!(result, Err(ModemTransferError::Io(error))
                        if error.kind() == std::io::ErrorKind::BrokenPipe));
                }
                assert_eq!(io.writes.len(), if eot { 2 } else { 1 });
            }
        }
    }

    #[test]
    fn ymodem_receive_truncates_cpm_padding_to_file_size() {
        #[derive(Clone)]
        struct SharedWriter(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

        impl std::io::Write for SharedWriter {
            fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
                self.0.borrow_mut().extend_from_slice(buffer);
                Ok(buffer.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let header = YmodemFileHeader::new("hello.txt", Some(5)).unwrap();
        let mut input = XyBlock::new(
            0,
            XyBlockSize::Bytes128,
            &header.encode_block0_payload().unwrap(),
        )
        .unwrap()
        .encode_crc();
        input.extend(
            XyBlock::new(1, XyBlockSize::Bytes128, b"hello")
                .unwrap()
                .encode_crc(),
        );
        input.extend([EOT, EOT]);
        input.extend(
            XyBlock::new(0, XyBlockSize::Bytes128, &[0u8; 128])
                .unwrap()
                .encode_crc(),
        );

        input.extend(b"prompt");
        let mut io = crate::ModemTransfer::new(&input);
        let output = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let writer = SharedWriter(output.clone());
        let received = receive_ymodem(&mut io, |_header| {
            Ok::<SharedWriter, ModemTransferError>(writer.clone())
        })
        .expect("ymodem receive");

        assert_eq!(received.len(), 1);
        assert_eq!(&*output.borrow(), b"hello");
        let replies: Vec<_> = std::iter::from_fn(|| io.take_server_write())
            .flatten()
            .collect();
        assert!(replies.windows(2).any(|bytes| bytes == [NAK, ACK]));
        assert_eq!(io.drain_remote_output(), b"prompt");
    }

    #[test]
    fn ymodem_rejects_short_files_before_ack_and_bounds_repeated_blocks() {
        let mut io = MemoryModemIo::with_input([EOT, EOT]);
        assert!(matches!(
            receive_xymodem_blocks(&mut io, &mut Vec::new(), true, Some(1), true),
            Err(ModemTransferError::UnexpectedFrame)
        ));
        assert!(!io.take_output().contains(&ACK));

        let first = XyBlock::new(1, XyBlockSize::Bytes128, b"ok")
            .unwrap()
            .encode_crc();
        let mut input = first.repeat(XYMODEM_RETRIES + 2);
        input.extend([EOT, EOT]);
        let mut io = MemoryModemIo::with_input(input);
        let mut out = Vec::new();
        assert!(matches!(
            receive_xymodem_blocks(&mut io, &mut out, true, Some(2), true),
            Err(ModemTransferError::UnexpectedFrame)
        ));
        assert_eq!(out, b"ok");
        assert_eq!(io.take_output(), vec![ACK; XYMODEM_RETRIES + 1]);
    }

    #[test]
    fn ymodem_send_starts_with_block_zero() {
        let mut input = Vec::new();
        input.extend([WANT_CRC, ACK, WANT_CRC, ACK, NAK, ACK, WANT_CRC, ACK]);
        let mut io = MemoryModemIo::with_input(input);
        let entry = YmodemSendEntry {
            file_name: "hello.txt".to_string(),
            file_size: 5,
            bytes: b"hello".to_vec(),
        };
        let sent = send_ymodem(&mut io, &[entry]).expect("ymodem send");
        let output = io.take_output();
        assert_eq!(sent, 5);
        assert_eq!(output[0], crate::xymodem::SOH);
        assert_eq!(output[1], 0);
        assert!(output.windows("hello.txt".len()).any(|w| w == b"hello.txt"));
        assert!(output.windows(2).any(|bytes| bytes == [EOT, EOT]));
    }

    #[test]
    fn ymodem_send_rejects_a_reader_shorter_than_its_declared_size() {
        let mut input = Vec::new();
        input.extend([WANT_CRC, ACK, WANT_CRC, ACK]);
        let mut io = MemoryModemIo::with_input(input);
        let mut entries = [YmodemSendStreamEntry {
            file_name: "short.bin".to_string(),
            file_size: 6,
            reader: b"short".as_slice(),
        }];

        let result = send_ymodem_stream(&mut io, &mut entries);

        assert!(matches!(result, Err(ModemTransferError::UnexpectedFrame)));
    }
}
