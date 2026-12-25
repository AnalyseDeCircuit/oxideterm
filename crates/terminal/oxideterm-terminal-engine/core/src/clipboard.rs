//! OSC 5522 framing. Only the initiating live pane can authorize a system operation.
use crate::event::{Event, EventListener};
use crate::stream::BASE64;
use base64::Engine;
use std::sync::{Arc, Weak};
use zeroize::Zeroizing;

pub const LIMIT: usize = 64 * 1024 * 1024;
pub const CHUNK: usize = 4096;
const IDLE: std::time::Duration = std::time::Duration::from_secs(60);
pub type Bytes = Zeroizing<Vec<u8>>;
pub const TEXT: &str = "text/plain";
pub const PNG: &str = "image/png";

#[derive(Default)]
pub struct Transfer {
    current: Option<Box<Upload>>,
    pending: Weak<Request>,
}

#[derive(Default)]
struct Upload {
    id: String,
    tail: Bytes,
    decoded: Bytes,
    deadline: Option<web_time::Instant>,
    mime: String,
    data: Vec<(String, Bytes)>,
    size: usize,
}

pub struct Request {
    pub id: String,
    pub action: Action,
}

pub enum Action {
    Read {
        types: Vec<String>,
        password: Option<Bytes>,
    },
    Write(Vec<(String, Bytes)>),
}

fn decode(value: &[u8]) -> Option<Bytes> {
    if !value.len().is_multiple_of(4) {
        return None;
    }
    BASE64.decode(value).ok().map(Bytes::new)
}

impl Upload {
    fn finish_type(&mut self) -> Result<(), &'static str> {
        if self.mime.is_empty() {
            return Ok(());
        }
        if !self.tail.is_empty() {
            let last = decode(&self.tail).ok_or("EINVAL")?;
            self.extend(&last)?;
            self.tail = Bytes::default();
        }
        let value = std::mem::take(&mut self.decoded);
        self.data.push((std::mem::take(&mut self.mime), value));
        Ok(())
    }

    fn extend(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() > LIMIT - self.size {
            return Err("EFBIG");
        }
        self.size += bytes.len();
        self.decoded.extend_from_slice(bytes);
        Ok(())
    }

    fn append(&mut self, mime: &str, data: &[u8]) -> Result<(), &'static str> {
        if mime != self.mime {
            self.finish_type()?;
            if self.data.len() >= 16 || self.data.iter().any(|(m, _)| m == mime) {
                return Err("EINVAL");
            }
            self.mime = mime.into();
        }
        if data.len() > CHUNK.div_ceil(3) * 4 {
            return Err("EFBIG");
        }
        // Padding is legal only in the final quartet of the entire MIME type.
        // Packet boundaries need not coincide with quartet boundaries.
        if !data.is_empty() {
            self.tail.extend_from_slice(data);
            let complete = self.tail.len().saturating_sub(1) / 4 * 4;
            if complete != 0 {
                if self.tail[..complete].contains(&b'=') {
                    return Err("EINVAL");
                }
                let chunk = decode(&self.tail[..complete]).ok_or("EINVAL")?;
                self.extend(&chunk)?;
                let rest = Bytes::new(self.tail[complete..].to_vec());
                self.tail = rest;
            }
            self.deadline = Some(web_time::Instant::now() + IDLE);
        }
        Ok(())
    }
}

pub fn packet(kind: &str, id: &str, status: &str) -> String {
    format!("\x1b]5522;type={kind}:status={status}{id}\x1b\\")
}

pub fn data_packet(id: &str, mime: &str, chunk: &[u8]) -> Zeroizing<String> {
    let name = BASE64.encode(mime);
    let mut packet = Zeroizing::new(format!("\x1b]5522;type=read:status=DATA:mime={name}{id};"));
    BASE64.encode_string(chunk, &mut packet);
    packet.push_str("\x1b\\");
    packet
}

pub fn paste_id(password: &[u8]) -> Zeroizing<String> {
    let mut id = Zeroizing::new(String::from(":pw="));
    BASE64.encode_string(password, &mut id);
    id
}

impl Transfer {
    pub(crate) fn deadline(&self) -> Option<web_time::Instant> {
        self.current.as_ref()?.deadline
    }
    pub(crate) fn expire(&mut self, listener: &impl EventListener) {
        if self
            .deadline()
            .is_some_and(|at| at <= web_time::Instant::now())
            && let Some(upload) = self.current.take()
        {
            listener.send_event(Event::PtyWrite(packet("write", &upload.id, "EIO")));
        }
    }

