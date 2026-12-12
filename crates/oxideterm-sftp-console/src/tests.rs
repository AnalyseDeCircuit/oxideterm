// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_terminal::{InProcessInput, TerminalLifecycle, TerminalSession, TerminalSessionKind};

struct Offline;

impl SftpConsoleHost for Offline {
    fn acquire_session(&self) -> BoxFuture<'_, Result<SftpSession, String>> {
        Box::pin(async { Err("offline".into()) })
    }
    fn invalidate_session(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn transfer_manager(&self) -> Arc<SftpTransferManager> {
        unreachable!()
    }
    fn notify_remote_changed(&self, _: Vec<String>) {
        unreachable!()
    }
    fn connection_label(&self) -> String {
        "test".into()
    }
}

#[tokio::test]
async fn offline_console_drains_local_commands_before_exit() {
    let (mut term, mut handle) =
        TerminalSession::new_in_process(TerminalSessionKind::SftpConsole, "test", 100, 24, 100);
    term.resize_with_cell_size(160, 32, 8, 16).unwrap();
    assert!(matches!(
        handle.recv().await,
        Some(InProcessInput::Resize {
            cols: 160,
            rows: 32
        })
    ));
    term.resize_with_cell_size(160, 32, 9, 17).unwrap();
    term.write_input(b"\x03").unwrap();
    assert!(matches!(handle.recv().await, Some(InProcessInput::Bytes(bytes)) if bytes == b"\x03"));
    let finished = handle.shutdown_token();
    let cwd = std::env::current_dir().unwrap();
    let _controller = spawn_sftp_console(
        handle,
        Arc::new(Offline),
        SftpConsoleConfig {
            local_cwd: Some(cwd.clone()),
            ..Default::default()
        },
        &tokio::runtime::Handle::current(),
    );
    term.write_input(b"lpwd\rexit\r").unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), finished.cancelled())
        .await
        .unwrap();
    term.read_pending();
    assert_eq!(term.lifecycle(), TerminalLifecycle::Exited(Some(0)));
    let screen = term.buffer_text();
    assert!(
        screen.contains("offline") && screen.contains(cwd.to_str().unwrap()),
        "{screen}"
    );
    assert_eq!(term.title().as_deref(), Some("SFTP · test"));
}
