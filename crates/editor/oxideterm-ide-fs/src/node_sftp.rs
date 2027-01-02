// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::text::{check_size, decode_file};
use oxideterm_ide_core::{MAX_EDITABLE_FILE_SIZE, TextFileFormat};
use std::{future::Future, pin::Pin};

use futures_util::future::join_all;
use oxideterm_backend_classification::{
    BackendErrorClass, classify_io_error_kind, classify_message,
};
use oxideterm_ide_core::{
    AsyncIdeFileSystem, FileKind, FileStat, FileSystemCapabilities, FileTreeEntry, IdeFileCheck,
    IdeFileData, IdeFileError, IdeFileErrorKind, IdeFsFuture, IdeLocation, IdePathStat,
    IdeProjectInfo, SavedFileVersion, WriteMode,
};
use oxideterm_sftp::{FileInfo, FileType, ListFilter, PreviewContent, SftpError, SftpSession};
use oxideterm_ssh::{NodeId, NodeRouter, RouteError, RoutedSftpSession as SharedSftp};

type IdeOperationFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, IdeFileError>> + Send + 'a>>;

#[derive(Clone, Debug)]
pub struct NodeSftpIdeFileSystem {
    router: NodeRouter,
}

impl NodeSftpIdeFileSystem {
    pub fn new(router: NodeRouter) -> Self {
        Self { router }
    }

