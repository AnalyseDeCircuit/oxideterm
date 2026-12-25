//! Keep clipboard data out of user input recording, broadcast, history and plugin paths.
use super::*;
use oxideterm_terminal::mime_clipboard::{self as wire, Action, Bytes, PNG, TEXT};

pub(super) struct Grant {
    _expiry: gpui::Task<()>,
    at: Instant,
    secret: Zeroizing<String>,
    data: Vec<(&'static str, Bytes)>,
}

fn contents(item: gpui::ClipboardItem, text: bool, png: bool) -> Vec<(&'static str, Bytes)> {
    let mut data = Vec::new();
    for entry in item.into_entries() {
        match entry {
            gpui::ClipboardEntry::String(s)
                if text && s.text.len() <= wire::LIMIT && !data.iter().any(|(t, _)| *t == TEXT) =>
            {
                data.push((TEXT, Bytes::new(s.text.into_bytes())))
            }
            gpui::ClipboardEntry::Image(i)
                if png
                    && i.format == gpui::ImageFormat::Png
                    && i.bytes.len() <= wire::LIMIT
                    && !data.iter().any(|(t, _)| *t == PNG) =>
            {
                data.push((PNG, Bytes::new(i.bytes)))
            }
            _ => (),
        }
    }
    data
}

impl TerminalPane {
    fn mime_send(&self, bytes: &[u8]) -> bool {
        self.terminal_accepts_input()
            && !self.modem_transfer_active()
            && self.terminal.lock().write_protocol_bytes(bytes).is_ok()
    }

    fn mime_read(&self, id: &str, data: &[(&str, Bytes)], requested: &[String]) {
        let respond = |s| self.mime_send(wire::packet("read", id, s).as_bytes());
        if !respond("OK") {
            return;
        }
        let mut send = |bytes: &[u8]| self.mime_send(bytes);
        if requested == ["."] {
            let list = data.iter().map(|v| v.0).collect::<Vec<_>>().join(" ");
            if !wire::send_data(id, ".", list.as_bytes(), &mut send) {
                return;
            }
        } else {
            for (mime, bytes) in data {
                if let Some(name) = requested.iter().find(|s| {
                    *s == mime || (*mime == TEXT && s.as_str() == "text/plain;charset=utf-8")
                }) && !wire::send_data(id, name, bytes, &mut send)
                {
                    return;
                }
            }
        }
        respond("DONE");
    }

    pub(super) fn offer_paste(&mut self, item: gpui::ClipboardItem, cx: &mut Context<Self>) {
        self.mime_grant = None;
        let data = contents(item, true, self.settings.osc_png_read);
        // The protocol base64-encodes a UTF-8 password, not arbitrary random bytes.
        let secret = Zeroizing::new(format!("{:032x}", rand10::random::<u128>()));
        let id = wire::paste_id(secret.as_bytes());
        self.mime_read(&id, &data, &[".".into()]);
        self.mime_grant = Some(Grant {
            _expiry: cx.spawn(async move |pane, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                let _ = pane.update(cx, |pane, _| pane.mime_grant = None);
            }),
            at: Instant::now(),
            secret,
            data,
        });
    }

    pub(super) fn handle_mime(&mut self, request: &wire::Request, cx: &mut Context<Self>) {
        let id = &request.id;
        let live = self.focused
            && self.window_active
            && self.is_presented()
            && !self.terminal_exited
            && !self.is_tmux_control_mode();
        match &request.action {
            Action::Read { types, password } => {
                let paste_mode = self.terminal.lock().mode().contains(TermMode::MIME_PASTE);
                if live
                    && let Some(pw) = password
                    && let Some(grant) = self.mime_grant.take()
                    && grant.at.elapsed() < Duration::from_secs(10)
                    && pw.as_slice() == grant.secret.as_bytes()
                    && paste_mode
                {
                    self.mime_read(id, &grant.data, types);
                    return;
                }
                let (text, png) = (
                    self.settings.osc52_clipboard_read,
                    self.settings.osc_png_read,
                );
                if !live
                    || password.is_some()
                    || (!text && !png)
                    || types.iter().any(|t| {
                        matches!(t.as_str(), TEXT | "text/plain;charset=utf-8") && !text
                            || (t == PNG && !png)
                    })
                {
                    self.mime_send(wire::packet("read", id, "EPERM").as_bytes());
                    return;
                }
                let data = cx
                    .read_from_clipboard()
                    .map(|item| contents(item, text, png))
                    .unwrap_or_default();
                self.mime_read(id, &data, types);
            }
            Action::Write(data) => {
                let status = if live {
                    self.mime_write(data, cx).err().unwrap_or("DONE")
                } else {
                    "EPERM"
                };
                self.mime_send(wire::packet("write", id, status).as_bytes());
            }
        }
    }

    fn mime_write(
        &self,
        data: &[(String, Bytes)],
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let mut entries = Vec::new();
        for (name, value) in data {
            match name.as_str() {
                TEXT | "text/plain;charset=utf-8" => {
                    if !self.settings.osc52_clipboard {
                        return Err("EPERM");
                    }
                    let text = std::str::from_utf8(value).map_err(|_| "EINVAL")?;
                    entries.extend(ClipboardItem::new_string(text.to_owned()).into_entries());
                }
                PNG => {
                    if !self.settings.osc_png_write {
                        return Err("EPERM");
                    }
                    let mut reader = image::ImageReader::with_format(
                        std::io::Cursor::new(value.as_slice()),
                        image::ImageFormat::Png,
                    );
                    let mut limits = image::Limits::default();
                    limits.max_image_width = Some(8192);
                    limits.max_image_height = Some(8192);
                    limits.max_alloc = Some(wire::LIMIT as u64);
                    reader.limits(limits);
                    reader.decode().map_err(|_| "EINVAL")?;
                    entries.push(gpui::ClipboardEntry::Image(gpui::Image::from_bytes(
                        gpui::ImageFormat::Png,
                        value.to_vec(),
                    )));
                }
                _ => (),
            }
        }
        if entries.is_empty() {
            return Err("EINVAL");
        }
        cx.write_to_clipboard(ClipboardItem { entries });
        Ok(())
    }
}
