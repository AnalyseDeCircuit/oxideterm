// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::VecDeque, sync::Arc};

use crate::{
    BoxFuture, SftpConsoleHost, SftpConsoleSnapshot,
    completion::{self, Completion},
    editor::{Action, Editor},
    execute::{self, Transfer},
    output::{self, CLEAR, ERASE, Progress, line},
    parser,
};
use anyhow::{Result, ensure};
use oxideterm_sftp::{SftpError, SftpSession, TransferProgress};
use oxideterm_terminal::{InProcessInput, InProcessTerminalHandle};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

enum State {
    Ready,
    Disconnected,
    Connecting,
    Completing,
    Executing,
    Transferring {
        id: String,
        cancel: CancellationToken,
    },
    Closing,
}

enum Done {
    Connected(SftpSession, String),
    Completed(Completion),
    Executed(SftpConsoleSnapshot, String),
    Invalidated,
}

type Work = BoxFuture<'static, Result<Done>>;

struct Actor {
    host: Arc<dyn SftpConsoleHost>,
    session: Option<SftpSession>,
    snapshot: watch::Sender<SftpConsoleSnapshot>,
    state: State,
    work: Option<Work>,
    editor: Editor,
    progress: Progress,
    updates: watch::Sender<Option<TransferProgress>>,
}

impl Actor {
    fn idle(&mut self) {
        self.work = None;
        self.state = if self.session.is_some() {
            State::Ready
        } else {
            State::Disconnected
        };
    }

    fn interrupt(&mut self) {
        if let State::Transferring { id, cancel } = &self.state {
            cancel.cancel();
            self.host.transfer_manager().cancel(id);
        }
        // All foreground futures are polled here, never detached on cancellation.
        self.idle();
    }

    fn connect(&mut self, invalidate: bool, online: bool) {
        self.interrupt();
        self.session = None;
        let host = self.host.clone();
        let path = self.snapshot.borrow().remote_cwd.clone();
        self.state = State::Connecting;
        self.work = Some(Box::pin(async move {
            if invalidate {
                host.invalidate_session().await;
            }
            if !online {
                return Ok(Done::Invalidated);
            }
            let mut s = host.acquire_session().await.map_err(anyhow::Error::msg)?;
            ensure!(!s.is_closed(), "SFTP channel is closed");
            let mut notice = String::new();
            let dir = if path.is_empty() {
                s.home().to_owned()
            } else {
                match execute::remote_directory(&s, &path).await {
                    Ok(dir) => dir,
                    Err(error) => {
                        let home = execute::remote_directory(&s, s.home()).await?;
                        notice = line(&format!("{error}; using {home}"));
                        home
                    }
                }
            };
            s.set_cwd(dir);
            Ok(Done::Connected(s, notice))
        }));
    }

    fn start(&mut self, cmd: parser::Command) {
        let mut cwd = self.snapshot.borrow().clone();
        let s = self.session.as_ref().map(SftpSession::share);
        let host = self.host.clone();
        let transfer = if matches!(cmd.spec.name(), "get" | "put" | "mget" | "mput") {
            let id = uuid::Uuid::new_v4().to_string();
            let cancel = CancellationToken::new();
            self.state = State::Transferring {
                id: id.clone(),
                cancel: cancel.clone(),
            };
            self.progress = Progress::default();
            self.updates.send_replace(None);
            Some(Transfer {
                id,
                cancel,
                progress: self.updates.clone(),
            })
        } else {
            self.state = State::Executing;
            None
        };
        self.work = Some(Box::pin(async move {
            let text = execute::execute(cmd, s.as_ref(), &mut cwd, host, transfer).await?;
            Ok(Done::Executed(cwd, text))
        }));
    }

    fn finish(&mut self, result: Result<Done>) -> String {
        self.idle();
        let mut out = ERASE.to_owned();
        match result {
            Ok(Done::Invalidated) => out.push_str(&line("Disconnected")),
            Ok(Done::Connected(s, notice)) => {
                self.snapshot
                    .send_modify(|cwd| cwd.remote_cwd = s.cwd().to_owned());
                self.session = Some(s);
                self.state = State::Ready;
                out.push_str(&notice);
            }
            Ok(Done::Executed(cwd, text)) => {
                if let Some(s) = &mut self.session {
                    s.set_cwd(cwd.remote_cwd.clone());
                }
                self.snapshot.send_replace(cwd);
                out.push_str(&text);
            }
            Ok(Done::Completed(c)) => {
                self.editor.replace_prefix(c.start, &c.replacement);
                if !c.choices.is_empty() {
                    out.push_str(&line(&c.choices.join("  ")));
                }
            }
            Err(error) => {
                out.push_str(&line(&error.to_string()));
                if let Some(s) = &self.session
                    && (s.is_closed()
                        || matches!(
                            error.downcast_ref::<SftpError>(),
                            Some(SftpError::ChannelError(_))
                        ))
                {
                    self.connect(true, true);
                }
            }
        }
        out
    }

