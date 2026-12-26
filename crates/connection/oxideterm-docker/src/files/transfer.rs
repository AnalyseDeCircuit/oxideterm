use super::*;
use k8s_openapi::api::core::v1::Pod;
use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio_util::{
    io::{ReaderStream, SyncIoBridge},
    sync::CancellationToken,
};

fn fail(e: impl std::fmt::Display) -> ContainerError {
    ContainerError::Exec(e.to_string())
}

pub(super) async fn kube_stream(
    config: &ContainerConnectionConfig,
    script: &str,
    args: &[&str],
    mut input: Option<&mut (dyn AsyncRead + Unpin + Send)>,
    out: &mut (impl AsyncWrite + Unpin),
    limit: usize,
) -> Result<(), ContainerError> {
    let EngineTarget::Kube { context, namespace } = &config.engine else {
        return Err(fail("Expected a pod target"));
    };
    let (client, _) = crate::engine::kube_client_for(context.as_deref()).await?;
    let pods: kube::Api<Pod> = kube::Api::namespaced(client, namespace);
    let params = kube::api::AttachParams {
        container: config.pod_container.clone(),
        stdin: input.is_some(),
        stdout: true,
        stderr: true,
        tty: false,
        ..Default::default()
    };
    // Confirm that sh actually started before consuming an upload. A missing
    // executable can use the alternate path; a submitted write must never replay.
    let command = format!("printf '\\001'; {script}");
    for shell in ["/bin/sh", "sh"] {
        let argv = [shell, "-c", &command, "--"]
            .into_iter()
            .chain(args.iter().copied());
        let mut proc = pods
            .exec(&config.container_id, argv, &params)
            .await
            .map_err(fail)?;
        let missing = || fail("Incomplete pod command channel");
        let status = proc.take_status().ok_or_else(missing)?;
        let mut stdout = proc.stdout().ok_or_else(missing)?;
        let mut stderr = proc.stderr().ok_or_else(missing)?;
        let stdin = proc.stdin();
        let exchange = async {
            let mut ready = [0u8; 1];
            if stdout.read(&mut ready).await.map_err(fail)? == 0 {
                return Ok::<_, ContainerError>(false);
            }
            if ready != [1] {
                return Err(missing());
            }
            let send = async {
                if let Some(reader) = input.as_mut() {
                    let mut writer = stdin.ok_or_else(missing)?;
                    tokio::io::copy(reader, &mut writer).await.map_err(fail)?;
                    writer.shutdown().await.map_err(fail)?;
                }
                Ok::<_, ContainerError>(())
            };
            let receive = async {
                let mut buf = [0u8; 16384];
                let mut remaining = limit;
                loop {
                    let n = stdout.read(&mut buf).await.map_err(fail)?;
                    if n == 0 {
                        break;
                    }
                    remaining = remaining
                        .checked_sub(n)
                        .ok_or(ContainerError::FileTooLarge)?;
                    out.write_all(&buf[..n]).await.map_err(fail)?;
                }
                Ok(())
            };
            tokio::try_join!(send, receive)?;
            Ok(true)
        };
        let diagnostics = async {
            let mut bytes = Vec::new();
            (&mut stderr)
                .take(16384)
                .read_to_end(&mut bytes)
                .await
                .map_err(fail)?;
            // Discard excess diagnostics without blocking the multiplexed output pipe.
            tokio::io::copy(&mut stderr, &mut tokio::io::sink())
                .await
                .map_err(fail)?;
            Ok(bytes)
        };
        let (started, bytes, status, ()) = tokio::try_join!(
            exchange,
            diagnostics,
            async { status.await.ok_or_else(missing) },
            async { proc.join().await.map_err(fail) }
        )?;
        match status.status.as_deref() {
            Some("Success") if started => return Ok(()),
            Some("Failure") => {
                let detail = String::from_utf8_lossy(&bytes);
                if !started
                    && crate::types::classify_shell_start_error(
                        status.message.as_deref().unwrap_or(&detail),
                    ) == crate::types::ShellFallback::MissingExecutable
                {
                    continue;
                }
                return Err(fail("Pod command failed"));
            }
            _ => return Err(missing()),
        }
    }
    Err(ContainerError::NoShell(
        "POSIX sh is unavailable in this container".into(),
    ))
}

