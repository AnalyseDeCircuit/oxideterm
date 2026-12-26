// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{path::Path, sync::Arc};

use crate::{
    SftpConsoleHost, SftpConsoleSnapshot,
    command::COMMANDS,
    glob,
    output::{line, size},
    parser::Command,
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, stream};
use oxideterm_sftp::{
    FileInfo, FileType, PureSftpTransfer, SftpError, SftpSession, TransferDirection,
    TransferProgress, join_remote_path, local_download_name, remote_parent_path,
    validate_remote_entry_name,
};
use oxideterm_terminal::InProcessOutput;
use tokio::fs;
use tokio_util::sync::CancellationToken;

pub(crate) async fn remote_directory(session: &SftpSession, path: &str) -> Result<String> {
    let info = session.stat(path).await?;
    ensure!(
        info.file_type == FileType::Directory,
        "Not a directory: {path}"
    );
    Ok(info.path)
}

fn remote_line(info: &FileInfo, long: bool, human: bool) -> String {
    if !long {
        return line(&info.name);
    }
    let kind = if info.is_symlink {
        'l'
    } else if info.file_type == FileType::Directory {
        'd'
    } else {
        '-'
    };
    let link = info
        .symlink_target
        .as_ref()
        .map(|s| format!(" -> {s}"))
        .unwrap_or_default();
    line(&format!(
        "{kind}{} {:>5} {:>5} {:>10} {} {}{link}",
        if info.permissions.is_empty() {
            "----"
        } else {
            &info.permissions
        },
        info.owner.as_deref().unwrap_or("-"),
        info.group.as_deref().unwrap_or("-"),
        size(info.size, human),
        info.modified,
        info.name
    ))
}

async fn local_line(path: &Path, long: bool, human: bool) -> Result<String> {
    let name = path
        .file_name()
        .context("Missing local name")?
        .to_string_lossy();
    if !long {
        return Ok(line(&name));
    }
    let meta = fs::symlink_metadata(path).await?;
    let kind = if meta.is_symlink() {
        'l'
    } else if meta.is_dir() {
        'd'
    } else {
        '-'
    };
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        format!("{:03o}", meta.permissions().mode() & 0o777)
    };
    #[cfg(not(unix))]
    let mode = if meta.permissions().readonly() {
        "r--"
    } else {
        "rw-"
    };
    Ok(line(&format!(
        "{kind}{mode} {:>10} {name}",
        size(meta.len(), human)
    )))
}

struct ListingOutput {
    writer: InProcessOutput,
    chunk: String,
}

impl ListingOutput {
    async fn push(&mut self, mut text: &str) -> Result<()> {
        const CHUNK: usize = 16 * 1024;
        while text.len() >= CHUNK - self.chunk.len() {
            let split = text.floor_char_boundary(CHUNK - self.chunk.len());
            self.chunk.push_str(&text[..split]);
            text = &text[split..];
            self.writer
                .send(std::mem::take(&mut self.chunk).into_bytes())
                .await?;
            tokio::task::yield_now().await;
        }
        self.chunk.push_str(text);
        Ok(())
    }
}