    pub async fn open_project(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<IdeProjectInfo, IdeFileError> {
        let node_id = NodeId::new(node_id);
        let path = path.into();
        self.with_sftp_retry(&node_id, |sftp| {
            let path = path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                let info = sftp.stat(&path).await.map_err(map_sftp_error)?;
                if info.file_type != FileType::Directory {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::Other,
                        "Path is not a directory",
                    ));
                }

                // Tauri's node_ide_open_project uses stat()'s canonical path so
                // IDE tabs survive cwd, symlink, and Windows OpenSSH separator
                // differences. Keep that as the project root persisted by IDE.
                let canonical_path = info.path.replace('\\', "/");
                let git_path = format!("{}/.git", canonical_path.trim_end_matches('/'));
                let is_git_repo = sftp.stat(&git_path).await.is_ok();
                let git_branch = if is_git_repo {
                    get_git_branch_inner(&sftp, &canonical_path).await.ok()
                } else {
                    None
                };
                let name = canonical_path
                    .rsplit('/')
                    .next()
                    .unwrap_or("project")
                    .to_string();

                Ok(IdeProjectInfo {
                    root_path: canonical_path,
                    name,
                    is_git_repo,
                    git_branch,
                    file_count: 0,
                })
            })
        })
        .await
    }

    pub async fn check_file(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<IdeFileCheck, IdeFileError> {
        let node_id = NodeId::new(node_id);
        let path = path.into();
        self.with_sftp_retry(&node_id, |sftp| {
            let path = path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                let info = sftp.stat(&path).await.map_err(map_sftp_error)?;
                if info.file_type == FileType::Directory {
                    return Ok(IdeFileCheck::NotEditable {
                        reason: "Is a directory".to_string(),
                    });
                }
                if info.size > MAX_EDITABLE_FILE_SIZE {
                    return Ok(IdeFileCheck::TooLarge {
                        size: info.size,
                        limit: MAX_EDITABLE_FILE_SIZE,
                    });
                }

                Ok(IdeFileCheck::Editable {
                    size: info.size,
                    mtime: info.modified.max(0) as u64,
                })
            })
        })
        .await
    }

    pub(crate) async fn read_file_prefix(
        &self,
        node_id: &str,
        path: &str,
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, IdeFileError> {
        let chunk = self
            .read_file_range(node_id, path, 0, crate::text::FILE_PREFIX_BYTES)
            .await?;
        Ok(chunk.bytes)
    }

    pub(crate) async fn read_file_range(
        &self,
        node_id: &str,
        path: &str,
        offset: u64,
        max_bytes: usize,
    ) -> Result<crate::agent::IdeFileRangeChunk, IdeFileError> {
        let node_id = NodeId::new(node_id.to_owned());
        let path = path.to_owned();
        self.with_sftp_retry(&node_id, |sftp| {
            let path = path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                let before = sftp.stat(&path).await.map_err(map_sftp_error)?;
                let (canonical_path, total_size, bytes) = sftp
                    .read_file_range(&before.path, offset, max_bytes)
                    .await
                    .map_err(map_sftp_error)?;
                let after = sftp.stat(&canonical_path).await.map_err(map_sftp_error)?;
                if before.path != canonical_path
                    || after.path != canonical_path
                    || before.size != total_size
                    || after.size != total_size
                    || before.modified != after.modified
                {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::Conflict,
                        "Remote file changed during preview",
                    ));
                }
                let eof =
                    bytes.is_empty() || offset.saturating_add(bytes.len() as u64) >= total_size;
                Ok(crate::agent::IdeFileRangeChunk {
                    bytes,
                    total_size,
                    eof,
                    identity: crate::agent::IdeStreamIdentity {
                        canonical_path,
                        size: total_size,
                        version: Some(after.modified.to_string()),
                    },
                })
            })
        })
        .await
    }

    pub(crate) async fn stat_optional_path(
        &self,
        node_id: &NodeId,
        path: &str,
    ) -> Result<Option<crate::agent::OptionalPathStat>, IdeFileError> {
        let path = path.to_owned();
        self.with_sftp_retry(node_id, |sftp| {
            let path = path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                match sftp.stat(&path).await {
                    Ok(info) => Ok(Some(crate::agent::OptionalPathStat {
                        canonical_path: info.path,
                        is_dir: info.file_type == FileType::Directory,
                        size: Some(info.size),
                        mtime: Some(info.modified.max(0) as u64),
                    })),
                    Err(error) => {
                        let mapped = map_sftp_error(error);
                        if mapped.kind == IdeFileErrorKind::NotFound {
                            Ok(None)
                        } else {
                            Err(mapped)
                        }
                    }
                }
            })
        })
        .await
    }

    pub async fn batch_stat(
        &self,
        node_id: impl Into<String>,
        paths: Vec<String>,
    ) -> Result<Vec<Option<IdePathStat>>, IdeFileError> {
        let node_id = NodeId::new(node_id);
        self.with_sftp_retry(&node_id, |sftp| {
            let paths = paths.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                let stats = join_all(paths.iter().map(|path| sftp.stat(path))).await;
                Ok(stats
                    .into_iter()
                    .map(|stat| {
                        stat.ok().map(|info| IdePathStat {
                            size: info.size,
                            mtime: info.modified.max(0) as u64,
                            is_dir: info.file_type == FileType::Directory,
                        })
                    })
                    .collect())
            })
        })
        .await
    }

    pub async fn delete_item(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        recursive: bool,
    ) -> Result<(), IdeFileError> {
        let node_id = NodeId::new(node_id);
        let path = path.into();
        self.with_sftp_retry(&node_id, |sftp| {
            let path = path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                if recursive {
                    sftp.delete_recursive(&path).await.map(|_| ())
                } else {
                    sftp.delete(&path).await
                }
                .map_err(map_sftp_error)
            })
        })
        .await
    }

    pub async fn create_file(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<SavedFileVersion, IdeFileError> {
        let location = IdeLocation::remote(node_id.into(), path.into());
        self.write_file(
            &location,
            &"".into(),
            &TextFileFormat::default(),
            None,
            WriteMode::CreateNew,
        )
        .await
    }

    pub async fn create_folder(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = NodeId::new(node_id);
        let path = path.into();
        self.with_sftp_retry(&node_id, |sftp| {
            let path = path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                sftp.mkdir(&path).await.map_err(map_sftp_error)
            })
        })
        .await
    }

    pub async fn rename_item(
        &self,
        node_id: impl Into<String>,
        old_path: impl Into<String>,
        new_path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = NodeId::new(node_id);
        let old_path = old_path.into();
        let new_path = new_path.into();
        self.with_sftp_retry(&node_id, |sftp| {
            let old_path = old_path.clone();
            let new_path = new_path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                if sftp.stat(&new_path).await.is_ok() {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::Conflict,
                        "ide.error.alreadyExists",
                    ));
                }
                sftp.rename(&old_path, &new_path)
                    .await
                    .map_err(map_sftp_error)
            })
        })
        .await
    }

    pub async fn copy_item(
        &self,
        node_id: impl Into<String>,
        source_path: impl Into<String>,
        target_path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = NodeId::new(node_id);
        let source_path = source_path.into();
        let target_path = target_path.into();
        self.with_sftp_retry(&node_id, |sftp| {
            let source_path = source_path.clone();
            let target_path = target_path.clone();
            Box::pin(async move {
                let sftp = sftp.lock().await;
                copy_sftp_item_recursive(&sftp, &source_path, &target_path).await
            })
        })
        .await
    }

    async fn with_sftp_retry<T, F>(&self, node_id: &NodeId, operation: F) -> Result<T, IdeFileError>
    where
        F: for<'a> Fn(&'a SharedSftp) -> IdeOperationFuture<'a, T>,
    {
        let sftp = self.acquire_sftp(node_id).await?;
        match operation(&sftp).await {
            Ok(value) => Ok(value),
            Err(error) if error.kind == IdeFileErrorKind::Disconnected => {
                // This is the IDE equivalent of Tauri's sftp_with_retry! macro:
                // the shared SFTP owner belongs to NodeRouter, and stale channel
                // failures are silently rebuilt once before the UI sees an error.
                let sftp = self.rebuild_sftp(node_id).await?;
                operation(&sftp).await
            }
            Err(error) => Err(error),
        }
    }

    async fn acquire_sftp(&self, node_id: &NodeId) -> Result<SharedSftp, IdeFileError> {
        check_node_ide_policy(&self.router, node_id).map_err(map_route_error)?;
        self.router
            .acquire_sftp(node_id)
            .await
            .map_err(map_route_error)
    }

    async fn rebuild_sftp(&self, node_id: &NodeId) -> Result<SharedSftp, IdeFileError> {
        check_node_ide_policy(&self.router, node_id).map_err(map_route_error)?;
        self.router
            .invalidate_and_reacquire_sftp(node_id)
            .await
            .map_err(map_route_error)
    }

    async fn write_file_once(
        &self,
        sftp: &SharedSftp,
        path: &str,
        bytes: &[u8],
        expected_version: Option<&SavedFileVersion>,
        mode: WriteMode,
    ) -> Result<SavedFileVersion, IdeFileError> {
        let sftp = sftp.lock().await;
        if mode == WriteMode::CreateNew && sftp.stat(path).await.is_ok() {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Conflict,
                "File already exists",
            ));
        }
        if let Some(expected) = expected_version.filter(|version| version.etag.is_none())
            && let Ok(current_info) = sftp.stat(path).await
        {
            let current = version_from_remote(&current_info);
            if remote_versions_conflict(expected, &current) {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Conflict,
                    "Remote file changed",
                ));
            }
        }

        let written = sftp
            .write_content_checked(
                path,
                bytes,
                expected_version.and_then(|version| version.etag.as_deref()),
            )
            .await
            .map_err(map_sftp_error)?;
        let info = sftp.stat(path).await.map_err(map_sftp_error)?;
        let mut version = version_from_remote(&info);
        version.etag = Some(written.version);
        Ok(version)
    }
}