const PIPE: usize = 256 * 1024;
type Progress = Arc<AtomicU64>;

struct Count<R> {
    reader: R,
    bytes: Progress,
    cancel: CancellationToken,
}
impl<R: Read> Read for Count<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("Transfer cancelled"));
        }
        let n = self.reader.read(buf)?;
        self.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn pack<W: Write>(
    builder: &mut tar::Builder<W>,
    path: &Path,
    name: &Path,
    progress: &Progress,
    cancel: &CancellationToken,
) -> io::Result<()> {
    if cancel.is_cancelled() {
        return Err(io::Error::other("Transfer cancelled"));
    }
    let meta = path.metadata()?;
    if meta.is_dir() {
        if !name.as_os_str().is_empty() {
            builder.append_dir(name, path)?;
        }
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_file() || kind.is_dir() {
                pack(
                    builder,
                    &entry.path(),
                    &name.join(entry.file_name()),
                    progress,
                    cancel,
                )?;
            }
        }
    } else if meta.is_file() {
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&meta);
        let mut reader = Count {
            reader: std::fs::File::open(path)?.take(meta.len()),
            bytes: progress.clone(),
            cancel: cancel.clone(),
        };
        builder.append_data(&mut header, name, &mut reader)?;
        if reader.reader.limit() != 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    } else {
        return Err(io::Error::other("Unsupported file type"));
    }
    Ok(())
}

pub async fn upload_local_path_to_container(
    config: &ContainerConnectionConfig,
    local: &Path,
    remote: &str,
    dir: bool,
) -> Result<u64, ContainerError> {
    upload_with_progress(config, local, remote, dir, Default::default()).await
}

pub async fn upload_with_progress(
    config: &ContainerConnectionConfig,
    local: &Path,
    remote: &str,
    dir: bool,
    bytes: Progress,
) -> Result<u64, ContainerError> {
    let target = normalize_container_path(remote);
    let cancel = CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let metadata = tokio::fs::metadata(local).await.map_err(fail)?;
    if metadata.is_dir() != dir {
        return Err(fail("Local transfer source changed"));
    }
    let (mut tx, mut rx) = tokio::io::duplex(PIPE);
    let docker = matches!(config.engine, EngineTarget::DockerSocket { .. });
    let (parent, name) = if docker {
        split_parent_and_name(&target)?
    } else {
        (String::new(), String::new())
    };
    let progress = bytes.clone();
    let path = local.to_path_buf();
    let producer = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let mut sink = SyncIoBridge::new(&mut tx);
        if docker || dir {
            let mut tar = tar::Builder::new(&mut sink);
            pack(&mut tar, &path, Path::new(&name), &progress, &cancel)?;
            tar.finish()?;
        } else {
            let mut reader = Count {
                reader: std::fs::File::open(path)?,
                bytes: progress,
                cancel,
            };
            io::copy(&mut reader, &mut sink)?;
        }
        sink.flush()
    });
    let send = async move {
        match &config.engine {
            EngineTarget::DockerSocket { socket_path } => {
                let docker = crate::engine::connect_daemon(socket_path)?;
                docker
                    .upload_to_container(
                        &config.container_id,
                        Some(bollard::query_parameters::UploadToContainerOptions {
                            path: parent,
                            ..Default::default()
                        }),
                        bollard::body_try_stream(ReaderStream::new(rx)),
                    )
                    .await
                    .map_err(fail)?;
            }
            EngineTarget::Kube { .. } => {
                let script = if dir {
                    r#"mkdir -p -- "$1" && tar -xf - -C "$1""#
                } else {
                    POD_WRITE_FILE
                };
                let size = metadata.len().to_string();
                let args = [target.as_str(), size.as_str()];
                kube_stream(
                    config,
                    script,
                    if dir { &args[..1] } else { &args },
                    Some(&mut rx),
                    &mut tokio::io::sink(),
                    65536,
                )
                .await?;
            }
        }
        Ok::<_, ContainerError>(())
    };
    tokio::try_join!(send, async { producer.await.map_err(fail)?.map_err(fail) })?;
    Ok(bytes.load(Ordering::Relaxed))
}