async fn list(
    session: Option<&SftpSession>,
    cwd: &Path,
    path: &str,
    flags: &str,
    writer: InProcessOutput,
) -> Result<String> {
    let all = flags.contains('a');
    let long = flags.contains('l');
    let human = flags.contains('h');
    let mut out = ListingOutput {
        writer,
        chunk: String::new(),
    };
    let items = glob::expand(session, cwd, &[path.to_owned()]).await?;
    if let Some(s) = session
        && glob::magic(path)
    {
        if long {
            let mut infos = stream::iter(
                items
                    .into_iter()
                    .map(|item| async move { s.symlink_stat(&item).await }),
            )
            .buffered(8);
            while let Some(info) = infos.next().await {
                out.push(&remote_line(&info?, true, human)).await?;
            }
        } else {
            // The bounded scan already validated each component. No per-name LSTAT.
            for item in items {
                let name = item.rsplit('/').next().unwrap_or_default();
                out.push(&line(&oxideterm_sftp::display_remote_path(name)))
                    .await?;
            }
        }
        return Ok(out.chunk);
    }
    for item in items {
        if let Some(s) = session {
            let info = s.symlink_stat(&item).await?;
            if info.file_type == FileType::Directory {
                for entry in s.list_dir(&info.path, None).await? {
                    if all || !entry.name.starts_with('.') {
                        out.push(&remote_line(&entry, long, human)).await?;
                    }
                }
            } else {
                out.push(&remote_line(&info, long, human)).await?;
            }
        } else {
            let file = glob::local_path(cwd, &item)?;
            if !glob::magic(path) && fs::metadata(&file).await?.is_dir() {
                let mut entries = fs::read_dir(&file).await?;
                let mut files = Vec::new();
                while let Some(entry) = entries.next_entry().await? {
                    if all || !entry.file_name().to_string_lossy().starts_with('.') {
                        files.push(entry.path());
                    }
                }
                files.sort();
                for file in files {
                    out.push(&local_line(&file, long, human).await?).await?;
                }
            } else {
                out.push(&local_line(&file, long, human).await?).await?;
            }
        }
    }
    Ok(out.chunk)
}

// A cancelled mutation may already have reached the server.
struct Refresh<'a>(&'a dyn SftpConsoleHost, Vec<String>);
impl Drop for Refresh<'_> {
    fn drop(&mut self) {
        if !self.1.is_empty() {
            self.1.sort_unstable();
            self.1.dedup();
            self.0.notify_remote_changed(std::mem::take(&mut self.1));
        }
    }
}

pub(crate) struct Transfer {
    pub id: String,
    pub cancel: CancellationToken,
    pub progress: tokio::sync::watch::Sender<Option<TransferProgress>>,
}