    fn input(&mut self, bytes: &mut VecDeque<u8>, cols: u16) -> String {
        let mut out = String::new();
        while let Some(b) = bytes.pop_front() {
            if matches!(self.state, State::Completing) {
                self.interrupt();
            }
            match self.editor.key(b) {
                Action::None | Action::Edit => {}
                Action::Interrupt => out.push_str("\r\x1b[2K^C\r\n"),
                Action::Exit => {
                    self.state = State::Closing;
                    break;
                }
                Action::Clear => out.push_str(CLEAR),
                Action::Complete => {
                    let prefix = self.editor.prefix().to_owned();
                    let session = self.session.as_ref().map(SftpSession::share);
                    let cwd = self.snapshot.borrow().local_cwd.clone();
                    self.state = State::Completing;
                    self.work = Some(Box::pin(async move {
                        completion::complete(&prefix, session.as_ref(), &cwd)
                            .await
                            .map(Done::Completed)
                    }));
                    break;
                }
                Action::Enter(text) => {
                    out.push_str(ERASE);
                    out.push_str("sftp> ");
                    out.push_str(&line(&text));
                    match parser::parse(&text) {
                        Ok(None) => {}
                        Err(e) => out.push_str(&line(&e)),
                        Ok(Some(cmd)) => match cmd.spec.name() {
                            "exit" => {
                                self.state = State::Closing;
                                break;
                            }
                            "clear" => out.push_str(CLEAR),
                            _ => {
                                self.start(cmd);
                                break;
                            }
                        },
                    }
                }
            }
        }
        if matches!(self.state, State::Completing) {
            out.push_str(&self.draw(cols));
        }
        out
    }

    fn draw(&self, cols: u16) -> String {
        self.editor.draw(cols, self.host.unicode_width_policy())
    }

    async fn drive(
        &mut self,
        handle: &mut InProcessTerminalHandle,
        mut events: watch::Receiver<bool>,
        mut progress: watch::Receiver<Option<TransferProgress>>,
    ) -> std::io::Result<()> {
        let shutdown = handle.shutdown_token();
        let mut bytes = VecDeque::new();
        let mut out = line(&format!("SFTP · {}", self.host.connection_label()));
        self.connect(false, true);
        loop {
            let cols = handle.latest_size().0;
            if self.work.is_none() && !matches!(self.state, State::Closing) {
                out.push_str(&self.draw(cols));
            }
            handle.write_output(out.as_bytes()).await?;
            out.clear();
            if matches!(self.state, State::Closing) {
                return Ok(());
            }
            let editable = self.work.is_none() || matches!(self.state, State::Completing);
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => break,
                change = events.changed() => {
                    if change.is_err() { break; }
                    bytes.clear();
                    self.connect(true, *events.borrow_and_update());
                    out.push_str(ERASE);
                }
                _ = std::future::ready(()), if !editable && bytes.contains(&3) => {
                    bytes.clear();
                    self.interrupt();
                    out = format!("{ERASE}^C\r\n");
                }
                _ = std::future::ready(()), if editable && !bytes.is_empty() => {
                    out = self.input(&mut bytes, cols);
                }
                input = handle.recv() => {
                    match input {
                        None => break,
                        Some(InProcessInput::Resize { cols, .. }) => {
                            if matches!(self.state, State::Transferring { .. }) {
                                out = self.progress.draw(cols);
                            } else if matches!(self.state, State::Completing) {
                                out = self.draw(cols);
                            }
                        }
                        Some(InProcessInput::Bytes(data)) => bytes.extend(data),
                    }
                }
                result = async { self.work.as_mut().unwrap().await }, if self.work.is_some() => {
                    out = self.finish(result);
                }
                Ok(()) = progress.changed(), if matches!(self.state, State::Transferring { .. }) => {
                    if let Some(p) = progress.borrow_and_update().clone()
                        && let Some(bar) = self.progress.update(p, cols) {
                        out = bar;
                    }
                }
            }
        }
        self.interrupt();
        Ok(())
    }
}

pub(crate) async fn run(
    mut handle: InProcessTerminalHandle,
    host: Arc<dyn SftpConsoleHost>,
    snapshot: watch::Sender<SftpConsoleSnapshot>,
    events: watch::Receiver<bool>,
) {
    handle.set_title(format!("SFTP · {}", output::safe(&host.connection_label())));
    let (updates, progress) = watch::channel(None);
    let mut actor = Actor {
        host,
        session: None,
        snapshot,
        state: State::Disconnected,
        work: None,
        editor: Editor::default(),
        progress: Progress::default(),
        updates,
    };
    let result = actor.drive(&mut handle, events, progress).await;
    actor.interrupt();
    handle.mark_exited(result.ok().map(|_| 0));
}