struct Staged {
    root: tempfile::TempDir,
}
impl Staged {
    fn receive(
        mut input: impl Read,
        dest: &Path,
        tar_input: bool,
        dir: bool,
        strip: bool,
        bytes: Progress,
        cancel: CancellationToken,
    ) -> io::Result<Self> {
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let stage = Self {
            root: tempfile::tempdir_in(parent)?,
        };
        let write = |name: PathBuf, data: &mut dyn Read| -> io::Result<u64> {
            let path = stage.root.path().join(&name);
            std::fs::create_dir_all(path.parent().unwrap())?;
            let mut file = std::fs::File::create_new(path)?;
            let n = io::copy(
                &mut Count {
                    reader: data,
                    bytes: bytes.clone(),
                    cancel: cancel.clone(),
                },
                &mut file,
            )?;
            file.flush()?;
            Ok(n)
        };
        if !tar_input {
            write("payload".into(), &mut input)?;
        } else {
            let mut archive = tar::Archive::new(&mut input);
            for entry in archive.entries()? {
                if cancel.is_cancelled() {
                    return Err(io::Error::other("Transfer cancelled"));
                }
                let mut entry = entry?;
                let name = if dir {
                    let Some(path) = safe_tar_extract_path(Path::new(""), &entry.path()?, strip)
                    else {
                        continue;
                    };
                    path
                } else {
                    PathBuf::from("payload")
                };
                let kind = entry.header().entry_type();
                if kind.is_dir() && dir {
                    std::fs::create_dir_all(stage.root.path().join(name))?;
                } else if kind.is_file() {
                    let size = entry.size();
                    if write(name, &mut entry)? != size {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                }
            }
            // Consume tar padding so the transport can reach its exit status.
            io::copy(&mut input, &mut io::sink())?;
        }
        if !dir && !stage.root.path().join("payload").is_file() {
            return Err(io::Error::other("Missing file in archive"));
        }
        Ok(stage)
    }
    fn commit(
        self,
        dest: &Path,
        dir: bool,
        new_only: bool,
        cancel: &CancellationToken,
    ) -> io::Result<()> {
        // Only regular files and directories created by receive() can be committed.
        // Walk the staged tree instead of keeping an unbounded list of archive names.
        fn install(
            src: &Path,
            dest: &Path,
            dir: bool,
            new_only: bool,
            cancel: &CancellationToken,
        ) -> io::Result<()> {
            if cancel.is_cancelled() {
                return Err(io::Error::other("Transfer cancelled"));
            }
            if dir {
                match std::fs::create_dir(dest) {
                    Ok(()) => {}
                    Err(err)
                        if !new_only
                            && err.kind() == io::ErrorKind::AlreadyExists
                            && dest.symlink_metadata()?.file_type().is_dir() => {}
                    Err(err) => return Err(err),
                }
                for item in std::fs::read_dir(src)? {
                    let item = item?;
                    install(
                        &item.path(),
                        &dest.join(item.file_name()),
                        item.file_type()?.is_dir(),
                        new_only,
                        cancel,
                    )?;
                }
                return Ok(());
            }
            let temp = tempfile::TempPath::try_from_path(src.to_owned())?;
            if new_only {
                temp.persist_noclobber(dest)
            } else {
                temp.persist(dest)
            }
            .map_err(|e| e.error)
        }
        if dir {
            install(self.root.path(), dest, true, new_only, cancel)
        } else {
            install(
                &self.root.path().join("payload"),
                dest,
                false,
                new_only,
                cancel,
            )
        }
    }
}

pub async fn download_container_path_to_local(
    config: &ContainerConnectionConfig,
    remote: &str,
    local: &Path,
    dir: bool,
) -> Result<u64, ContainerError> {
    download_with_progress(config, remote, local, dir, false, Default::default()).await
}

pub async fn download_with_progress(
    config: &ContainerConnectionConfig,
    remote: &str,
    local: &Path,
    dir: bool,
    new_only: bool,
    bytes: Progress,
) -> Result<u64, ContainerError> {
    let target = normalize_container_path(remote);
    let cancel = CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let (mut tx, rx) = tokio::io::duplex(PIPE);
    let docker = matches!(config.engine, EngineTarget::DockerSocket { .. });
    let dest = local.to_owned();
    let progress = bytes.clone();
    let token = cancel.clone();
    let receiver = tokio::task::spawn_blocking(move || {
        Staged::receive(
            SyncIoBridge::new(rx),
            &dest,
            dir || docker,
            dir,
            docker,
            progress,
            token,
        )
    });
    let read = async move {
        match &config.engine {
            EngineTarget::DockerSocket { socket_path } => {
                let client = crate::engine::connect_daemon(socket_path)?;
                let mut stream = client.download_from_container(
                    &config.container_id,
                    Some(bollard::query_parameters::DownloadFromContainerOptions { path: target }),
                );
                while let Some(chunk) = stream.next().await {
                    tx.write_all(&chunk.map_err(fail)?).await.map_err(fail)?;
                }
            }
            EngineTarget::Kube { .. } => {
                let script = if dir {
                    r#"tar -cf - -C "$1" ."#
                } else {
                    r#"cat -- "$1""#
                };
                kube_stream(config, script, &[&target], None, &mut tx, usize::MAX).await?;
            }
        }
        tx.shutdown().await.map_err(fail)
    };
    let (_, stage) = tokio::try_join!(read, async { receiver.await.map_err(fail)?.map_err(fail) })?;
    let dest = local.to_owned();
    tokio::task::spawn_blocking(move || stage.commit(&dest, dir, new_only, &cancel))
        .await
        .map_err(fail)?
        .map_err(fail)?;
    Ok(bytes.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_download_never_replaces_a_late_arrival_or_commits_a_cancelled_transfer() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("data");
        let payload = vec![0x5a; PIPE + 513];
        let bytes = Progress::default();
        let cancel = CancellationToken::new();
        let receive = || {
            Staged::receive(
                payload.as_slice(),
                &path,
                false,
                false,
                false,
                bytes.clone(),
                cancel.clone(),
            )
            .unwrap()
        };
        let staged = receive();
        assert_eq!(bytes.load(Ordering::Relaxed), payload.len() as u64);
        std::fs::write(&path, b"arrived").unwrap();
        assert_eq!(
            staged
                .commit(&path, false, true, &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"arrived");
        let staged = receive();
        cancel.cancel();
        assert!(staged.commit(&path, false, false, &cancel).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"arrived");

        let source = tmp.path().join("source");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::write(source.join("nested/data"), &payload).unwrap();
        let mut tar = tar::Builder::new(Vec::new());
        let token = CancellationToken::new();
        pack(
            &mut tar,
            &source,
            Path::new("top"),
            &Progress::default(),
            &token,
        )
        .unwrap();
        let archive = tar.into_inner().unwrap();
        let target = tmp.path().join("received");
        let unpack = |data: &[u8]| {
            Staged::receive(
                data,
                &target,
                true,
                true,
                true,
                Progress::default(),
                token.clone(),
            )
        };
        assert!(unpack(&archive[..PIPE]).is_err());
        assert!(!target.exists());
        unpack(&archive)
            .unwrap()
            .commit(&target, true, true, &token)
            .unwrap();
        assert_eq!(std::fs::read(target.join("nested/data")).unwrap(), payload);
    }
}