impl Transfer {
    async fn run(
        &self,
        cmd: &Command,
        s: &SftpSession,
        cwd: &Path,
        host: &dyn SftpConsoleHost,
    ) -> Result<String> {
        let upload = matches!(cmd.spec.name(), "put" | "mput");
        let direction = if upload {
            TransferDirection::Upload
        } else {
            TransferDirection::Download
        };
        let paths = if cmd.spec.repeat {
            &cmd.args[..]
        } else {
            &cmd.args[..1]
        };
        let sources = glob::expand((!upload).then_some(s), cwd, paths).await?;
        let dest = if cmd.spec.repeat {
            None
        } else {
            cmd.args.get(1)
        };
        let mut refresh = Refresh(host, vec![]);
        let mut total = 0;
        let mut upload_dir: Option<String> = None;
        let mut download_dir: Option<std::path::PathBuf> = None;
        for src in sources {
            let (local, mut remote, directory) = if upload {
                let local = glob::local_path(cwd, &src)?;
                let name = local
                    .file_name()
                    .and_then(|n| n.to_str())
                    .context("Invalid upload name")?;
                validate_remote_entry_name(name)?;
                let remote = if let Some(dir) = upload_dir.as_deref() {
                    join_remote_path(dir, name)
                } else if let Some(dest) = dest {
                    match s.stat(dest).await {
                        Ok(info) if info.file_type == FileType::Directory => {
                            join_remote_path(upload_dir.insert(info.path), name)
                        }
                        Ok(_) | Err(SftpError::FileNotFound(_)) => {
                            ensure!(
                                !glob::magic(&cmd.args[0]),
                                "Glob destination must be a directory"
                            );
                            dest.clone()
                        }
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    join_remote_path(s.cwd(), name)
                };
                let meta = fs::metadata(&local).await?;
                ensure!(
                    meta.is_file() || meta.is_dir(),
                    "Not a regular file or directory: {src}"
                );
                (local, remote, meta.is_dir())
            } else {
                let info = s.stat(&src).await?;
                let name = src
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .context("Missing download name")?;
                validate_remote_entry_name(name)?;
                let name = local_download_name(name);
                ensure!(
                    Path::new(&name).components().count() == 1
                        && Path::new(&name).file_name().is_some(),
                    "Invalid download name"
                );
                let local = if let Some(dir) = download_dir.as_ref() {
                    dir.join(name)
                } else if let Some(dest) = dest {
                    let path = glob::local_path(cwd, dest)?;
                    if match fs::metadata(&path).await {
                        Ok(meta) => meta.is_dir(),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                        Err(e) => return Err(e.into()),
                    } {
                        download_dir.insert(path).join(name)
                    } else {
                        ensure!(
                            !glob::magic(&cmd.args[0]),
                            "Glob destination must be a directory"
                        );
                        path
                    }
                } else {
                    cwd.join(name)
                };
                (local, info.path, info.file_type == FileType::Directory)
            };
            ensure!(
                !directory || cmd.flags.contains('r'),
                "{src}: directory requires -r"
            );
            if upload {
                remote = s.leaf_path(&remote).await?;
                refresh.1.push(remote_parent_path(&remote));
                if directory {
                    refresh.1.push(remote.clone());
                }
            }
            let request = PureSftpTransfer {
                direction,
                directory,
                local_path: local.to_str().context("Non-UTF-8 local path")?,
                remote_path: &remote,
                transfer_id: &self.id,
                manager: host.transfer_manager(),
                cancellation: self.cancel.clone(),
            };
            total += s
                .transfer_sftp_only(request, |p| {
                    self.progress.send_replace(Some(p));
                })
                .await?;
        }
        Ok(line(&format!("Transferred {total} bytes")))
    }
}

pub(crate) async fn execute(
    cmd: Command,
    session: Option<&SftpSession>,
    cwd: &mut SftpConsoleSnapshot,
    host: Arc<dyn SftpConsoleHost>,
    transfer: Option<Transfer>,
    output: InProcessOutput,
) -> Result<String> {
    let name = cmd.spec.name();
    let path = cmd.args.first().map(String::as_str).unwrap_or(".");
    let local = &cwd.local_cwd;
    match name {
        "help" => return Ok(COMMANDS.iter().map(|s| line(&s.usage())).collect()),
        "lpwd" => return Ok(line(&local.to_string_lossy())),
        "lcd" => {
            let path = glob::local_path(local, if cmd.args.is_empty() { "~" } else { path })?;
            ensure!(fs::metadata(&path).await?.is_dir(), "Not a local directory");
            cwd.local_cwd = fs::canonicalize(path).await?;
            return Ok(String::new());
        }
        "lmkdir" => {
            fs::create_dir(glob::local_path(local, path)?).await?;
            return Ok(String::new());
        }
        "lls" => return list(None, local, path, &cmd.flags, output).await,
        _ => {}
    }
    let s = session.context("Disconnected")?;
    if let Some(job) = transfer {
        return job.run(&cmd, s, local, host.as_ref()).await;
    }
    match name {
        "pwd" => return Ok(line(s.cwd())),
        "cd" => {
            cwd.remote_cwd =
                remote_directory(s, if cmd.args.is_empty() { s.home() } else { path }).await?
        }
        "ls" => return list(Some(s), local, path, &cmd.flags, output).await,
        "stat" => return Ok(remote_line(&s.symlink_stat(path).await?, true, false)),
        "mkdir" | "rm" | "rmdir" | "rename" | "chmod" => {
            let target = cmd.args.last().unwrap();
            let full = s.leaf_path(target).await?;
            let mut refresh = Refresh(host.as_ref(), vec![remote_parent_path(&full)]);
            match name {
                "mkdir" => s.mkdir(&full).await?,
                "rm" => s.remove_file_no_follow(&full).await?,
                "rmdir" => s.remove_dir_no_follow(&full).await?,
                "rename" => {
                    let source = s.leaf_path(path).await?;
                    refresh.1.push(remote_parent_path(&source));
                    s.rename_no_follow(&source, &full).await?;
                }
                _ => s.chmod(&full, cmd.mode.context("Missing mode")?).await?,
            }
        }
        _ => bail!("Unknown command: {name}"),
    }
    Ok(String::new())
}
