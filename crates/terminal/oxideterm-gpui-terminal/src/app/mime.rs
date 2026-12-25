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

pub(super) struct Sender {
    _task: gpui::Task<()>,
    _cancel: tokio_util::sync::DropGuard,
}

struct Writer {
    terminal: std::sync::Weak<Mutex<TerminalSession>>,
    cancel: tokio_util::sync::CancellationToken,
    executor: gpui::BackgroundExecutor,
}
impl Writer {
    async fn send(&self, packet: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if self.cancel.is_cancelled() {
                return false;
            }
            let receipt = {
                let Some(terminal) = self.terminal.upgrade() else {
                    return false;
                };
                let mut session = terminal.lock();
                if self.cancel.is_cancelled() || session.shell_channel_owned() {
                    return false;
                }
                session.queue_device_reply(packet.as_bytes(), self.cancel.clone())
            };
            match receipt {
                Ok(ack) => {
                    let timeout = self.executor.timer(Duration::from_secs(30));
                    return matches!(
                        futures::future::select(ack, Box::pin(timeout)).await,
                        futures::future::Either::Left((Ok(true), _))
                    );
                }
                Err(_) if Instant::now() < deadline => {
                    // Only retry when no packet was admitted. Never replay a partial write.
                    self.executor.timer(Duration::from_millis(8)).await;
                }
                Err(_) => return false,
            }
        }
    }

    async fn respond(&self, id: &str, reply: Reply) -> bool {
        let Reply::Read(data) = reply else {
            let Reply::Status(kind, status) = reply else {
                unreachable!()
            };
            return self.send(&wire::packet(kind, id, status)).await;
        };
        if !self.send(&wire::packet("read", id, "OK")).await {
            return false;
        }
        for (mime, bytes) in data {
            let mut chunks = bytes.chunks(wire::CHUNK);
            loop {
                let bytes = chunks.next().unwrap_or_default();
                let packet = wire::data_packet(id, &mime, bytes);
                if !self.send(&packet).await {
                    return false;
                }
                if chunks.len() == 0 {
                    break;
                }
            }
        }
        self.send(&wire::packet("read", id, "DONE")).await
    }
}

enum Reply {
    Status(&'static str, &'static str),
    Read(Vec<(String, Bytes)>),
}

impl TerminalPane {
    fn reply_mime(
        &mut self,
        request: Option<Arc<wire::Request>>,
        id: Zeroizing<String>,
        reply: Reply,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal_accepts_input()
            || self.modem_transfer_active()
            || self.is_tmux_control_mode()
        {
            return;
        }
        let cancel = self.terminal.lock().backend_lifetime().child_token();
        let writer = Writer {
            terminal: Arc::downgrade(&self.terminal),
            cancel: cancel.clone(),
            executor: cx.background_executor().clone(),
        };
        let previous = self.mime_sender.take();
        self.mime_sender = Some(Sender {
            _cancel: cancel.clone().drop_guard(),
            _task: cx.background_executor().spawn(async move {
                if let Some(prev) = previous {
                    prev._task.await;
                }
                if !writer.respond(&id, reply).await && !cancel.is_cancelled() {
                    cancel.cancel();
                    tracing::warn!("Terminal clipboard reply interrupted");
                }
                // The engine's per-stream weak lease bounds outstanding requests.
                drop(request);
            }),
        });
    }

    fn mime_read(
        &mut self,
        request: Arc<wire::Request>,
        data: Vec<(&'static str, Bytes)>,
        requested: &[String],
        cx: &mut Context<Self>,
    ) {
        let id = Zeroizing::new(request.id.clone());
        let entries = if requested == ["."] {
            let list = data.iter().map(|v| v.0).collect::<Vec<_>>().join(" ");
            vec![(".".into(), Bytes::new(list.into_bytes()))]
        } else {
            data.into_iter()
                .filter_map(|(mime, bytes)| {
                    let name = requested.iter().find(|s| {
                        *s == mime || (mime == TEXT && s.as_str() == "text/plain;charset=utf-8")
                    })?;
                    Some((name.clone(), bytes))
                })
                .collect()
        };
        self.reply_mime(Some(request), id, Reply::Read(entries), cx);
    }

    pub(super) fn offer_paste(&mut self, item: gpui::ClipboardItem, cx: &mut Context<Self>) {
        self.mime_grant = None;
        let data = contents(item, true, self.settings.osc_png_read);
        // The protocol base64-encodes a UTF-8 password, not arbitrary random bytes.
        let secret = Zeroizing::new(format!("{:032x}", rand10::random::<u128>()));
        let id = wire::paste_id(secret.as_bytes());
        let list = data.iter().map(|v| v.0).collect::<Vec<_>>().join(" ");
        self.reply_mime(
            None,
            id,
            Reply::Read(vec![(".".into(), Bytes::new(list.into_bytes()))]),
            cx,
        );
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

    pub(super) fn handle_mime(&mut self, request: Arc<wire::Request>, cx: &mut Context<Self>) {
        let id = Zeroizing::new(request.id.clone());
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
                    self.mime_read(request.clone(), grant.data, types, cx);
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
                    self.reply_mime(Some(request), id, Reply::Status("read", "EPERM"), cx);
                    return;
                }
                let data = cx
                    .read_from_clipboard()
                    .map(|item| contents(item, text, png))
                    .unwrap_or_default();
                self.mime_read(request.clone(), data, types, cx);
            }
            Action::Write(data) => {
                let status = if live {
                    self.mime_write(data, cx).err().unwrap_or("DONE")
                } else {
                    "EPERM"
                };
                self.reply_mime(Some(request), id, Reply::Status("write", status), cx);
            }
        }
    }

    fn mime_write(
        &self,
        data: &[(String, Bytes)],
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        // X11/Wayland only export text. AppKit's multi-entry path also drops images.
        let has_png = data.iter().any(|(name, _)| name == PNG);
        if has_png
            && (!cfg!(any(target_os = "macos", target_os = "windows"))
                || (data.len() != 1 && !cfg!(target_os = "windows")))
        {
            return Err("ENOSYS");
        }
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
                _ => return Err("ENOSYS"),
            }
        }
        if entries.is_empty() {
            return Err("EINVAL");
        }
        cx.write_to_clipboard(ClipboardItem { entries });
        // GPUI returns no native write result. Check the offered representations
        // before acknowledging, without feeding clipboard data back to the peer.
        let actual = cx
            .read_from_clipboard()
            .map(|item| contents(item, true, has_png))
            .ok_or("EIO")?;
        if !data.iter().all(|(name, value)| {
            actual.iter().any(|(mime, read)| {
                *mime == if name == PNG { PNG } else { TEXT } && read.as_slice() == value.as_slice()
            })
        }) {
            return Err("EIO");
        }
        Ok(())
    }
}
