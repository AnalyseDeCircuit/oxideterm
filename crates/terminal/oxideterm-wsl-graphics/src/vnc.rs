// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Local RFB transport for WSL graphics sessions.
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, tcp::OwnedReadHalf, tcp::OwnedWriteHalf},
    sync::{mpsc, oneshot},
    time::MissedTickBehavior,
};

// A complete 8K desktop fits, but neither the desktop nor an update batch
// can claim arbitrary memory from wire lengths.
const MAX_FRAME_BYTES: usize = 128 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 1024 * 1024;
fn frame_bytes(width: u16, height: u16) -> Result<usize, String> {
    usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n > 0 && n <= MAX_FRAME_BYTES)
        .ok_or_else(|| "Invalid VNC framebuffer dimensions".to_string())
}
async fn discard(reader: &mut (impl AsyncRead + Unpin), len: usize) -> Result<(), String> {
    if len > MAX_TEXT_BYTES {
        return Err("VNC message too large".into());
    }
    let n = tokio::io::copy(&mut reader.take(len as u64), &mut tokio::io::sink())
        .await
        .map_err(|e| e.to_string())?;
    if n != len as u64 {
        return Err("Incomplete VNC message".into());
    }
    Ok(())
}
const VNC_FRAME_TICK: Duration = Duration::from_millis(33);
const VNC_PROTOCOL_VERSION: &[u8; 12] = b"RFB 003.008\n";
const VNC_SECURITY_NONE: u8 = 1;
const VNC_ENCODING_RAW: i32 = 0;
const VNC_ENCODING_COPY_RECT: i32 = 1;
const VNC_ENCODING_DESKTOP_SIZE: i32 = -223;
#[derive(Clone, Debug)]
pub struct GraphicsVncFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug)]
pub enum GraphicsVncWorkerEvent {
    Connected {
        session_id: String,
    },
    Frame {
        session_id: String,
        frame: GraphicsVncFrame,
    },
    Disconnected {
        session_id: String,
        reason: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub enum GraphicsVncInput {
    Pointer { x: u16, y: u16, buttons: u8 },
    Key { keysym: u32, down: bool },
}
pub async fn run_graphics_vnc_worker(
    session_id: String,
    vnc_port: u16,
    mut input_rx: mpsc::Receiver<GraphicsVncInput>,
    frame_requested: impl Fn() -> bool + Send,
    mut stop_rx: oneshot::Receiver<()>,
    event_sink: impl Fn(GraphicsVncWorkerEvent) + Send + Sync + 'static,
) {
    let connected = tokio::select! {
        _ = &mut stop_rx => return,
        r = connect_graphics_vnc(vnc_port) => r
    };
    let (mut client, mut server_rx) = match connected {
        Ok(client) => client,
        Err(error) => {
            event_sink(GraphicsVncWorkerEvent::Disconnected {
                session_id,
                reason: Some(error),
            });
            return;
        }
    };

    let mut framebuffer = GraphicsVncFramebuffer::new(client.width, client.height);
    event_sink(GraphicsVncWorkerEvent::Connected {
        session_id: session_id.clone(),
    });

    let mut ticker = tokio::time::interval(VNC_FRAME_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut dirty = false;
    let mut pending = false;
    let mut initial = true;

    let stream = async {
        loop {
            tokio::select! {
                input = input_rx.recv() => {
                    let Some(first) = input else { return Ok::<(), String>(()); };
                    client.flush_inputs(first, &mut input_rx).await?;
                }
                update = server_rx.recv() => {
                    let event = update.ok_or_else(|| "VNC reader stopped".to_owned())??;
                    if matches!(event, VncServerEvent::Batch(_)) {
                        pending = false;
                    }
                    dirty |= framebuffer.apply(event);
                    client.width = framebuffer.width as u16;
                    client.height = framebuffer.height as u16;
                }
                _ = ticker.tick() => {
                    // Do not allocate a frame while hidden or waiting for the previous upload.
                    if dirty && frame_requested() && let Some(frame) = framebuffer.frame() {
                        dirty = false;
                        event_sink(GraphicsVncWorkerEvent::Frame {
                            session_id: session_id.clone(),
                            frame
                        });
                    }
                    if !pending {
                        pending = true;
                        client.request_framebuffer_update(!std::mem::take(&mut initial)).await?;
                    }
                }
            }
        }
    };
    tokio::select! {
        _ = &mut stop_rx => { let _ = client.shutdown().await; }
        result = stream => event_sink(GraphicsVncWorkerEvent::Disconnected {
            session_id,
            reason: result.err()
        }),
    }
}

async fn connect_graphics_vnc(
    vnc_port: u16,
) -> Result<
    (
        GraphicsVncClient,
        mpsc::Receiver<Result<VncServerEvent, String>>,
    ),
    String,
> {
    let mut stream = TcpStream::connect(("127.0.0.1", vnc_port))
        .await
        .map_err(|error| error.to_string())?;

    handshake_vnc(&mut stream).await?;
    let (width, height) = read_server_init(&mut stream).await?;
    write_pixel_format(&mut stream).await?;
    write_encodings(&mut stream).await?;

    let (reader, writer) = stream.into_split();
    let (event_tx, event_rx) = mpsc::channel(1);
    tokio::spawn(async move {
        read_vnc_events(reader, event_tx).await;
    });

    Ok((
        GraphicsVncClient {
            writer,
            width,
            height,
        },
        event_rx,
    ))
}

struct GraphicsVncClient {
    writer: OwnedWriteHalf,
    width: u16,
    height: u16,
}

impl GraphicsVncClient {
    async fn flush_inputs(
        &mut self,
        mut pending: GraphicsVncInput,
        rx: &mut mpsc::Receiver<GraphicsVncInput>,
    ) -> Result<(), String> {
        for _ in 0..63 {
            let Ok(next) = rx.try_recv() else {
                break;
            };
            // Only consecutive motion at unchanged button state is replaceable.
            if !matches!(
                (&pending, &next),
                (GraphicsVncInput::Pointer { buttons: a, .. }, GraphicsVncInput::Pointer { buttons: b, .. })
                    if a == b
            ) {
                self.send_input(pending).await?;
            }
            pending = next;
        }
        self.send_input(pending).await
    }
    async fn send_input(&mut self, input: GraphicsVncInput) -> Result<(), String> {
        match input {
            GraphicsVncInput::Pointer { x, y, buttons } => {
                let mut message = Vec::with_capacity(6);
                message.push(5);
                message.push(buttons);
                push_be_u16(&mut message, x);
                push_be_u16(&mut message, y);
                self.writer
                    .write_all(&message)
                    .await
                    .map_err(|error| error.to_string())
            }
            GraphicsVncInput::Key { keysym, down } => {
                let mut message = Vec::with_capacity(8);
                message.push(4);
                message.push(u8::from(down));
                message.extend_from_slice(&[0, 0]);
                push_be_u32(&mut message, keysym);
                self.writer
                    .write_all(&message)
                    .await
                    .map_err(|error| error.to_string())
            }
        }
    }

    async fn request_framebuffer_update(&mut self, incremental: bool) -> Result<(), String> {
        let mut message = Vec::with_capacity(10);
        message.push(3);
        message.push(u8::from(incremental));
        push_be_u16(&mut message, 0);
        push_be_u16(&mut message, 0);
        push_be_u16(&mut message, self.width);
        push_be_u16(&mut message, self.height);
        self.writer
            .write_all(&message)
            .await
            .map_err(|error| error.to_string())
    }

    async fn shutdown(&mut self) -> Result<(), std::io::Error> {
        self.writer.shutdown().await
    }
}

async fn handshake_vnc(stream: &mut TcpStream) -> Result<(), String> {
    let server_version = read_exact_array::<12, _>(stream)
        .await
        .map_err(|error| error.to_string())?;
    if !server_version.starts_with(b"RFB ") {
        return Err("VNC server did not send an RFB protocol banner".to_string());
    }

    stream
        .write_all(VNC_PROTOCOL_VERSION)
        .await
        .map_err(|error| error.to_string())?;

    // RFB 3.7/3.8 sends a list of security types. Xtigervnc uses this path.
    let count = read_u8(stream).await.map_err(|error| error.to_string())?;
    if count == 0 {
        let reason = read_reason(stream)
            .await
            .unwrap_or_else(|_| "unknown".to_string());
        return Err(format!(
            "VNC server rejected security negotiation: {reason}"
        ));
    }

    let mut security_types = vec![0; count as usize];
    stream
        .read_exact(&mut security_types)
        .await
        .map_err(|error| error.to_string())?;
    if !security_types.contains(&VNC_SECURITY_NONE) {
        return Err("VNC server requires authentication, but WSL Graphics starts Xtigervnc with SecurityTypes None".to_string());
    }

    stream
        .write_all(&[VNC_SECURITY_NONE])
        .await
        .map_err(|error| error.to_string())?;
    let security_result = read_be_u32(stream)
        .await
        .map_err(|error| error.to_string())?;
    if security_result != 0 {
        let reason = read_reason(stream)
            .await
            .unwrap_or_else(|_| "unknown".to_string());
        return Err(format!("VNC security negotiation failed: {reason}"));
    }

    // Shared mode matches the previous embedded viewer and avoids disconnecting external viewers.
    stream
        .write_all(&[1])
        .await
        .map_err(|error| error.to_string())
}

async fn read_server_init(stream: &mut TcpStream) -> Result<(u16, u16), String> {
    let init = read_exact_array::<24, _>(stream)
        .await
        .map_err(|error| error.to_string())?;
    let width = be_u16(&init[0..2]);
    let height = be_u16(&init[2..4]);
    let name_len = be_u32(&init[20..24]) as usize;
    frame_bytes(width, height)?;
    discard(stream, name_len).await?;
    Ok((width, height))
}

async fn write_pixel_format(stream: &mut TcpStream) -> Result<(), String> {
    let mut message = Vec::with_capacity(20);
    message.extend_from_slice(&[0, 0, 0, 0]);
    message.extend_from_slice(&[
        32, 24, 0, 1, // bits-per-pixel, depth, little-endian, true-color
        0, 255, 0, 255, 0, 255, // color max values
        16, 8, 0, // red, green, blue shifts => BGRA byte order on little endian
        0, 0, 0,
    ]);
    stream
        .write_all(&message)
        .await
        .map_err(|error| error.to_string())
}

async fn write_encodings(stream: &mut TcpStream) -> Result<(), String> {
    let mut message = Vec::with_capacity(12);
    message.push(2);
    message.push(0);
    push_be_u16(&mut message, 2);
    push_be_i32(&mut message, VNC_ENCODING_COPY_RECT);
    push_be_i32(&mut message, VNC_ENCODING_RAW);
    stream
        .write_all(&message)
        .await
        .map_err(|error| error.to_string())
}

async fn read_vnc_events(
    mut reader: OwnedReadHalf,
    event_tx: mpsc::Sender<Result<VncServerEvent, String>>,
) {
    loop {
        let Ok(permit) = event_tx.reserve().await else {
            return;
        };
        let result = tokio::select! {
            _ = event_tx.closed() => return,
            event = read_vnc_event(&mut reader) => event
        };
        let should_stop = result.is_err();
        permit.send(result);
        if should_stop {
            return;
        }
    }
}

async fn read_vnc_event(reader: &mut OwnedReadHalf) -> Result<VncServerEvent, String> {
    let message_type = read_u8(reader).await.map_err(|error| error.to_string())?;
    match message_type {
        0 => read_framebuffer_update(reader).await,
        1 => {
            skip_color_map_entries(reader).await?;
            Ok(VncServerEvent::Noop)
        }
        2 => Ok(VncServerEvent::Noop),
        3 => {
            skip_server_cut_text(reader).await?;
            Ok(VncServerEvent::Noop)
        }
        other => Err(format!("Unsupported VNC server message type {other}")),
    }
}

async fn read_framebuffer_update(reader: &mut OwnedReadHalf) -> Result<VncServerEvent, String> {
    let _padding = read_u8(reader).await.map_err(|error| error.to_string())?;
    let rect_count = read_be_u16(reader)
        .await
        .map_err(|error| error.to_string())?;
    let mut remaining = MAX_FRAME_BYTES;
    let mut events = Vec::with_capacity(rect_count as usize);

    for _ in 0..rect_count {
        let header = read_exact_array::<12, _>(reader)
            .await
            .map_err(|error| error.to_string())?;
        let rect = RfbRect {
            x: be_u16(&header[0..2]),
            y: be_u16(&header[2..4]),
            width: be_u16(&header[4..6]),
            height: be_u16(&header[6..8]),
        };
        let encoding = be_i32(&header[8..12]);
        match encoding {
            VNC_ENCODING_RAW => {
                let byte_len = frame_bytes(rect.width, rect.height)?;
                remaining = remaining
                    .checked_sub(byte_len)
                    .ok_or_else(|| "VNC update too large".to_owned())?;
                let mut data = vec![0; byte_len];
                reader
                    .read_exact(&mut data)
                    .await
                    .map_err(|error| error.to_string())?;
                events.push(VncServerEvent::RawImage(rect, data));
            }
            VNC_ENCODING_COPY_RECT => {
                let source = read_exact_array::<4, _>(reader)
                    .await
                    .map_err(|error| error.to_string())?;
                events.push(VncServerEvent::CopyRect {
                    dst: rect,
                    src_x: be_u16(&source[0..2]),
                    src_y: be_u16(&source[2..4]),
                });
            }
            VNC_ENCODING_DESKTOP_SIZE => {
                frame_bytes(rect.width, rect.height)?;
                events.push(VncServerEvent::SetResolution {
                    width: rect.width,
                    height: rect.height,
                });
            }
            other => return Err(format!("Unsupported VNC rectangle encoding {other}")),
        }
    }

    Ok(VncServerEvent::Batch(events))
}

async fn skip_color_map_entries(reader: &mut OwnedReadHalf) -> Result<(), String> {
    let _padding = read_u8(reader).await.map_err(|error| error.to_string())?;
    let _first = read_be_u16(reader)
        .await
        .map_err(|error| error.to_string())?;
    let count = read_be_u16(reader)
        .await
        .map_err(|error| error.to_string())?;
    let mut skip = vec![0; count as usize * 6];
    reader
        .read_exact(&mut skip)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn skip_server_cut_text(reader: &mut OwnedReadHalf) -> Result<(), String> {
    let _padding = read_exact_array::<3, _>(reader)
        .await
        .map_err(|error| error.to_string())?;
    let len = read_be_u32(reader)
        .await
        .map_err(|error| error.to_string())? as usize;
    discard(reader, len).await
}

async fn read_reason(stream: &mut TcpStream) -> std::io::Result<String> {
    let len = read_be_u32(stream).await? as usize;
    if len > MAX_TEXT_BYTES {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data).await?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

async fn read_u8(reader: &mut (impl AsyncRead + Unpin)) -> std::io::Result<u8> {
    let mut byte = [0; 1];
    reader.read_exact(&mut byte).await?;
    Ok(byte[0])
}

async fn read_be_u16(reader: &mut (impl AsyncRead + Unpin)) -> std::io::Result<u16> {
    let bytes = read_exact_array::<2, _>(reader).await?;
    Ok(be_u16(&bytes))
}

async fn read_be_u32(reader: &mut (impl AsyncRead + Unpin)) -> std::io::Result<u32> {
    let bytes = read_exact_array::<4, _>(reader).await?;
    Ok(be_u32(&bytes))
}

async fn read_exact_array<const N: usize, R: AsyncRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<[u8; N]> {
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes).await?;
    Ok(bytes)
}

fn be_u16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn be_u32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn be_i32(bytes: &[u8]) -> i32 {
    i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn push_be_u16(message: &mut Vec<u8>, value: u16) {
    message.extend_from_slice(&value.to_be_bytes());
}

fn push_be_u32(message: &mut Vec<u8>, value: u32) {
    message.extend_from_slice(&value.to_be_bytes());
}

fn push_be_i32(message: &mut Vec<u8>, value: i32) {
    message.extend_from_slice(&value.to_be_bytes());
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RfbRect {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
}

#[derive(Debug)]
enum VncServerEvent {
    SetResolution {
        width: u16,
        height: u16,
    },
    RawImage(RfbRect, Vec<u8>),
    CopyRect {
        dst: RfbRect,
        src_x: u16,
        src_y: u16,
    },
    Batch(Vec<VncServerEvent>),
    Noop,
}

struct GraphicsVncFramebuffer {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl GraphicsVncFramebuffer {
    fn new(width: u16, height: u16) -> Self {
        let width = width as u32;
        let height = height as u32;
        Self {
            width,
            height,
            bgra: vec![0; width as usize * height as usize * 4],
        }
    }

    fn apply(&mut self, event: VncServerEvent) -> bool {
        match event {
            VncServerEvent::SetResolution { width, height } => {
                self.width = width as u32;
                self.height = height as u32;
                self.bgra = vec![0; self.width as usize * self.height as usize * 4];
                true
            }
            VncServerEvent::RawImage(rect, data) => self.draw_rect(rect, &data),
            VncServerEvent::CopyRect { dst, src_x, src_y } => self.copy_rect(dst, src_x, src_y),
            VncServerEvent::Batch(events) => {
                let mut changed = false;
                for event in events {
                    changed |= self.apply(event);
                }
                changed
            }
            VncServerEvent::Noop => false,
        }
    }

    fn frame(&self) -> Option<GraphicsVncFrame> {
        if self.width == 0 || self.height == 0 || self.bgra.is_empty() {
            return None;
        }
        Some(GraphicsVncFrame {
            width: self.width,
            height: self.height,
            bgra: self.bgra.clone(),
        })
    }

    fn draw_rect(&mut self, rect: RfbRect, data: &[u8]) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let rect_x = rect.x as u32;
        let rect_y = rect.y as u32;
        let rect_w = rect.width as u32;
        let rect_h = rect.height as u32;
        if rect_x >= self.width || rect_y >= self.height || rect_w == 0 || rect_h == 0 {
            return false;
        }
        let copy_w = rect_w.min(self.width - rect_x);
        let copy_h = rect_h.min(self.height - rect_y);
        let needed = rect_w as usize * rect_h as usize * 4;
        if data.len() < needed {
            return false;
        }

        for y in 0..copy_h {
            let src_start = ((y * rect_w) * 4) as usize;
            let src_end = src_start + (copy_w * 4) as usize;
            let dst_start = (((rect_y + y) * self.width + rect_x) * 4) as usize;
            let dst_end = dst_start + (copy_w * 4) as usize;
            self.bgra[dst_start..dst_end].copy_from_slice(&data[src_start..src_end]);
        }
        true
    }

    fn copy_rect(&mut self, dst: RfbRect, src_x: u16, src_y: u16) -> bool {
        if self.width == 0 || self.height == 0 || dst.width == 0 || dst.height == 0 {
            return false;
        }
        let copy_w = dst.width as u32;
        let copy_h = dst.height as u32;
        let src_x = src_x as u32;
        let src_y = src_y as u32;
        let dst_x = dst.x as u32;
        let dst_y = dst.y as u32;
        if src_x >= self.width
            || src_y >= self.height
            || dst_x >= self.width
            || dst_y >= self.height
        {
            return false;
        }
        let copy_w = copy_w.min(self.width - src_x).min(self.width - dst_x);
        let copy_h = copy_h.min(self.height - src_y).min(self.height - dst_y);
        for row in 0..copy_h {
            let y = if dst_y > src_y { copy_h - 1 - row } else { row };
            let src = (((src_y + y) * self.width + src_x) * 4) as usize;
            let dst = (((dst_y + y) * self.width + dst_x) * 4) as usize;
            self.bgra.copy_within(src..src + copy_w as usize * 4, dst);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framebuffer_draws_bgra_rect() {
        let mut fb = GraphicsVncFramebuffer::new(2, 2);
        assert!(fb.apply(VncServerEvent::RawImage(
            RfbRect {
                x: 1,
                y: 0,
                width: 1,
                height: 2,
            },
            vec![1, 2, 3, 255, 4, 5, 6, 255],
        )));
        let frame = fb.frame().unwrap();
        assert_eq!(
            frame.bgra,
            vec![0, 0, 0, 0, 1, 2, 3, 255, 0, 0, 0, 0, 4, 5, 6, 255]
        );
    }

    #[test]
    fn framebuffer_copies_rect_without_overlapping_corruption() {
        assert!(frame_bytes(u16::MAX, u16::MAX).is_err());
        assert_eq!(frame_bytes(3840, 2160).unwrap(), 33_177_600);
        let mut vertical = GraphicsVncFramebuffer::new(1, 3);
        vertical.bgra = vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255];
        assert!(vertical.copy_rect(
            RfbRect {
                x: 0,
                y: 1,
                width: 1,
                height: 2
            },
            0,
            0
        ));
        assert_eq!(vertical.bgra, [1, 0, 0, 255, 1, 0, 0, 255, 2, 0, 0, 255]);
        let mut fb = GraphicsVncFramebuffer::new(3, 1);
        fb.apply(VncServerEvent::RawImage(
            RfbRect {
                x: 0,
                y: 0,
                width: 3,
                height: 1,
            },
            vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255],
        ));
        assert!(fb.apply(VncServerEvent::CopyRect {
            dst: RfbRect {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            },
            src_x: 0,
            src_y: 0,
        }));
        assert_eq!(
            fb.frame().unwrap().bgra,
            vec![1, 0, 0, 255, 1, 0, 0, 255, 2, 0, 0, 255]
        );
    }
}