impl AsyncIdeFileSystem for NodeSftpIdeFileSystem {
    fn capabilities(&self) -> FileSystemCapabilities {
        FileSystemCapabilities {
            atomic_write: false,
            directory_listing: true,
            conflict_detection: true,
        }
    }

    fn read_file<'a>(
        &'a self,
        location: &'a IdeLocation,
        encoding: Option<&'a str>,
    ) -> IdeFsFuture<'a, IdeFileData> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;
            let encoding = encoding.map(str::to_owned);
            self.with_sftp_retry(&node_id, |sftp| {
                let path = path.clone();
                let encoding = encoding.clone();
                Box::pin(async move {
                    let sftp = sftp.lock().await;
                    let info = sftp.stat(&path).await.map_err(map_sftp_error)?;
                    check_size(info.size)?;
                    let (_, _, prefix) = sftp
                        .read_file_range(&path, 0, crate::text::FILE_PREFIX_BYTES)
                        .await
                        .map_err(map_sftp_error)?;
                    let prefix = zeroize::Zeroizing::new(prefix);
                    crate::text::check_text_prefix(&prefix, encoding.as_deref())?;
                    let (_, size, bytes) = sftp
                        .read_file_range(&path, 0, (MAX_EDITABLE_FILE_SIZE + 1) as usize)
                        .await
                        .map_err(map_sftp_error)?;
                    check_size(size)?;
                    let mut version = version_from_remote(&info);
                    version.etag = Some(oxideterm_sftp::content_version(&bytes));
                    decode_file(&bytes, encoding.as_deref(), version)
                })
            })
            .await
        })
    }

    fn stat<'a>(&'a self, location: &'a IdeLocation) -> IdeFsFuture<'a, FileStat> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;
            self.with_sftp_retry(&node_id, |sftp| {
                let path = path.clone();
                Box::pin(async move {
                    let sftp = sftp.lock().await;
                    let info = sftp.stat(&path).await.map_err(map_sftp_error)?;
                    Ok(FileStat {
                        version: version_from_remote(&info),
                        is_read_only: is_read_only(&info),
                    })
                })
            })
            .await
        })
    }

    fn list_dir<'a>(&'a self, location: &'a IdeLocation) -> IdeFsFuture<'a, Vec<FileTreeEntry>> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;
            self.with_sftp_retry(&node_id, |sftp| {
                let node_id = node_id.clone();
                let path = path.clone();
                Box::pin(async move {
                    let sftp = sftp.lock().await;
                    let entries = sftp
                        .list_dir_unsorted(&path)
                        .await
                        .map_err(map_sftp_error)?;
                    drop(sftp);
                    Ok(entries
                        .into_iter()
                        .map(|entry| file_tree_entry(&node_id, entry))
                        .collect())
                })
            })
            .await
        })
    }

    fn write_file<'a>(
        &'a self,
        location: &'a IdeLocation,
        text: &'a oxideterm_ide_core::SharedText,
        format: &'a TextFileFormat,
        expected_version: Option<&'a SavedFileVersion>,
        mode: WriteMode,
    ) -> IdeFsFuture<'a, SavedFileVersion> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;
            let bytes = crate::text::encode_chunks(text.chunks(), format)?;
            let sftp = self.acquire_sftp(&node_id).await?;
            match self
                .write_file_once(&sftp, &path, &bytes, expected_version, mode)
                .await
            {
                Ok(version) => Ok(version),
                Err(error) if error.kind == IdeFileErrorKind::Disconnected => {
                    let sftp = self.rebuild_sftp(&node_id).await?;
                    self.write_file_once(&sftp, &path, &bytes, expected_version, mode)
                        .await
                }
                Err(error) => Err(error),
            }
        })
    }
}

