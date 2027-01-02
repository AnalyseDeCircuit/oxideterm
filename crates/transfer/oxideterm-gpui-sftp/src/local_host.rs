// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::SftpFileOperation;
use oxideterm_gpui_file_manager::filesystem::FileIo;
use oxideterm_local_files::LocalDrive;
use oxideterm_sftp::SftpFileEntry;
use std::{io, path::Path};

/// Local paths belong to the host. Remote paths and transfers use the workspace's
/// existing request/result boundary, including when both panes show remote files.
pub trait SftpLocalHost {
    fn home(&self) -> String;
    fn download_dir(&self) -> String;
    fn drives(&self, cx: &gpui::App) -> FileIo<Result<Vec<LocalDrive>, String>>;
    fn list(&self, path: &str, cx: &gpui::App) -> FileIo<Result<Vec<SftpFileEntry>, String>>;
    fn mutate(
        &self,
        directory: &str,
        operation: SftpFileOperation,
        cx: &gpui::App,
    ) -> FileIo<io::Result<()>>;
    fn read_text(&self, path: &str, cx: &gpui::App) -> FileIo<io::Result<String>>;
    fn font_bytes(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn preview_font(
        &self,
        source: oxideterm_preview::PreviewAssetOwner,
        _cx: &gpui::App,
    ) -> FileIo<io::Result<Vec<u8>>> {
        FileIo::Ready(self.font_bytes(source.path()))
    }
    fn image(&self, path: &str) -> gpui::ImageSource;
}

#[cfg(not(target_family = "wasm"))]
pub(crate) struct DesktopLocalHost;

#[cfg(not(target_family = "wasm"))]
impl SftpLocalHost for DesktopLocalHost {
    fn home(&self) -> String {
        crate::home_path()
    }

    fn download_dir(&self) -> String {
        crate::default_download_path()
    }

    fn drives(&self, cx: &gpui::App) -> FileIo<Result<Vec<LocalDrive>, String>> {
        FileIo::probe(cx, || Ok(oxideterm_local_files::local_drives()))
    }

    fn list(&self, path: &str, cx: &gpui::App) -> FileIo<Result<Vec<SftpFileEntry>, String>> {
        let path = path.to_owned();
        FileIo::probe(cx, move || crate::list_local_files(&path))
    }

    fn mutate(
        &self,
        directory: &str,
        operation: SftpFileOperation,
        cx: &gpui::App,
    ) -> FileIo<io::Result<()>> {
        let directory = directory.to_owned();
        let context =
            oxideterm_local_files::local_file_audit_context(oxideterm_audit::AuditSource::User);
        // A submitted filesystem mutation must finish even if its view closes.
        let (tx, rx) = tokio::sync::oneshot::channel();
        cx.background_executor()
            .spawn(async move {
                let _ = tx.send(operation.apply_local(&directory, context));
            })
            .detach();
        FileIo::Pending(Box::pin(async move { rx.await.map_err(io::Error::other)? }))
    }

    fn read_text(&self, path: &str, cx: &gpui::App) -> FileIo<io::Result<String>> {
        let path = path.to_owned();
        FileIo::Pending(Box::pin(
            cx.background_executor()
                .spawn(async move { std::fs::read_to_string(path) }),
        ))
    }

    fn font_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn preview_font(
        &self,
        source: oxideterm_preview::PreviewAssetOwner,
        cx: &gpui::App,
    ) -> FileIo<io::Result<Vec<u8>>> {
        FileIo::Pending(Box::pin(cx.background_executor().spawn(async move {
            let raw = std::fs::read(source.path())?;
            // Unpack WOFF containers off the UI thread before delivering to FontSpecimen.
            oxideterm_preview::normalize_preview_font_bytes(raw).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "fileManager.fontLoadError")
            })
        })))
    }
    fn image(&self, path: &str) -> gpui::ImageSource {
        Path::new(path).into()
    }
}

pub(crate) struct BrowseAudit {
    #[cfg(not(target_family = "wasm"))]
    context: Option<oxideterm_audit::AuditContext>,
}

impl BrowseAudit {
    // Capture the caller before a folder picker yields; audit only the selected path.
    pub(crate) fn capture() -> Self {
        Self {
            #[cfg(not(target_family = "wasm"))]
            context: oxideterm_local_files::local_file_audit_context(
                oxideterm_audit::AuditSource::User,
            ),
        }
    }

    pub(crate) fn begin(
        self,
        path: &str,
    ) -> impl FnOnce(&Result<Vec<SftpFileEntry>, String>) + use<> {
        #[cfg(not(target_family = "wasm"))]
        let audit = oxideterm_audit::AuditOperation::in_context(
            self.context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            "file_browse",
            Some(path),
        );
        #[cfg(target_family = "wasm")]
        let _ = path;
        move |_result| {
            #[cfg(not(target_family = "wasm"))]
            audit.result(_result);
        }
    }
}
