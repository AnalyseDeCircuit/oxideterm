use super::*;
use russh_sftp::{
    protocol::{Attrs, Data, File, Handle, Name, Packet, Status, StatusCode, Version},
    server::Handler,
};
use std::sync::Mutex;

#[derive(Default)]
struct Files {
    bytes: HashMap<String, Vec<u8>>,
    attributes: HashMap<String, (u32, u32, u32)>,
    deny_chown: bool,
    chown_unsupported: bool,
    stall_stat: bool,
    stall_readdir: bool,
    readdir_calls: usize,
    closed_directories: usize,
    link_targets: HashMap<String, String>,
    atomic: bool,
    reject_install: bool,
    reject_restore: bool,
    change_during_upload: bool,
    directory_race: bool,
    deny_truncate: bool,
    replacements: usize,
    removed: Vec<String>,
}

impl Files {
    fn move_attributes(&mut self, source: &str, target: &str) {
        self.attributes.remove(target);
        if let Some(attrs) = self.attributes.remove(source) {
            self.attributes.insert(target.to_owned(), attrs);
        }
    }

    fn is_directory(&self, path: &str) -> bool {
        let prefix = format!("{path}/");
        self.bytes.keys().any(|entry| entry.starts_with(&prefix))
    }
}

struct Server {
    files: Arc<Mutex<Files>>,
    listed: bool,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl Handler for Server {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, StatusCode> {
        let mut version = Version::new();
        if self.files.lock().unwrap().atomic {
            version
                .extensions
                .insert("posix-rename@openssh.com".into(), "1".into());
        }
        Ok(version)
    }
    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, StatusCode> {
        let path = if path == "." { "/".into() } else { path };
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }
    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        if self.files.lock().unwrap().stall_stat {
            std::future::pending::<()>().await;
        }
        let state = self.files.lock().unwrap();
        let (size, (uid, gid, permissions)) = if let Some(data) = state.bytes.get(&path) {
            (
                data.len() as u64,
                state
                    .attributes
                    .get(&path)
                    .copied()
                    .unwrap_or((1000, 1000, 0o100600)),
            )
        } else if state.is_directory(&path) {
            (0, (1000, 1000, 0o040700))
        } else {
            return Err(StatusCode::NoSuchFile);
        };
        Ok(Attrs {
            id,
            attrs: FileAttributes {
                size: Some(size),
                mtime: Some(1),
                uid: Some(uid),
                gid: Some(gid),
                permissions: Some(permissions),
                ..Default::default()
            },
        })
    }
    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        self.stat(id, path).await
    }
    async fn open(
        &mut self,
        id: u32,
        path: String,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let mut state = self.files.lock().unwrap();
        if path.rsplit('/').next().unwrap().len() > 255 {
            return Err(StatusCode::Failure);
        }
        if state.deny_truncate
            && flags.contains(OpenFlags::TRUNCATE)
            && state.bytes.contains_key(&path)
        {
            return Err(StatusCode::PermissionDenied);
        }
        if flags.contains(OpenFlags::CREATE) {
            if flags.contains(OpenFlags::EXCLUDE) && state.bytes.contains_key(&path) {
                return Err(StatusCode::Failure);
            }
            state.bytes.entry(path.clone()).or_default();
        }
        if !state.bytes.contains_key(&path) && !state.is_directory(&path) {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle { id, handle: path })
    }
    async fn read(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let state = self.files.lock().unwrap();
        let bytes = state.bytes.get(&handle).ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        if start >= bytes.len() {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: bytes[start..bytes.len().min(start + len as usize)]
                .to_vec()
                .into(),
        })
    }
    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let mut state = self.files.lock().unwrap();
        let bytes = state.bytes.get_mut(&handle).ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        bytes.resize(bytes.len().max(start + data.len()), 0);
        bytes[start..start + data.len()].copy_from_slice(&data);
        if state.change_during_upload {
            state.bytes.insert("/file.txt".into(), b"bbbb".to_vec());
            state.change_during_upload = false;
        }
        Ok(ok(id))
    }
    async fn close(&mut self, id: u32, handle: String) -> Result<Status, StatusCode> {
        if handle == "directory" {
            self.files.lock().unwrap().closed_directories += 1;
        }
        Ok(ok(id))
    }
    async fn setstat(
        &mut self,
        id: u32,
        path: String,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        let mut state = self.files.lock().unwrap();
        if attrs.uid.is_some() {
            if state.deny_chown {
                return Err(StatusCode::PermissionDenied);
            }
            if state.chown_unsupported {
                return Err(StatusCode::OpUnsupported);
            }
        }
        let entry = state
            .attributes
            .entry(path)
            .or_insert((1000, 1000, 0o100600));
        // Mirror OpenSSH sftp-server order (chmod before chown) so a combined
        // single-packet SETSTAT clears setuid/setgid unless callers separate them.
        if let Some(mode) = attrs.permissions {
            entry.2 = 0o100000 | (mode & 0o7777);
        }
        if let Some((uid, gid)) = attrs.uid.zip(attrs.gid) {
            *entry = (uid, gid, entry.2 & !0o6000);
        }
        Ok(ok(id))
    }
    async fn remove(&mut self, id: u32, path: String) -> Result<Status, StatusCode> {
        let mut state = self.files.lock().unwrap();
        state.bytes.remove(&path).ok_or(StatusCode::NoSuchFile)?;
        state.attributes.remove(&path);
        state.removed.push(path);
        Ok(ok(id))
    }
    async fn rename(
        &mut self,
        id: u32,
        source: String,
        target: String,
    ) -> Result<Status, StatusCode> {
        let mut state = self.files.lock().unwrap();
        if target.rsplit('/').next().unwrap().len() > 255 {
            return Err(StatusCode::Failure);
        }
        if (state.reject_install && source.ends_with(".tmp"))
            || (state.reject_restore && source.ends_with(".bak"))
        {
            return Err(StatusCode::Failure);
        }
        if state.bytes.contains_key(&target) || state.is_directory(&target) {
            return Err(StatusCode::Failure);
        }
        if state.directory_race && source == "/file.txt" {
            state.directory_race = false;
            state.bytes.remove(&source);
            state
                .bytes
                .insert(format!("{source}/child"), b"keep this file".to_vec());
        }
        if let Some(bytes) = state.bytes.remove(&source) {
            state.move_attributes(&source, &target);
            state.bytes.insert(target, bytes);
        } else {
            let prefix = format!("{source}/");
            let children: Vec<_> = state
                .bytes
                .keys()
                .filter(|path| path.starts_with(&prefix))
                .cloned()
                .collect();
            if children.is_empty() {
                return Err(StatusCode::NoSuchFile);
            }
            for child in children {
                let bytes = state.bytes.remove(&child).unwrap();
                state
                    .bytes
                    .insert(format!("{target}/{}", &child[prefix.len()..]), bytes);
            }
        }
        Ok(ok(id))
    }
    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, StatusCode> {
        if request != "posix-rename@openssh.com" {
            return Err(StatusCode::OpUnsupported);
        }
        let paths: russh_sftp::extensions::HardlinkExtension =
            russh_sftp::de::from_bytes(&mut data.into()).unwrap();
        let mut state = self.files.lock().unwrap();
        let bytes = state
            .bytes
            .remove(&paths.oldpath)
            .ok_or(StatusCode::NoSuchFile)?;
        state.move_attributes(&paths.oldpath, &paths.newpath);
        state.bytes.insert(paths.newpath, bytes);
        state.replacements += 1;
        Ok(ok(id).into())
    }
    async fn opendir(&mut self, id: u32, _: String) -> Result<Handle, StatusCode> {
        self.listed = false;
        Ok(Handle {
            id,
            handle: "directory".into(),
        })
    }
    async fn readlink(&mut self, id: u32, path: String) -> Result<Name, StatusCode> {
        let state = self.files.lock().unwrap();
        let target = state
            .link_targets
            .get(&path)
            .ok_or(StatusCode::NoSuchFile)?;
        Ok(Name {
            id,
            files: vec![File::dummy(target.clone())],
        })
    }
    async fn readdir(&mut self, id: u32, _: String) -> Result<Name, StatusCode> {
        self.files.lock().unwrap().readdir_calls += 1;
        if self.files.lock().unwrap().stall_readdir {
            std::future::pending::<()>().await;
        }
        if self.listed {
            return Err(StatusCode::Eof);
        }
        self.listed = true;
        let state = self.files.lock().unwrap();
        Ok(Name {
            id,
            files: state
                .bytes
                .iter()
                .map(|(path, bytes)| {
                    File::new(
                        path.trim_start_matches('/'),
                        FileAttributes {
                            size: Some(bytes.len() as u64),
                            permissions: Some(if state.link_targets.contains_key(path) {
                                0o120777
                            } else {
                                0o100600
                            }),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        })
    }
}

async fn session(files: Files) -> (SftpSession, Arc<Mutex<Files>>) {
    session_with_timeout(files, SFTP_REQUEST_TIMEOUT).await
}

async fn session_with_timeout(
    files: Files,
    request_timeout: std::time::Duration,
) -> (SftpSession, Arc<Mutex<Files>>) {
    let files = Arc::new(Mutex::new(files));
    let (client, server) = tokio::io::duplex(128 * 1024);
    tokio::spawn(russh_sftp::server::run(
        server,
        Server {
            files: files.clone(),
            listed: false,
        },
    ));
    let session = SftpSession {
        audit: None,
        sftp: Arc::new(RusshSftpSession::new(client).await.unwrap()),
        transfer_windows: Default::default(),
        channel_factory: Arc::new(|| {
            Box::pin(async { panic!("test must use its owned SFTP channel") })
        }),
        _connection_owner: None,
        single_channel_transport: true,
        session_id: "save-test".into(),
        home: "/".into(),
        cwd: "/".into(),
        request_timeout,
    };
    (session, files)
}

#[tokio::test]
async fn staged_file_transfer_preserves_binary_data_and_existing_destinations() {
    let local = tempfile::tempdir().unwrap();
    let source = local.path().join("源.bin");
    let bytes = [0, 255, 13, 10, 1];
    std::fs::write(&source, bytes).unwrap();
    let remote = format!("/{}", "x".repeat(255));
    let attrs = (1234, 2345, 0o102750);
    for atomic in [true, false] {
        let (sftp, state) = session(Files {
            atomic,
            deny_truncate: true,
            bytes: HashMap::from([(remote.clone(), b"old".to_vec())]),
            attributes: HashMap::from([(remote.clone(), attrs)]),
            deny_chown: true,
            ..Default::default()
        })
        .await;
        let (tx, _rx) = tokio::sync::mpsc::channel(32);
        let manager = Arc::new(SftpTransferManager::new());
        let send = |overwrite| {
            sftp.upload_staged_file(
                source.to_str().unwrap(),
                &remote,
                "task",
                overwrite,
                tx.clone(),
                manager.clone(),
            )
        };
        assert!(matches!(send(false).await, Err(SftpError::Conflict(path)) if path == remote));
        assert!(send(true).await.is_err());
        assert_eq!(
            state.lock().unwrap().bytes,
            HashMap::from([(remote.clone(), b"old".to_vec())])
        );
        state.lock().unwrap().deny_chown = false;
        send(true).await.unwrap();
        assert_eq!(
            state.lock().unwrap().bytes,
            HashMap::from([(remote.clone(), bytes.to_vec())])
        );
        assert_eq!(state.lock().unwrap().attributes[&remote], attrs);
        let download = local.path().join(format!("download-{atomic}"));
        sftp.download_into_staging(&remote, download.to_str().unwrap(), "get", None, None)
            .await
            .unwrap();
        assert_eq!(std::fs::read(download).unwrap(), bytes);
        let new_remote = format!("/{}", "y".repeat(220));
        sftp.upload_staged_file(
            source.to_str().unwrap(),
            &new_remote,
            "create",
            false,
            tx.clone(),
            manager.clone(),
        )
        .await
        .unwrap();
        assert_eq!(
            state.lock().unwrap().bytes,
            HashMap::from([
                (remote.clone(), bytes.to_vec()),
                (new_remote, bytes.to_vec()),
            ])
        );
    }
}

#[tokio::test]
async fn staged_file_transfer_restores_a_directory_that_appears_during_v3_replacement() {
    let local = tempfile::tempdir().unwrap();
    let source = local.path().join("upload");
    std::fs::write(&source, b"incoming file").unwrap();
    let (sftp, state) = session(Files {
        bytes: HashMap::from([("/file.txt".into(), b"original".to_vec())]),
        directory_race: true,
        ..Default::default()
    })
    .await;
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    let error = sftp
        .upload_staged_file(
            source.to_str().unwrap(),
            "/file.txt",
            "task",
            true,
            tx,
            Arc::new(SftpTransferManager::new()),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, SftpError::Conflict(path) if path == "/file.txt"));
    assert_eq!(
        state.lock().unwrap().bytes,
        HashMap::from([("/file.txt/child".into(), b"keep this file".to_vec())])
    );

    let download = local.path().join("download");
    let error = sftp
        .download_into_staging("/file.txt", download.to_str().unwrap(), "get", None, None)
        .await
        .unwrap_err();
    assert!(matches!(error, SftpError::InvalidPath(path) if path == "/file.txt"));
    assert!(!download.exists());
}

#[tokio::test]
async fn replacement_is_atomic_only_with_the_extension_and_keeps_fallback_backup() {
    for atomic in [true, false] {
        let (sftp, state) = session(Files {
            atomic,
            bytes: HashMap::from([("/file.txt".into(), b"aaaa".to_vec())]),
            ..Default::default()
        })
        .await;
        let saved = sftp.write_content("/file.txt", b"new").await.unwrap();
        let state = state.lock().unwrap();
        assert_eq!(state.bytes["/file.txt"], b"new");
        assert_eq!(saved.atomic_write, atomic);
        assert_eq!(state.replacements, usize::from(atomic));
        assert!(!state.removed.iter().any(|path| path == "/file.txt"));
        if atomic {
            assert!(saved.backup_path.is_none());
        } else {
            assert_eq!(state.bytes[saved.backup_path.as_ref().unwrap()], b"aaaa");
        }
    }
}

#[tokio::test]
async fn failed_install_restores_the_original_or_leaves_it_at_the_reported_backup() {
    for reject_restore in [false, true] {
        let (sftp, state) = session(Files {
            reject_install: true,
            reject_restore,
            bytes: HashMap::from([("/file.txt".into(), b"aaaa".to_vec())]),
            ..Default::default()
        })
        .await;
        let error = sftp
            .write_content("/file.txt", b"new")
            .await
            .err()
            .expect("install must fail");
        let state = state.lock().unwrap();
        if reject_restore {
            let (path, bytes) = state
                .bytes
                .iter()
                .find(|(path, _)| path.ends_with(".bak"))
                .unwrap();
            assert_eq!(bytes, b"aaaa");
            assert!(error.to_string().contains(path));
        } else {
            assert_eq!(state.bytes["/file.txt"], b"aaaa");
        }
    }
}

#[tokio::test]
async fn editors_detect_equal_size_equal_time_changes_even_during_upload() {
    let (sftp, state) = session(Files {
        atomic: true,
        bytes: HashMap::from([("/file.txt".into(), b"aaaa".to_vec())]),
        ..Default::default()
    })
    .await;
    let PreviewContent::Text { version, data, .. } = sftp.preview("/file.txt").await.unwrap()
    else {
        panic!("text preview");
    };
    assert_eq!(data, "aaaa");
    let version = version.unwrap();
    state.lock().unwrap().change_during_upload = true;
    let error = sftp
        .write_content_checked("/file.txt", b"cccc", Some(&version))
        .await
        .err()
        .expect("must detect the external edit");
    assert!(matches!(error, SftpError::Conflict(_)));
    assert_eq!(state.lock().unwrap().bytes["/file.txt"], b"bbbb");
    let current = sftp.file_content_version("/file.txt").await.unwrap();
    let saved = sftp
        .write_content_checked("/file.txt", b"cccc", Some(&current))
        .await
        .unwrap();
    assert_eq!(state.lock().unwrap().bytes["/file.txt"], b"cccc");
    assert_ne!(saved.version, current);
}

#[tokio::test]
async fn identical_display_names_keep_the_selected_file_identity_for_all_operations() {
    let (sftp, state) = session(Files {
        bytes: HashMap::from([
            ("/\0ff.log".into(), b"first".to_vec()),
            ("/\0fe.log".into(), b"second".to_vec()),
        ]),
        ..Default::default()
    })
    .await;
    let entries = sftp.list_dir("/", None).await.unwrap();
    assert_eq!(entries.len(), 2);
    assert!(
        entries
            .iter()
            .all(|file| crate::display_remote_path(&file.name) == "�.log")
    );
    let chosen = entries
        .iter()
        .find(|file| file.path == "/\0fe.log")
        .unwrap();
    assert_eq!(sftp.read_file_bytes(&chosen.path).await.unwrap(), b"second");
    let directory = tempfile::tempdir().unwrap();
    let download = directory.path().join("chosen.log");
    sftp.download_file(
        &chosen.path,
        download.to_str().unwrap(),
        "raw-name",
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(download).unwrap(), b"second");
    sftp.rename(&chosen.path, "/renamed.log").await.unwrap();
    sftp.delete("/renamed.log").await.unwrap();
    let state = state.lock().unwrap();
    assert_eq!(state.bytes["/\0ff.log"], b"first");
    assert!(!state.bytes.contains_key("/\0fe.log"));
    assert!(!state.bytes.contains_key("/renamed.log"));
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires a local OpenSSH sftp-server executable; uses only a temporary directory"]
async fn openssh_preserves_raw_names_and_atomically_replaces_the_selected_file() {
    use std::os::unix::ffi::OsStringExt;
    let server = ["/usr/libexec/sftp-server", "/usr/lib/openssh/sftp-server"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .expect("OpenSSH sftp-server executable required");
    let directory = tempfile::tempdir().unwrap();
    let first = directory
        .path()
        .join(std::ffi::OsString::from_vec(b"\xff.log".to_vec()));
    let second = directory
        .path()
        .join(std::ffi::OsString::from_vec(b"\xfe.log".to_vec()));
    std::fs::write(&first, b"first").unwrap();
    std::fs::write(&second, b"second").unwrap();
    let mut process = tokio::process::Command::new(server)
        .current_dir(directory.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = process.stdin.take().unwrap();
    let mut stdout = process.stdout.take().unwrap();
    let (client, proxy) = tokio::io::duplex(128 * 1024);
    let bridge = tokio::spawn(async move {
        let (mut read, mut write) = tokio::io::split(proxy);
        let _ = tokio::join!(
            tokio::io::copy(&mut read, &mut stdin),
            tokio::io::copy(&mut stdout, &mut write)
        );
    });
    let session = SftpSession {
        audit: None,
        sftp: Arc::new(RusshSftpSession::new(client).await.unwrap()),
        transfer_windows: Default::default(),
        channel_factory: Arc::new(|| {
            Box::pin(async { panic!("interoperability test uses its process transport") })
        }),
        _connection_owner: None,
        single_channel_transport: true,
        session_id: "openssh-fixture".into(),
        home: directory.path().to_str().unwrap().into(),
        cwd: directory.path().to_str().unwrap().into(),
        request_timeout: SFTP_REQUEST_TIMEOUT,
    };
    let entries = session.list_dir("", None).await.unwrap();
    assert_eq!(
        entries.iter().filter(|file| file.name == "�.log").count(),
        2
    );
    let path = &entries
        .iter()
        .find(|entry| entry.path.ends_with("\0fe.log"))
        .unwrap()
        .path;
    assert_eq!(session.read_file_bytes(path).await.unwrap(), b"second");
    let target = directory.path().join("download.log");
    session
        .download_file(
            path,
            target.to_str().unwrap(),
            "openssh-download",
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(target).unwrap(), b"second");
    let PreviewContent::Text { version, .. } = session.preview(path).await.unwrap() else {
        panic!("text snapshot");
    };
    let written = session
        .write_content_checked(path, b"edited", version.as_deref())
        .await
        .unwrap();
    assert!(written.atomic_write);
    assert_eq!(std::fs::read(&second).unwrap(), b"edited");
    let renamed = directory
        .path()
        .join("renamed.log")
        .to_str()
        .unwrap()
        .to_owned();
    session.rename(path, &renamed).await.unwrap();
    session.delete(&renamed).await.unwrap();
    assert_eq!(std::fs::read(first).unwrap(), b"first");
    assert!(!second.exists());
    session.sftp.close().await.unwrap();
    bridge.abort();
    process.kill().await.ok();
    process.wait().await.unwrap();
}

#[tokio::test]
async fn ordinary_save_preserves_ownership_and_degrades_when_chown_is_rejected() {
    // High-privilege save preserves uid/gid and reapplies permissions after chown so setgid survives.
    let privileged_attrs = (1234, 2345, 0o102750);
    let (sftp, state) = session(Files {
        atomic: true,
        bytes: HashMap::from([("/service.conf".into(), b"old".to_vec())]),
        attributes: HashMap::from([("/service.conf".into(), privileged_attrs)]),
        ..Default::default()
    })
    .await;
    sftp.write_content("/service.conf", b"updated")
        .await
        .unwrap();
    assert_eq!(state.lock().unwrap().bytes["/service.conf"], b"updated");
    assert_eq!(
        state.lock().unwrap().attributes["/service.conf"],
        privileged_attrs
    );

    // Non-root or restricted servers returning PermissionDenied / OpUnsupported for chown
    // still succeed on ordinary saves and keep file permissions.
    for (deny_chown, chown_unsupported) in [(true, false), (false, true)] {
        let (sftp, state) = session(Files {
            atomic: true,
            deny_chown,
            chown_unsupported,
            bytes: HashMap::from([("/shared.conf".into(), b"before".to_vec())]),
            attributes: HashMap::from([("/shared.conf".into(), (1234, 2345, 0o100640))]),
            ..Default::default()
        })
        .await;
        sftp.write_content_checked("/shared.conf", b"after", None)
            .await
            .unwrap();
        let guard = state.lock().unwrap();
        assert_eq!(guard.bytes["/shared.conf"], b"after");
        assert_eq!(guard.attributes["/shared.conf"], (1000, 1000, 0o100640));
    }

    // Strict config replacement still fails when ownership cannot be preserved.
    let (sftp, state) = session(Files {
        atomic: true,
        deny_chown: true,
        bytes: HashMap::from([("/etc.conf".into(), b"keep".to_vec())]),
        attributes: HashMap::from([("/etc.conf".into(), (0, 0, 0o100600))]),
        ..Default::default()
    })
    .await;
    let error = sftp
        .replace_config_content("/etc.conf", b"new")
        .await
        .err()
        .expect("config replacement must reject failed chown");
    assert!(matches!(error, SftpError::WriteError(_)));
    assert_eq!(state.lock().unwrap().bytes["/etc.conf"], b"keep");
}

#[tokio::test]
async fn superseded_listing_closes_its_handle_and_leaves_the_channel_usable() {
    let (sftp, state) = session(Files {
        bytes: HashMap::from([("/current".into(), b"data".to_vec())]),
        ..Default::default()
    })
    .await;
    let current = || state.lock().unwrap().readdir_calls == 0;
    let cancelled = crate::list_remote_sftp_once(&sftp, "/", &current).await;
    assert!(matches!(cancelled, Err(SftpError::TransferCancelled)));
    {
        let server = state.lock().unwrap();
        assert_eq!(server.readdir_calls, 1);
        assert_eq!(server.closed_directories, 1);
    }
    state
        .lock()
        .unwrap()
        .link_targets
        .insert("/current".into(), "/destination".into());
    let shown = Mutex::new(Vec::new());
    let fresh = crate::list_remote_sftp_preview(
        &sftp,
        "/",
        &|| true,
        Some(&|listing| {
            shown.lock().unwrap().push((
                listing.files[0].path.clone(),
                listing.files[0].symlink_target.clone(),
            ));
        }),
    )
    .await
    .unwrap();
    assert_eq!(*shown.lock().unwrap(), [("/current".to_string(), None)]);
    assert_eq!(
        fresh.files[0].symlink_target.as_deref(),
        Some("/destination")
    );
    assert_eq!(fresh.files[0].path, "/current");
    assert_eq!(state.lock().unwrap().closed_directories, 2);
}

#[tokio::test]
async fn metadata_and_raw_session_operations_fail_with_timeout_when_server_stalls() {
    let short_timeout = std::time::Duration::from_millis(50);
    let assert_timed_out = |error: SftpError| {
        assert!(
            matches!(&error, SftpError::IoError(io) if io.kind() == std::io::ErrorKind::TimedOut),
            "expected TimedOut IoError, got: {error:?}"
        );
        assert!(error.is_channel_recoverable());
        assert!(crate::is_retryable_error(&error));
    };

    // Stalled channel open in `open_russh_sftp_session` fails with TimedOut.
    let stalled_factory: SftpChannelFactory = Arc::new(|| Box::pin(std::future::pending()));
    let open_err = open_russh_sftp_session(&stalled_factory, short_timeout)
        .await
        .err()
        .expect("stalled channel open must time out");
    assert_timed_out(open_err);

    // Stalled `stat` and `symlink_stat`.
    let (stat_sftp, _) = session_with_timeout(
        Files {
            stall_stat: true,
            bytes: HashMap::from([("/file.txt".into(), b"a".to_vec())]),
            ..Default::default()
        },
        short_timeout,
    )
    .await;
    assert_timed_out(stat_sftp.stat("/file.txt").await.unwrap_err());

    let (lstat_sftp, _) = session_with_timeout(
        Files {
            stall_stat: true,
            bytes: HashMap::from([("/file.txt".into(), b"a".to_vec())]),
            ..Default::default()
        },
        short_timeout,
    )
    .await;
    assert_timed_out(lstat_sftp.symlink_stat("/file.txt").await.unwrap_err());

    // Stalled `list_dir` (`readdir`).
    let (list_sftp, _) = session_with_timeout(
        Files {
            stall_readdir: true,
            bytes: HashMap::from([("/file.txt".into(), b"a".to_vec())]),
            ..Default::default()
        },
        short_timeout,
    )
    .await;
    assert_timed_out(list_sftp.list_dir("/", None).await.unwrap_err());

    // Stalled `RawSftpSession` `readdir` in `list_dir_names_bounded_raw`.
    let (raw_client, raw_server) = tokio::io::duplex(64 * 1024);
    let raw_files = Arc::new(Mutex::new(Files {
        stall_readdir: true,
        bytes: HashMap::from([("/file.txt".into(), b"a".to_vec())]),
        ..Default::default()
    }));
    tokio::spawn(russh_sftp::server::run(
        raw_server,
        Server {
            files: raw_files,
            listed: false,
        },
    ));
    let raw = russh_sftp::client::RawSftpSession::new_with_config(
        raw_client,
        russh_sftp::client::Config {
            request_timeout_secs: 1,
            ..Default::default()
        },
    );
    let (helper_sftp, _) = session_with_timeout(Files::default(), short_timeout).await;
    let raw_err = helper_sftp
        .list_dir_names_bounded_raw(&raw, "/", 10)
        .await
        .unwrap_err();
    assert_timed_out(raw_err);
    assert!(raw.is_closed());
}