async fn copy_sftp_item_recursive(
    sftp: &SftpSession,
    source_path: &str,
    target_path: &str,
) -> Result<(), IdeFileError> {
    let mut pending = vec![(source_path.to_string(), target_path.to_string())];
    while let Some((source_path, target_path)) = pending.pop() {
        if sftp.stat(&target_path).await.is_ok() {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Conflict,
                "ide.error.alreadyExists",
            ));
        }
        let source_info = sftp.stat(&source_path).await.map_err(map_sftp_error)?;
        match source_info.file_type {
            FileType::Directory => {
                if remote_path_is_self_or_child(&target_path, &source_info.path) {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::Conflict,
                        "Cannot copy a directory into itself",
                    ));
                }
                sftp.mkdir(&target_path).await.map_err(map_sftp_error)?;
                let entries = sftp
                    .list_dir(
                        &source_info.path,
                        Some(ListFilter {
                            show_hidden: true,
                            pattern: None,
                            sort: oxideterm_sftp::SortOrder::Name,
                        }),
                    )
                    .await
                    .map_err(map_sftp_error)?;
                for entry in entries.into_iter().rev() {
                    let child_target = join_remote_path_for_ide(
                        &target_path,
                        entry.path.rsplit('/').next().unwrap_or(&entry.name),
                    );
                    pending.push((entry.path, child_target));
                }
            }
            FileType::File | FileType::Symlink => {
                let bytes = sftp
                    .read_file_bytes(&source_info.path)
                    .await
                    .map_err(map_sftp_error)?;
                sftp.write_content(&target_path, &bytes)
                    .await
                    .map_err(map_sftp_error)?;
            }
            FileType::Unknown => {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    "Unsupported file type",
                ));
            }
        }
    }
    Ok(())
}