    fn deliver(&mut self, id: String, action: Action, listener: &impl EventListener) {
        if self.pending.strong_count() != 0 {
            let kind = if matches!(action, Action::Read { .. }) {
                "read"
            } else {
                "write"
            };
            listener.send_event(Event::PtyWrite(packet(kind, &id, "EBUSY")));
            return;
        }
        let request = Arc::new(Request { id, action });
        self.pending = Arc::downgrade(&request);
        listener.send_event(Event::MimeClipboard(request));
    }

    pub(crate) fn receive(&mut self, fields: &[&[u8]], listener: &impl EventListener) {
        self.expire(listener);
        let meta = fields.get(1).copied().unwrap_or_default();
        let mut kind = "";
        let mut mime = None;
        let mut pw = None;
        let mut named = false;
        let mut id = String::new();
        let mut primary = false;
        if let Ok(text) = std::str::from_utf8(meta)
            && text.len() <= 4096
        {
            for pair in text.split(':') {
                let Some((key, value)) = pair.split_once('=') else {
                    continue;
                };
                match key {
                    "type" => kind = value,
                    "loc" => primary = value == "primary",
                    "mime" => mime = Some(value.as_bytes()),
                    "pw" => {
                        pw = decode(value.as_bytes()).filter(|b| std::str::from_utf8(b).is_ok())
                    }
                    "name" => {
                        named = decode(value.as_bytes()).is_some_and(|b| {
                            std::str::from_utf8(&b).is_ok_and(|name| !name.trim().is_empty())
                        });
                    }
                    "id" => {
                        id = String::from(":id=");
                        id.extend(
                            value
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric() || "-_+.".contains(*c)),
                        );
                    }
                    _ => (),
                }
            }
        }
        let payload = fields.get(2).copied().unwrap_or_default();
        if kind == "read" {
            if primary {
                listener.send_event(Event::PtyWrite(packet("read", &id, "ENOSYS")));
                return;
            }
            if fields.len() != 3 || payload.len() > 4096 {
                return;
            }
            let Some(bytes) = decode(payload) else { return };
            let Ok(names) = std::str::from_utf8(&bytes) else {
                return;
            };
            let types = names
                .split_ascii_whitespace()
                .take(32)
                .map(str::to_owned)
                .collect();
            self.deliver(
                id,
                Action::Read {
                    types,
                    password: if named { pw } else { None },
                },
                listener,
            );
            return;
        }
        if kind == "write" {
            self.current = None;
            if primary || fields.len() > 2 {
                listener.send_event(Event::PtyWrite(packet(
                    "write",
                    &id,
                    if primary { "ENOSYS" } else { "EINVAL" },
                )));
            } else {
                self.current = Some(Box::new(Upload {
                    id,
                    deadline: Some(web_time::Instant::now() + IDLE),
                    ..Default::default()
                }));
            }
            return;
        }
        let Some(mut upload) = self.current.take() else {
            return;
        };
        let result = (|| {
            if fields.len() > 3 || (!id.is_empty() && id != upload.id) {
                return Err("EINVAL");
            }
            if kind == "wdata" && mime.is_none() && payload.is_empty() {
                upload.finish_type()?;
                return Ok(true);
            }
            let bytes = mime.and_then(decode).ok_or("EINVAL")?;
            let name = std::str::from_utf8(&bytes).map_err(|_| "EINVAL")?;
            if name.is_empty() || name.len() > 256 || !name.bytes().all(|b| b.is_ascii_graphic()) {
                return Err("EINVAL");
            }
            match kind {
                "wdata" => upload.append(name, payload)?,
                "walias" => {
                    // Both UTF-8 text names map to the same native string flavor.
                    let names = decode(payload).ok_or("EINVAL")?;
                    if !matches!(name, TEXT | "text/plain;charset=utf-8")
                        || !std::str::from_utf8(&names).is_ok_and(|s| {
                            s.split_ascii_whitespace()
                                .all(|a| matches!(a, TEXT | "text/plain;charset=utf-8"))
                        })
                    {
                        return Err("EINVAL");
                    }
                }
                _ => return Err("EINVAL"),
            }
            Ok(false)
        })();
        match result {
            Err(error) => listener.send_event(Event::PtyWrite(packet("write", &upload.id, error))),
            Ok(false) => self.current = Some(upload),
            Ok(true) => self.deliver(upload.id, Action::Write(upload.data), listener),
        }
    }
}
