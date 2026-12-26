// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Interactive SFTP over a host-owned connection. No local or remote shell.

mod command;
mod completion;
mod editor;
mod engine;
mod execute;
mod glob;
mod output;
mod parser;
#[cfg(test)]
mod tests;

pub use futures_util::future::BoxFuture;
use oxideterm_sftp::{SftpSession, SftpTransferManager};
use oxideterm_terminal::{InProcessTerminalHandle, UnicodeWidthPolicy};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

const MAX_INPUT_BYTES: usize = 256 * 1024;

pub struct ConsoleSession {
    pub session: SftpSession,
    /// Only poll on a confirmed channel failure, never on a route change.
    pub invalidate: BoxFuture<'static, ()>,
}

pub trait SftpConsoleHost: Send + Sync + 'static {
    /// Return a fresh subsystem or share() with independent working directory.
    fn acquire_session(&self) -> BoxFuture<'_, Result<ConsoleSession, String>>;
    fn transfer_manager(&self) -> Arc<SftpTransferManager>;
    fn notify_remote_changed(&self, paths: Vec<String>);
    fn connection_label(&self) -> String;
    fn unicode_width_policy(&self) -> UnicodeWidthPolicy {
        UnicodeWidthPolicy::Codepoint
    }
}

#[derive(Clone, Debug, Default)]
pub struct SftpConsoleConfig {
    pub remote_cwd: Option<String>,
    pub local_cwd: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SftpConsoleSnapshot {
    pub remote_cwd: String,
    pub local_cwd: PathBuf,
}

/// Retain this controller for the pane lifetime. Dropping it stops the actor.
pub struct SftpConsoleController {
    cwd: watch::Receiver<SftpConsoleSnapshot>,
    connection: watch::Sender<bool>,
    shutdown: CancellationToken,
}

impl SftpConsoleController {
    pub fn current_cwd(&self) -> SftpConsoleSnapshot {
        self.cwd.borrow().clone()
    }
    pub fn connection_state_changed(&self, connected: bool) {
        self.connection
            .send_if_modified(|previous| std::mem::replace(previous, connected) != connected);
    }
    pub fn shutdown(&self) {
        self.shutdown.cancel();
    }
}

impl Drop for SftpConsoleController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn spawn_sftp_console(
    handle: InProcessTerminalHandle,
    host: Arc<dyn SftpConsoleHost>,
    config: SftpConsoleConfig,
    tokio_handle: &tokio::runtime::Handle,
) -> SftpConsoleController {
    let initial = SftpConsoleSnapshot {
        remote_cwd: config.remote_cwd.unwrap_or_default(),
        local_cwd: config
            .local_cwd
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| PathBuf::from(".")),
    };
    let (snapshot, cwd) = watch::channel(initial);
    let (connection, events) = watch::channel(true);
    let shutdown = handle.shutdown_token();
    tokio_handle.spawn(engine::run(handle, host, snapshot, events));
    SftpConsoleController {
        cwd,
        connection,
        shutdown,
    }
}