fn join_remote_path_for_ide(parent: &str, child: &str) -> String {
    if parent == "/" {
        format!("/{child}")
    } else {
        format!("{}/{child}", parent.trim_end_matches('/'))
    }
}

fn remote_path_is_self_or_child(path: &str, ancestor: &str) -> bool {
    let path = path.trim_end_matches('/');
    let ancestor = ancestor.trim_end_matches('/');
    path == ancestor || path.starts_with(&format!("{ancestor}/"))
}

fn remote_location(location: &IdeLocation) -> Result<(NodeId, String), IdeFileError> {
    match location {
        IdeLocation::Remote { node_id, path } => Ok((NodeId::new(node_id.clone()), path.clone())),
        IdeLocation::Local { .. } => Err(IdeFileError::new(
            IdeFileErrorKind::Unsupported,
            "Node SFTP IDE filesystem cannot read local locations",
        )),
    }
}

async fn get_git_branch_inner(
    sftp: &SftpSession,
    project_path: &str,
) -> Result<String, IdeFileError> {
    let head_path = format!("{}/.git/HEAD", project_path);
    let preview = sftp.preview(&head_path).await.map_err(map_sftp_error)?;
    let PreviewContent::Text { data, .. } = preview else {
        return Err(IdeFileError::new(
            IdeFileErrorKind::Unsupported,
            "HEAD is not a text file",
        ));
    };
    if let Some(branch) = data.strip_prefix("ref: refs/heads/") {
        Ok(branch.trim().to_string())
    } else {
        Ok(data.chars().take(7).collect())
    }
}

fn file_tree_entry(node_id: &NodeId, entry: FileInfo) -> FileTreeEntry {
    let version = version_from_remote(&entry);
    FileTreeEntry {
        location: IdeLocation::remote(node_id.0.clone(), entry.path),
        is_symlink: entry.is_symlink,
        kind: match entry.file_type {
            FileType::File => FileKind::File,
            FileType::Directory => FileKind::Directory,
            FileType::Symlink => FileKind::Symlink,
            FileType::Unknown => FileKind::Other,
        },
        name: entry.name,
        version,
    }
}

fn version_from_remote(info: &FileInfo) -> SavedFileVersion {
    SavedFileVersion {
        size_bytes: Some(info.size),
        modified_millis: (info.modified > 0).then_some(info.modified * 1000),
        etag: None,
    }
}

fn is_read_only(info: &FileInfo) -> bool {
    u32::from_str_radix(&info.permissions, 8)
        .map(|mode| mode & 0o200 == 0)
        .unwrap_or(false)
}

fn remote_versions_conflict(expected: &SavedFileVersion, current: &SavedFileVersion) -> bool {
    // Tauri RemoteFileEditor compares the saved server mtime before writing.
    // Size is carried in snapshots, but mtime is the observable conflict gate.
    expected.modified_millis.is_some()
        && current.modified_millis.is_some()
        && expected.modified_millis != current.modified_millis
}

pub(crate) fn check_node_ide_policy(
    router: &NodeRouter,
    node_id: &NodeId,
) -> Result<(), RouteError> {
    if router
        .available_node_ssh_tools(node_id)
        .is_some_and(|tools| !tools.ide)
    {
        return Err(RouteError::CapabilityUnavailable(
            "Remote IDE is disabled for this SSH node".into(),
        ));
    }
    Ok(())
}

pub(crate) fn map_route_error(error: RouteError) -> IdeFileError {
    let message = error.to_string();
    let kind = match error {
        RouteError::ConnectionTimeout(_) => IdeFileErrorKind::Timeout,
        RouteError::NotConnected(_) | RouteError::ParentNotConnected(_) => {
            IdeFileErrorKind::Disconnected
        }
        RouteError::CapabilityUnavailable(_)
            if matches!(
                classify_message(&message),
                BackendErrorClass::Disconnected | BackendErrorClass::Timeout
            ) =>
        {
            IdeFileErrorKind::Disconnected
        }
        RouteError::CapabilityUnavailable(_) => IdeFileErrorKind::Unsupported,
        RouteError::NodeNotFound(_) => IdeFileErrorKind::NotFound,
        RouteError::ConnectionError(_)
            if matches!(
                classify_message(&message),
                BackendErrorClass::Disconnected | BackendErrorClass::Timeout
            ) =>
        {
            IdeFileErrorKind::Disconnected
        }
        RouteError::ConnectionError(_) | RouteError::MaxDepthExceeded(_) => IdeFileErrorKind::Other,
    };
    IdeFileError::new(kind, message)
}

