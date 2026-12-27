// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{BufRead, Read, Write};

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize as _, Zeroizing};

use crate::{
    REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS, RemoteDesktopClipboardData,
    RemoteDesktopClipboardFormat, RemoteDesktopFrame, RemoteDesktopFrameCompression,
    RemoteDesktopFrameFormat, RemoteDesktopFrameUpdate, RemoteDesktopFrameUpdateBatch,
    RemoteDesktopHelperEvent, RemoteDesktopHelperRequest, RemoteDesktopRect, RemoteDesktopSize,
};

const MAX_BINARY_PAYLOAD_LEN: usize = 256 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum RemoteDesktopJsonLineError {
    #[error("remote desktop helper line is empty")]
    EmptyLine,
    #[error("remote desktop helper line read failed: {0}")]
    ReadFailed(#[from] std::io::Error),
    #[error("remote desktop helper JSON failed: {0}")]
    JsonFailed(#[from] serde_json::Error),
    #[error("remote desktop helper binary payload is too large: {0} bytes")]
    BinaryPayloadTooLarge(usize),
    #[error("remote desktop helper frame update batch is invalid")]
    InvalidFrameUpdateBatch,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteDesktopBinaryFrameUpdateHeader {
    size: RemoteDesktopSize,
    rect: RemoteDesktopRect,
    format: RemoteDesktopFrameFormat,
    #[serde(default)]
    graphics_epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trace_id: Option<u64>,
    #[serde(default)]
    compression: RemoteDesktopFrameCompression,
    payload_len: usize,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum RemoteDesktopBinaryEventHeader {
    FrameBinary {
        size: RemoteDesktopSize,
        format: RemoteDesktopFrameFormat,
        #[serde(default)]
        graphics_epoch: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trace_id: Option<u64>,
        #[serde(default)]
        compression: RemoteDesktopFrameCompression,
        payload_len: usize,
    },
    FrameUpdateBinary {
        size: RemoteDesktopSize,
        rect: RemoteDesktopRect,
        format: RemoteDesktopFrameFormat,
        #[serde(default)]
        graphics_epoch: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trace_id: Option<u64>,
        #[serde(default)]
        compression: RemoteDesktopFrameCompression,
        payload_len: usize,
    },
    FrameUpdateBatchBinary {
        updates: Vec<RemoteDesktopBinaryFrameUpdateHeader>,
        payload_len: usize,
    },
    ClipboardDataBinary {
        format: RemoteDesktopClipboardFormat,
        payload_len: usize,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum RemoteDesktopBinaryRequestHeader {
    ClipboardDataBinary {
        format: RemoteDesktopClipboardFormat,
        payload_len: usize,
    },
}

pub fn encode_request_line(
    request: &RemoteDesktopHelperRequest,
) -> Result<Zeroizing<String>, RemoteDesktopJsonLineError> {
    encode_line(request)
}

pub fn decode_request_line(
    line: &str,
) -> Result<RemoteDesktopHelperRequest, RemoteDesktopJsonLineError> {
    decode_line(line)
}

pub fn write_request_line(
    writer: &mut impl Write,
    request: &RemoteDesktopHelperRequest,
) -> Result<(), RemoteDesktopJsonLineError> {
    match request {
        RemoteDesktopHelperRequest::ClipboardData { data } => write_binary_request(
            writer,
            RemoteDesktopBinaryRequestHeader::ClipboardDataBinary {
                format: data.format,
                payload_len: data.bytes.len(),
            },
            &data.bytes,
        ),
        _ if request_contains_sensitive_data(request) => write_sensitive_line(writer, request),
        _ => write_plain_line(writer, request),
    }
}

pub fn read_request_line(
    reader: &mut impl BufRead,
) -> Result<Option<RemoteDesktopHelperRequest>, RemoteDesktopJsonLineError> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let result = (|| {
        let trimmed = trim_json_line(&line)?;
        if may_be_binary_request_header(trimmed)
            && let Ok(header) = serde_json::from_str::<RemoteDesktopBinaryRequestHeader>(trimmed)
        {
            return read_binary_request(reader, header).map(Some);
        }
        decode_line(trimmed).map(Some)
    })();
    // Zeroize credential- or text-bearing lines, as well as malformed lines
    // whose variant could not be identified.
    if match &result {
        Ok(Some(request)) => request_contains_sensitive_data(request),
        Ok(None) => false,
        Err(_) => true,
    } {
        line.zeroize();
    }
    result
}

pub fn encode_event_line(
    event: &RemoteDesktopHelperEvent,
) -> Result<Zeroizing<String>, RemoteDesktopJsonLineError> {
    encode_line(event)
}

pub fn decode_event_line(
    line: &str,
) -> Result<RemoteDesktopHelperEvent, RemoteDesktopJsonLineError> {
    decode_line(line)
}

impl RemoteDesktopHelperEvent {
    pub fn has_draw_commands(&self) -> bool {
        match self {
            Self::FrameUpdate { update } => update.draw.is_some(),
            Self::FrameUpdateBatch { batch } => batch.updates.iter().any(|u| u.draw.is_some()),
            _ => false,
        }
    }
}

pub fn write_event_line(
    writer: &mut impl Write,
    event: &RemoteDesktopHelperEvent,
) -> Result<(), RemoteDesktopJsonLineError> {
    if event.has_draw_commands() {
        return Err(RemoteDesktopJsonLineError::InvalidFrameUpdateBatch);
    }
    match event {
        RemoteDesktopHelperEvent::Frame { frame } => write_binary_event(
            writer,
            RemoteDesktopBinaryEventHeader::FrameBinary {
                size: frame.size,
                format: frame.format,
                graphics_epoch: frame.graphics_epoch,
                trace_id: frame.trace_id,
                compression: RemoteDesktopFrameCompression::None,
                payload_len: frame.bytes.len(),
            },
            &frame.bytes,
        ),
        RemoteDesktopHelperEvent::FrameUpdate { update } => write_binary_event(
            writer,
            RemoteDesktopBinaryEventHeader::FrameUpdateBinary {
                size: update.size,
                rect: update.rect,
                format: update.format,
                graphics_epoch: update.graphics_epoch,
                trace_id: update.trace_id,
                compression: update.compression,
                payload_len: update.bytes.len(),
            },
            &update.bytes,
        ),
        RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => {
            write_binary_frame_update_batch(writer, batch)
        }
        RemoteDesktopHelperEvent::ClipboardData { data } => write_binary_event(
            writer,
            RemoteDesktopBinaryEventHeader::ClipboardDataBinary {
                format: data.format,
                payload_len: data.bytes.len(),
            },
            &data.bytes,
        ),
        _ if event_contains_sensitive_data(event) => write_sensitive_line(writer, event),
        _ => write_plain_line(writer, event),
    }
}

pub fn read_event_line(
    reader: &mut impl BufRead,
) -> Result<Option<RemoteDesktopHelperEvent>, RemoteDesktopJsonLineError> {
    read_event_line_with_frame_buffer(reader, &mut |len| vec![0; len])
}

pub(crate) fn read_event_line_with_frame_buffer(
    reader: &mut impl BufRead,
    take_frame_buffer: &mut impl FnMut(usize) -> Vec<u8>,
) -> Result<Option<RemoteDesktopHelperEvent>, RemoteDesktopJsonLineError> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let result = (|| {
        let trimmed = trim_json_line(&line)?;
        if may_be_binary_event_header(trimmed)
            && let Ok(header) = serde_json::from_str::<RemoteDesktopBinaryEventHeader>(trimmed)
        {
            return read_binary_event(reader, header, take_frame_buffer).map(Some);
        }
        decode_line(trimmed).map(Some)
    })();
    // Clipboard text can contain user secrets even when high-frequency frame
    // and cursor headers do not; also clear unparseable lines defensively.
    if match &result {
        Ok(Some(event)) => event_contains_sensitive_data(event),
        Ok(None) => false,
        Err(_) => true,
    } {
        line.zeroize();
    }
    result
}

fn may_be_binary_request_header(trimmed: &str) -> bool {
    // Fast-path skip avoids a guaranteed failed JSON parse on high-frequency
    // pointer and keyboard requests while preserving full JSON compatibility
    // (including unicode-escaped type tags).
    trimmed.starts_with("{\"type\":\"clipboardDataBinary\"")
        || trimmed.contains("clipboardDataBinary")
        || trimmed.contains("\\u")
}

fn may_be_binary_event_header(trimmed: &str) -> bool {
    trimmed.starts_with("{\"type\":\"frameBinary\"")
        || trimmed.starts_with("{\"type\":\"frameUpdateBinary\"")
        || trimmed.starts_with("{\"type\":\"frameUpdateBatchBinary\"")
        || trimmed.starts_with("{\"type\":\"clipboardDataBinary\"")
        || trimmed.contains("Binary")
        || trimmed.contains("\\u")
}

fn request_contains_sensitive_data(request: &RemoteDesktopHelperRequest) -> bool {
    matches!(
        request,
        RemoteDesktopHelperRequest::StartConnect {
            socks_proxy: Some(_),
            ..
        } | RemoteDesktopHelperRequest::Connect { .. }
            | RemoteDesktopHelperRequest::Authenticate { .. }
            | RemoteDesktopHelperRequest::Key { .. }
            | RemoteDesktopHelperRequest::Text { .. }
            | RemoteDesktopHelperRequest::ClipboardText { .. }
            | RemoteDesktopHelperRequest::PasteText { .. }
    )
}

fn event_contains_sensitive_data(event: &RemoteDesktopHelperEvent) -> bool {
    matches!(event, RemoteDesktopHelperEvent::ClipboardText { .. })
}

fn encode_line<T: serde::Serialize>(
    value: &T,
) -> Result<Zeroizing<String>, RemoteDesktopJsonLineError> {
    // Take ownership of serde's allocation immediately so secret-bearing JSON
    // is cleared on success and every subsequent I/O error path.
    let mut line = Zeroizing::new(serde_json::to_string(value)?);
    line.push('\n');
    Ok(line)
}

fn encode_plain_line<T: serde::Serialize>(value: &T) -> Result<String, RemoteDesktopJsonLineError> {
    let mut line = serde_json::to_string(value)?;
    line.push('\n');
    Ok(line)
}

fn decode_line<T: serde::de::DeserializeOwned>(
    line: &str,
) -> Result<T, RemoteDesktopJsonLineError> {
    let trimmed = trim_json_line(line)?;
    Ok(serde_json::from_str(trimmed)?)
}

fn write_sensitive_line<T: serde::Serialize>(
    writer: &mut impl Write,
    value: &T,
) -> Result<(), RemoteDesktopJsonLineError> {
    writer.write_all(encode_line(value)?.as_bytes())?;
    writer.flush()?;
    Ok(())
}

fn write_plain_line<T: serde::Serialize>(
    writer: &mut impl Write,
    value: &T,
) -> Result<(), RemoteDesktopJsonLineError> {
    writer.write_all(encode_plain_line(value)?.as_bytes())?;
    writer.flush()?;
    Ok(())
}

fn trim_json_line(line: &str) -> Result<&str, RemoteDesktopJsonLineError> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.trim().is_empty() {
        return Err(RemoteDesktopJsonLineError::EmptyLine);
    }
    Ok(trimmed)
}

fn write_binary_event(
    writer: &mut impl Write,
    header: RemoteDesktopBinaryEventHeader,
    payload: &[u8],
) -> Result<(), RemoteDesktopJsonLineError> {
    writer.write_all(encode_plain_line(&header)?.as_bytes())?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

fn write_binary_request(
    writer: &mut impl Write,
    header: RemoteDesktopBinaryRequestHeader,
    payload: &[u8],
) -> Result<(), RemoteDesktopJsonLineError> {
    writer.write_all(encode_plain_line(&header)?.as_bytes())?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

fn write_binary_frame_update_batch(
    writer: &mut impl Write,
    batch: &RemoteDesktopFrameUpdateBatch,
) -> Result<(), RemoteDesktopJsonLineError> {
    if !batch.is_complete() || batch.updates.len() > REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS {
        return Err(RemoteDesktopJsonLineError::InvalidFrameUpdateBatch);
    }
    let payload_len = batch.byte_len();
    if payload_len > MAX_BINARY_PAYLOAD_LEN {
        return Err(RemoteDesktopJsonLineError::BinaryPayloadTooLarge(
            payload_len,
        ));
    }
    let updates = batch
        .updates
        .iter()
        .map(|update| RemoteDesktopBinaryFrameUpdateHeader {
            size: update.size,
            rect: update.rect,
            format: update.format,
            graphics_epoch: update.graphics_epoch,
            trace_id: update.trace_id,
            compression: update.compression,
            payload_len: update.bytes.len(),
        })
        .collect();
    let header = RemoteDesktopBinaryEventHeader::FrameUpdateBatchBinary {
        updates,
        payload_len,
    };
    writer.write_all(encode_plain_line(&header)?.as_bytes())?;
    for update in &batch.updates {
        writer.write_all(&update.bytes)?;
    }
    writer.flush()?;
    Ok(())
}

fn read_binary_event(
    reader: &mut impl Read,
    header: RemoteDesktopBinaryEventHeader,
    take_frame_buffer: &mut impl FnMut(usize) -> Vec<u8>,
) -> Result<RemoteDesktopHelperEvent, RemoteDesktopJsonLineError> {
    let header = match header {
        RemoteDesktopBinaryEventHeader::FrameUpdateBatchBinary {
            updates,
            payload_len,
        } => {
            return read_binary_frame_update_batch(reader, updates, payload_len, take_frame_buffer);
        }
        header => header,
    };
    let payload_len = match &header {
        RemoteDesktopBinaryEventHeader::FrameBinary { payload_len, .. }
        | RemoteDesktopBinaryEventHeader::FrameUpdateBinary { payload_len, .. }
        | RemoteDesktopBinaryEventHeader::ClipboardDataBinary { payload_len, .. } => *payload_len,
        RemoteDesktopBinaryEventHeader::FrameUpdateBatchBinary { .. } => unreachable!(),
    };
    if payload_len > MAX_BINARY_PAYLOAD_LEN {
        return Err(RemoteDesktopJsonLineError::BinaryPayloadTooLarge(
            payload_len,
        ));
    }
    let mut payload = match &header {
        RemoteDesktopBinaryEventHeader::FrameBinary { .. }
        | RemoteDesktopBinaryEventHeader::FrameUpdateBinary { .. } => {
            take_frame_buffer(payload_len)
        }
        _ => vec![0; payload_len],
    };
    reader.read_exact(&mut payload)?;
    Ok(match header {
        RemoteDesktopBinaryEventHeader::FrameBinary {
            size,
            format,
            graphics_epoch,
            trace_id,
            compression: RemoteDesktopFrameCompression::None,
            ..
        } => {
            let frame =
                RemoteDesktopFrame::new(size, format, payload).with_graphics_epoch(graphics_epoch);
            RemoteDesktopHelperEvent::Frame {
                frame: match trace_id {
                    Some(trace_id) => frame.with_trace_id(trace_id),
                    None => frame,
                },
            }
        }
        RemoteDesktopBinaryEventHeader::FrameUpdateBinary {
            size,
            rect,
            format,
            graphics_epoch,
            trace_id,
            compression: RemoteDesktopFrameCompression::None,
            ..
        } => {
            let update = RemoteDesktopFrameUpdate::new(size, rect, format, payload)
                .with_graphics_epoch(graphics_epoch);
            RemoteDesktopHelperEvent::FrameUpdate {
                update: match trace_id {
                    Some(trace_id) => update.with_trace_id(trace_id),
                    None => update,
                },
            }
        }
        RemoteDesktopBinaryEventHeader::FrameUpdateBatchBinary { .. } => unreachable!(),
        RemoteDesktopBinaryEventHeader::ClipboardDataBinary { format, .. } => {
            RemoteDesktopHelperEvent::ClipboardData {
                data: RemoteDesktopClipboardData::new(format, payload),
            }
        }
    })
}

fn read_binary_frame_update_batch(
    reader: &mut impl Read,
    updates: Vec<RemoteDesktopBinaryFrameUpdateHeader>,
    payload_len: usize,
    take_frame_buffer: &mut impl FnMut(usize) -> Vec<u8>,
) -> Result<RemoteDesktopHelperEvent, RemoteDesktopJsonLineError> {
    if updates.is_empty() || updates.len() > REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS {
        return Err(RemoteDesktopJsonLineError::InvalidFrameUpdateBatch);
    }
    let expected_payload_len = updates
        .iter()
        .map(|update| update.payload_len)
        .try_fold(0_usize, usize::checked_add)
        .ok_or(RemoteDesktopJsonLineError::InvalidFrameUpdateBatch)?;
    if payload_len != expected_payload_len {
        return Err(RemoteDesktopJsonLineError::InvalidFrameUpdateBatch);
    }
    if payload_len > MAX_BINARY_PAYLOAD_LEN {
        return Err(RemoteDesktopJsonLineError::BinaryPayloadTooLarge(
            payload_len,
        ));
    }

    // Read each region into its final allocation to avoid holding a second
    // batch-sized payload buffer while the UI is under graphics pressure.
    let mut decoded_updates = Vec::with_capacity(updates.len());
    for update in updates {
        let mut bytes = take_frame_buffer(update.payload_len);
        reader.read_exact(&mut bytes)?;
        let decoded_update =
            RemoteDesktopFrameUpdate::new(update.size, update.rect, update.format, bytes)
                .with_graphics_epoch(update.graphics_epoch);
        decoded_updates.push(match update.trace_id {
            Some(trace_id) => decoded_update.with_trace_id(trace_id),
            None => decoded_update,
        });
    }
    let batch = RemoteDesktopFrameUpdateBatch::new(decoded_updates);
    if !batch.is_complete() {
        return Err(RemoteDesktopJsonLineError::InvalidFrameUpdateBatch);
    }
    Ok(RemoteDesktopHelperEvent::FrameUpdateBatch { batch })
}

fn read_binary_request(
    reader: &mut impl Read,
    header: RemoteDesktopBinaryRequestHeader,
) -> Result<RemoteDesktopHelperRequest, RemoteDesktopJsonLineError> {
    let payload_len = match &header {
        RemoteDesktopBinaryRequestHeader::ClipboardDataBinary { payload_len, .. } => *payload_len,
    };
    if payload_len > MAX_BINARY_PAYLOAD_LEN {
        return Err(RemoteDesktopJsonLineError::BinaryPayloadTooLarge(
            payload_len,
        ));
    }
    let mut payload = vec![0; payload_len];
    reader.read_exact(&mut payload)?;
    Ok(match header {
        RemoteDesktopBinaryRequestHeader::ClipboardDataBinary { format, .. } => {
            RemoteDesktopHelperRequest::ClipboardData {
                data: RemoteDesktopClipboardData::new(format, payload),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::{
        RemoteDesktopFrame, RemoteDesktopFrameFormat, RemoteDesktopFrameUpdate,
        RemoteDesktopProtocol, RemoteDesktopRect, RemoteDesktopSessionStatus, RemoteDesktopSize,
    };

    use super::*;

    #[test]
    fn binary_events_preserve_raw_payloads_and_the_following_json_event() {
        let size = RemoteDesktopSize {
            width: 4,
            height: 1,
        };
        for (event, header_type, payload) in [
            (
                RemoteDesktopHelperEvent::Frame {
                    frame: RemoteDesktopFrame::new(
                        RemoteDesktopSize {
                            width: 1,
                            height: 1,
                        },
                        RemoteDesktopFrameFormat::Rgba8,
                        vec![1, 2, 3, 4],
                    ),
                },
                "frameBinary",
                vec![1, 2, 3, 4],
            ),
            (
                RemoteDesktopHelperEvent::FrameUpdateBatch {
                    batch: RemoteDesktopFrameUpdateBatch::new(vec![
                        RemoteDesktopFrameUpdate::new(
                            size,
                            RemoteDesktopRect::new(0, 0, 1, 1),
                            RemoteDesktopFrameFormat::Bgra8,
                            vec![1, 2, 3, 0xff],
                        )
                        .with_graphics_epoch(7)
                        .with_trace_id(42),
                        RemoteDesktopFrameUpdate::new(
                            size,
                            RemoteDesktopRect::new(3, 0, 1, 1),
                            RemoteDesktopFrameFormat::Bgra8,
                            vec![4, 5, 6, 0xff],
                        )
                        .with_graphics_epoch(7)
                        .with_trace_id(42),
                    ]),
                },
                "frameUpdateBatchBinary",
                vec![1, 2, 3, 0xff, 4, 5, 6, 0xff],
            ),
            (
                RemoteDesktopHelperEvent::ClipboardData {
                    data: RemoteDesktopClipboardData::new(
                        RemoteDesktopClipboardFormat::ImagePng,
                        vec![1, 2, 3, 4],
                    ),
                },
                "clipboardDataBinary",
                vec![1, 2, 3, 4],
            ),
            (
                RemoteDesktopHelperEvent::FrameUpdate {
                    update: RemoteDesktopFrameUpdate::new(
                        RemoteDesktopSize {
                            width: 4,
                            height: 4,
                        },
                        RemoteDesktopRect::new(1, 1, 1, 1),
                        RemoteDesktopFrameFormat::Bgra8,
                        vec![9, 8, 7, 6],
                    ),
                },
                "frameUpdateBinary",
                vec![9, 8, 7, 6],
            ),
        ] {
            let mut bytes = Vec::new();
            write_event_line(&mut bytes, &event).unwrap();
            let header_end = bytes.iter().position(|byte| *byte == b'\n').unwrap();
            let header: serde_json::Value = serde_json::from_slice(&bytes[..header_end]).unwrap();
            assert_eq!(header["type"], header_type);
            assert_eq!(header["payloadLen"], payload.len());
            if header_type == "clipboardDataBinary" {
                assert_eq!(header["format"], "image-png");
            }
            assert_eq!(&bytes[header_end + 1..], payload, "{header_type}");

            let status = RemoteDesktopHelperEvent::Status {
                status: RemoteDesktopSessionStatus::Connected,
                message: None,
            };
            write_event_line(&mut bytes, &status).unwrap();
            let mut reader = Cursor::new(bytes);
            assert_eq!(
                read_event_line(&mut reader).unwrap(),
                Some(event),
                "{header_type}"
            );
            assert_eq!(
                read_event_line(&mut reader).unwrap(),
                Some(status),
                "{header_type}"
            );
            assert_eq!(read_event_line(&mut reader).unwrap(), None);
        }
    }

    #[test]
    fn clipboard_data_request_uses_json_header_with_raw_payload() {
        let request = RemoteDesktopHelperRequest::ClipboardData {
            data: RemoteDesktopClipboardData::new(
                RemoteDesktopClipboardFormat::ImageJpeg,
                vec![5, 6, 7],
            ),
        };
        let mut bytes = Vec::new();

        write_request_line(&mut bytes, &request).unwrap();

        let header_end = bytes.iter().position(|byte| *byte == b'\n').unwrap();
        let header = std::str::from_utf8(&bytes[..header_end]).unwrap();
        assert!(header.contains("\"type\":\"clipboardDataBinary\""));
        assert!(header.contains("\"format\":\"image-jpeg\""));
        assert!(header.contains("\"payloadLen\":3"));
        assert_eq!(&bytes[(header_end + 1)..], &[5, 6, 7]);

        let decoded = read_request_line(&mut Cursor::new(bytes)).unwrap().unwrap();
        assert_eq!(decoded, request);
    }

    #[test]
    fn empty_lines_are_rejected() {
        let error = decode_request_line("\n").unwrap_err().to_string();

        assert!(error.contains("empty"));
    }

    #[test]
    fn request_line_uses_camel_case_variant_fields() {
        let request = RemoteDesktopHelperRequest::Connect {
            protocol: RemoteDesktopProtocol::Vnc,
            endpoint: crate::RemoteDesktopEndpoint::for_protocol(
                "127.0.0.1",
                RemoteDesktopProtocol::Vnc,
            ),
            username: None,
            password: None,
            domain: None,
            size: RemoteDesktopSize {
                width: 1024,
                height: 768,
            },
            scale_factor: Some(125),
            read_only: true,
        };

        let line = encode_request_line(&request).unwrap();
        let decoded = decode_request_line(&line).unwrap();

        assert!(line.contains("\"readOnly\":true"));
        assert!(line.contains("\"scaleFactor\":125"));
        assert!(!line.contains("read_only"));
        assert_eq!(decoded, request);
    }

    #[test]
    fn event_line_uses_camel_case_variant_fields() {
        let event = RemoteDesktopHelperEvent::Terminated { exit_code: Some(7) };

        let line = encode_event_line(&event).unwrap();
        let decoded = decode_event_line(&line).unwrap();

        assert!(line.contains("\"exitCode\":7"));
        assert!(!line.contains("exit_code"));
        assert_eq!(decoded, event);
    }
}