pub(crate) fn map_sftp_error(error: SftpError) -> IdeFileError {
    let recoverable = error.is_channel_recoverable();
    let message = error.to_string();
    let kind = match &error {
        SftpError::Conflict(_) => IdeFileErrorKind::Conflict,
        SftpError::PermissionDenied(_) => IdeFileErrorKind::PermissionDenied,
        SftpError::FileNotFound(_) | SftpError::DirectoryNotFound(_) => IdeFileErrorKind::NotFound,
        SftpError::IoError(io_error) => ide_kind_from_backend_class(
            classify_io_error_kind(io_error.kind()).unwrap_or_else(|| classify_message(&message)),
        ),
        SftpError::ChannelError(_)
        | SftpError::ChannelOpenRejected(_)
        | SftpError::ProtocolError(_)
        | SftpError::SubsystemNotAvailable(_)
            if matches!(
                classify_message(&message),
                BackendErrorClass::Disconnected | BackendErrorClass::Timeout
            ) || recoverable =>
        {
            IdeFileErrorKind::Disconnected
        }
        SftpError::SubsystemNotAvailable(_) => IdeFileErrorKind::Unsupported,
        SftpError::InvalidPath(_) => IdeFileErrorKind::NotFound,
        SftpError::TransferCancelled => IdeFileErrorKind::Cancelled,
        SftpError::TransferShutdown => IdeFileErrorKind::Disconnected,
        SftpError::TransferInterrupted(_) => IdeFileErrorKind::Disconnected,
        SftpError::NotInitialized(_) => IdeFileErrorKind::Disconnected,
        SftpError::TransferError(_) | SftpError::WriteError(_) | SftpError::StorageError(_) => {
            if matches!(
                classify_message(&message),
                BackendErrorClass::Disconnected | BackendErrorClass::Timeout
            ) {
                IdeFileErrorKind::Disconnected
            } else {
                IdeFileErrorKind::Other
            }
        }
        SftpError::ChannelError(_)
        | SftpError::ChannelOpenRejected(_)
        | SftpError::ProtocolError(_) => IdeFileErrorKind::Other,
    };
    IdeFileError::new(kind, message)
}

fn ide_kind_from_backend_class(classification: BackendErrorClass) -> IdeFileErrorKind {
    match classification {
        BackendErrorClass::Conflict => IdeFileErrorKind::Conflict,
        BackendErrorClass::Cancelled | BackendErrorClass::Disconnected => {
            IdeFileErrorKind::Disconnected
        }
        BackendErrorClass::NotFound => IdeFileErrorKind::NotFound,
        BackendErrorClass::PermissionDenied | BackendErrorClass::Auth => {
            IdeFileErrorKind::PermissionDenied
        }
        BackendErrorClass::Timeout => IdeFileErrorKind::Timeout,
        BackendErrorClass::Unsupported | BackendErrorClass::HostKey => {
            IdeFileErrorKind::Unsupported
        }
        BackendErrorClass::PortInUse | BackendErrorClass::Other => IdeFileErrorKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_unavailable_sftp_routes_to_disconnected() {
        let error = map_sftp_error(SftpError::ChannelError("channel closed".into()));
        assert_eq!(error.kind, IdeFileErrorKind::Disconnected);

        let error = map_route_error(RouteError::CapabilityUnavailable(
            "Session not found: node-1".to_string(),
        ));
        assert_eq!(error.kind, IdeFileErrorKind::Disconnected);

        let error = map_route_error(RouteError::CapabilityUnavailable(
            "SFTP session not initialized for: node-1".to_string(),
        ));
        assert_eq!(error.kind, IdeFileErrorKind::Disconnected);
    }
}
