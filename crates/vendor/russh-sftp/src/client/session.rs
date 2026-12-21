use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{
    error::Error,
    fs::{File, Metadata, ReadDir},
    rawsession::{Limits, SftpResult},
    OwnedSftpWriter, RawSftpSession,
};
use crate::{
    client::Config,
    extensions::{self, Statvfs},
    protocol::{File as SftpNameFile, FileAttributes, OpenFlags, StatusCode},
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Features {
    pub posix_rename: bool,
    pub hardlink: bool,
    pub fsync: bool,
    pub statvfs: bool,
    pub expand_path: bool,
    pub limits: Option<Limits>,
    pub max_concurrent_writes: usize,
    pub max_packet_len: u32,
}

/// High-level SFTP implementation for easy interaction with a remote file system.
/// Contains most methods similar to the native [filesystem](std::fs)
pub struct SftpSession {
    session: Arc<RawSftpSession>,
    features: Features,
}

impl SftpSession {
    /// Creates a new session by initializing the protocol and extensions
    pub async fn new<S>(stream: S) -> SftpResult<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        Self::new_with_config(stream, Config::default()).await
    }

    /// Creates a new session with custom configuration
    pub async fn new_with_config<S>(stream: S, cfg: Config) -> SftpResult<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let max_concurrent_writes = cfg.max_concurrent_writes.max(1);
        let max_packet_len = cfg.max_packet_len;
        let session = RawSftpSession::new_with_config(stream, cfg);
        Self::initialize(session, max_concurrent_writes, max_packet_len).await
    }

    /// Creates a new session over separate owned reader and writer transports.
    pub async fn new_owned<R, W>(reader: R, writer: W) -> SftpResult<Self>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: OwnedSftpWriter,
    {
        Self::new_owned_with_config(reader, writer, Config::default()).await
    }

    /// Creates a new owned-transport session with custom configuration.
    pub async fn new_owned_with_config<R, W>(reader: R, writer: W, cfg: Config) -> SftpResult<Self>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: OwnedSftpWriter,
    {
        let max_concurrent_writes = cfg.max_concurrent_writes.max(1);
        let max_packet_len = cfg.max_packet_len;
        let session = RawSftpSession::new_owned_with_config(reader, writer, cfg);
        Self::initialize(session, max_concurrent_writes, max_packet_len).await
    }

    async fn initialize(
        mut session: RawSftpSession,
        max_concurrent_writes: usize,
        max_packet_len: u32,
    ) -> SftpResult<Self> {
        let version = session.init().await?;
        let has_extension = |name, ver| version.extensions.get(name).is_some_and(|v| v == ver);

        let mut features = Features {
            posix_rename: has_extension("posix-rename@openssh.com", "1"),
            hardlink: has_extension(extensions::HARDLINK, "1"),
            fsync: has_extension(extensions::FSYNC, "1"),
            statvfs: has_extension(extensions::STATVFS, "2"),
            expand_path: has_extension(extensions::EXPAND_PATH, "1"),
            limits: None,
            max_concurrent_writes,
            max_packet_len,
        };

        if has_extension(extensions::LIMITS, "1") {
            let limits = Limits::from(session.limits().await?);
            session.set_limits(limits);
            features.limits = Some(limits);
            if let Some(plen) = limits.packet_len {
                features.max_packet_len = (plen as u32).min(max_packet_len);
            }
        }

        Ok(Self {
            session: Arc::new(session),
            features,
        })
    }

    /// Set the maximum response time in seconds.
    /// Default: 10 seconds
    pub fn set_timeout(&self, secs: u64) {
        self.session.set_timeout(secs);
    }

    /// Returns server-advertised SFTP limits when the OpenSSH extension is available.
    pub fn advertised_limits(&self) -> Option<Limits> {
        self.features.limits
    }

    /// Returns the packet length cap after applying the local config and server limits.
    pub fn negotiated_packet_len(&self) -> u32 {
        self.features.max_packet_len
    }

    /// Returns the server-advertised open-handle cap when known.
    pub fn advertised_open_handle_limit(&self) -> Option<u64> {
        self.features.limits.and_then(|limits| limits.open_handles)
    }

    /// Closes the inner channel stream.
    pub async fn close(&self) -> SftpResult<()> {
        self.session.close_session()
    }

    /// Whether the transport has terminated or closure has been requested.
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }

    /// Attempts to open a file in read-only mode.
    pub async fn open<T: Into<String>>(&self, filename: T) -> SftpResult<File> {
        self.open_with_flags(filename, OpenFlags::READ).await
    }

    /// Opens a file in write-only mode.
    ///
    /// This function will create a file if it does not exist, and will truncate it if it does.
    pub async fn create<T: Into<String>>(&self, filename: T) -> SftpResult<File> {
        self.open_with_flags(
            filename,
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
        )
        .await
    }

    /// Attempts to open or create the file in the specified mode
    pub async fn open_with_flags<T: Into<String>>(
        &self,
        filename: T,
        flags: OpenFlags,
    ) -> SftpResult<File> {
        self.open_with_flags_and_attributes(filename, flags, FileAttributes::empty())
            .await
    }

    /// Attempts to open or create the file in the specified mode and with specified file attributes
    pub async fn open_with_flags_and_attributes<T: Into<String>>(
        &self,
        filename: T,
        flags: OpenFlags,
        attributes: FileAttributes,
    ) -> SftpResult<File> {
        let handle = self.session.open(filename, flags, attributes).await?.handle;
        Ok(File::new(self.session.clone(), handle, self.features))
    }

    /// Requests the remote party for the absolute from the relative path.
    pub async fn canonicalize<T: Into<String>>(&self, path: T) -> SftpResult<String> {
        let name = self.session.realpath(path).await?;
        match name.files.first() {
            Some(file) => Ok(file.filename.to_owned()),
            None => Err(Error::UnexpectedBehavior("no file".to_owned())),
        }
    }

    /// Creates a new empty directory.
    pub async fn create_dir<T: Into<String>>(&self, path: T) -> SftpResult<()> {
        self.session
            .mkdir(path, FileAttributes::empty())
            .await
            .map(|_| ())
    }

    /// Reads the contents of a file located at the specified path to the end.
    pub async fn read<P: Into<String>>(&self, path: P) -> SftpResult<Vec<u8>> {
        let mut file = self.open(path).await?;
        let mut buffer = Vec::new();

        file.read_to_end(&mut buffer).await?;
        file.close().await?;

        Ok(buffer)
    }

    /// Writes the contents to a file whose path is specified.
    pub async fn write<P: Into<String>>(&self, path: P, data: &[u8]) -> SftpResult<()> {
        let mut file = self.open_with_flags(path, OpenFlags::WRITE).await?;
        file.write_all(data).await?;
        file.close().await?;
        Ok(())
    }

    /// Checks a file or folder exists at the specified path
    pub async fn try_exists<P: Into<String>>(&self, path: P) -> SftpResult<bool> {
        match self.metadata(path).await {
            Ok(_) => Ok(true),
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Returns an iterator over the entries within a directory.
    pub async fn read_dir<P: Into<String>>(&self, path: P) -> SftpResult<ReadDir> {
        self.read_dir_while(path, || true).await
    }

    /// Finish the current RPC before cancelling a superseded listing. In
    /// particular, dropping OPENDIR would lose the handle needed by CLOSE.
    pub async fn read_dir_while<P: Into<String>>(
        &self,
        path: P,
        current: impl Fn() -> bool,
    ) -> SftpResult<ReadDir> {
        let path: String = path.into();
        let parent = Arc::from(path.as_str());
        if !current() {
            return Err(Error::IO("directory request superseded".into()));
        }
        let handle = self.session.opendir(path).await?.handle;
        let mut files = Vec::new();

        loop {
            if !current() {
                self.session.close(handle).await?;
                return Err(Error::IO("directory request superseded".into()));
            }
            match self.session.readdir(handle.as_str()).await {
                Ok(name) => {
                    append_name_files(&mut files, name.files);
                }
                Err(Error::Status(status)) if status.status_code == StatusCode::Eof => break,
                Err(err) => {
                    // `read_dir` owns the directory handle once opendir
                    // succeeds. Preserve the original read error, but still
                    // ask the server to close the handle so large failed
                    // listings do not leak remote/server-side handles.
                    let _ = self.session.close(handle).await;
                    return Err(err);
                }
            }
        }

        self.session.close(handle).await?;

        Ok(ReadDir {
            parent,
            entries: files.into(),
        })
    }

    /// Reads a symbolic link, returning the file that the link points to.
    pub async fn read_link<P: Into<String>>(&self, path: P) -> SftpResult<String> {
        let name = self.session.readlink(path).await?;
        match name.files.first() {
            Some(file) => Ok(file.filename.to_owned()),
            None => Err(Error::UnexpectedBehavior("no file".to_owned())),
        }
    }

    /// Removes the specified folder.
    pub async fn remove_dir<P: Into<String>>(&self, path: P) -> SftpResult<()> {
        self.session.rmdir(path).await.map(|_| ())
    }

    /// Removes the specified file.
    pub async fn remove_file<T: Into<String>>(&self, filename: T) -> SftpResult<()> {
        self.session.remove(filename).await.map(|_| ())
    }

    /// Rename a file or directory to a new name.
    pub async fn rename<O, N>(&self, oldpath: O, newpath: N) -> SftpResult<()>
    where
        O: Into<String>,
        N: Into<String>,
    {
        self.session.rename(oldpath, newpath).await.map(|_| ())
    }

    /// Returns false only when the server does not support atomic replacement.
    pub async fn posix_rename(&self, oldpath: &str, newpath: &str) -> SftpResult<bool> {
        if !self.features.posix_rename {
            return Ok(false);
        }
        let data = extensions::HardlinkExtension {
            oldpath: oldpath.to_owned(),
            newpath: newpath.to_owned(),
        }
        .try_into()?;
        match self
            .session
            .extended("posix-rename@openssh.com", data)
            .await?
        {
            crate::protocol::Packet::Status(status) => match status.status_code {
                StatusCode::Ok => Ok(true),
                StatusCode::OpUnsupported => Ok(false),
                _ => Err(Error::Status(status)),
            },
            _ => Err(Error::UnexpectedPacket),
        }
    }

    /// Creates a symlink of the specified target.
    pub async fn symlink<P, T>(&self, path: P, target: T) -> SftpResult<()>
    where
        P: Into<String>,
        T: Into<String>,
    {
        self.session.symlink(path, target).await.map(|_| ())
    }

    /// Queries metadata about the remote file.
    pub async fn metadata<P: Into<String>>(&self, path: P) -> SftpResult<Metadata> {
        Ok(self.session.stat(path).await?.attrs)
    }

    /// Sets metadata for a remote file.
    pub async fn set_metadata<P: Into<String>>(
        &self,
        path: P,
        metadata: Metadata,
    ) -> Result<(), Error> {
        self.session.setstat(path, metadata).await.map(|_| ())
    }

    pub async fn symlink_metadata<P: Into<String>>(&self, path: P) -> SftpResult<Metadata> {
        Ok(self.session.lstat(path).await?.attrs)
    }

    pub async fn hardlink<O, N>(&self, oldpath: O, newpath: N) -> SftpResult<bool>
    where
        O: Into<String>,
        N: Into<String>,
    {
        if !self.features.hardlink {
            return Ok(false);
        }

        self.session.hardlink(oldpath, newpath).await.map(|_| true)
    }

    /// Performs a statvfs on the remote file system path.
    /// Returns `Ok(None)` if the remote SFTP server does not support `statvfs@openssh.com` extension v2.
    pub async fn fs_info<P: Into<String>>(&self, path: P) -> SftpResult<Option<Statvfs>> {
        if !self.features.statvfs {
            return Ok(None);
        }

        self.session.statvfs(path).await.map(Some)
    }

    /// Expands a `~`/`~user`-prefixed or relative path on the server.
    /// Returns `Ok(None)` when the server does not advertise the extension.
    pub async fn expand_path<P: Into<String>>(&self, path: P) -> SftpResult<Option<String>> {
        if !self.features.expand_path {
            return Ok(None);
        }
        let name = self.session.expand_path(path).await?;
        match name.files.first() {
            Some(file) => Ok(Some(file.filename.to_owned())),
            None => Err(Error::UnexpectedBehavior("no file".to_owned())),
        }
    }
}

fn append_name_files(files: &mut Vec<(String, Metadata)>, batch: Vec<SftpNameFile>) {
    // Keep the server-provided readdir order and append batches linearly.
    // Rebuilding `new_batch.chain(files).collect()` on every packet becomes
    // quadratic for large directories.
    files.extend(batch.into_iter().map(|file| (file.filename, file.attrs)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn owned_session_propagates_close_errors_and_negotiates_path_expansion() {
        use crate::protocol::{Handle, Name, Packet, Status, Version};
        use bytes::Bytes;
        use tokio::io::AsyncWriteExt;

        struct Writer(tokio::io::WriteHalf<tokio::io::DuplexStream>);
        impl OwnedSftpWriter for Writer {
            async fn write_owned(&mut self, data: Bytes) -> std::io::Result<()> {
                self.0.write_all(&data).await
            }
            async fn shutdown(&mut self) -> std::io::Result<()> {
                self.0.shutdown().await
            }
        }

        let (client, mut server) = tokio::io::duplex(4096);
        let peer = tokio::spawn(async move {
            for step in 0..6 {
                let mut bytes = crate::utils::read_packet(&mut server, 4096).await.unwrap();
                let request = Packet::try_from(&mut bytes).unwrap();
                let response = match (step, request) {
                    (0, Packet::Init(_)) => Packet::Version(Version {
                        version: 3,
                        extensions: [(extensions::EXPAND_PATH.to_string(), "1".to_string())].into(),
                    }),
                    (1, Packet::Open(open)) => {
                        assert_eq!(open.filename, "config.txt");
                        assert_eq!(
                            crate::ser::to_bytes(&open.attrs).unwrap().as_ref(),
                            &[0, 0, 0, 0]
                        );
                        Packet::Handle(Handle {
                            id: open.id,
                            handle: "file".into(),
                        })
                    }
                    (2, Packet::Write(write)) => {
                        assert_eq!(
                            (write.handle.as_str(), write.offset, write.data.as_slice()),
                            ("file", 0, b"new content".as_slice())
                        );
                        Packet::status(write.id, StatusCode::Ok, "", "")
                    }
                    (3, Packet::Close(close)) => Packet::Status(Status {
                        id: close.id,
                        status_code: StatusCode::Failure,
                        error_message: "close rejected".into(),
                        language_tag: String::new(),
                    }),
                    // A failed explicit CLOSE must still leave drop cleanup enabled.
                    (4, Packet::Close(close)) => {
                        assert_eq!(close.handle, "file");
                        Packet::status(close.id, StatusCode::Ok, "", "")
                    }
                    (5, Packet::Extended(extended)) => {
                        assert_eq!(extended.request, extensions::EXPAND_PATH);
                        assert_eq!(extended.data.as_slice(), b"\x00\x00\x00\x07~/notes");
                        Packet::Name(Name {
                            id: extended.id,
                            files: vec![named_file("/home/user/notes")],
                        })
                    }
                    (_, packet) => panic!("unexpected packet at step {step}: {packet:?}"),
                };
                server
                    .write_all(&Bytes::try_from(response).unwrap())
                    .await
                    .unwrap();
            }
        });
        let (reader, writer) = tokio::io::split(client);
        let session = SftpSession::new_owned(reader, Writer(writer))
            .await
            .unwrap();
        let error = session
            .write("config.txt", b"new content")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("close rejected"));
        assert_eq!(
            session.expand_path("~/notes").await.unwrap().as_deref(),
            Some("/home/user/notes")
        );
        peer.await.unwrap();
    }

    impl SftpSession {
        fn for_test_with_limits(limits: Option<Limits>, max_packet_len: u32) -> Self {
            let stream = tokio::io::duplex(64).0;
            Self {
                session: Arc::new(RawSftpSession::new(stream)),
                features: Features {
                    posix_rename: false,
                    hardlink: false,
                    fsync: false,
                    statvfs: false,
                    expand_path: false,
                    limits,
                    max_concurrent_writes: 8,
                    max_packet_len,
                },
            }
        }
    }

    fn named_file(filename: &str) -> SftpNameFile {
        SftpNameFile {
            filename: filename.to_owned(),
            longname: String::new(),
            attrs: FileAttributes::empty(),
        }
    }

    #[test]
    fn read_dir_accumulates_batches_in_server_order() {
        let mut files = Vec::new();

        append_name_files(&mut files, vec![named_file("a"), named_file("b")]);
        append_name_files(&mut files, vec![named_file("c")]);

        let filenames = files
            .into_iter()
            .map(|(filename, _attrs)| filename)
            .collect::<Vec<_>>();
        assert_eq!(filenames, ["a", "b", "c"]);
    }

    #[tokio::test]
    async fn session_exposes_advertised_capacity_hints() {
        let limits = Limits {
            packet_len: Some(65_536),
            read_len: Some(32_768),
            write_len: Some(32_768),
            open_handles: Some(128),
        };
        let session = SftpSession::for_test_with_limits(Some(limits), 65_536);

        let exposed = session
            .advertised_limits()
            .expect("limits should be exposed");
        assert_eq!(exposed.packet_len, Some(65_536));
        assert_eq!(exposed.read_len, Some(32_768));
        assert_eq!(exposed.write_len, Some(32_768));
        assert_eq!(exposed.open_handles, Some(128));
        assert_eq!(session.negotiated_packet_len(), 65_536);
        assert_eq!(session.advertised_open_handle_limit(), Some(128));
    }

    #[tokio::test]
    async fn session_capacity_hints_are_empty_without_limits_extension() {
        let session = SftpSession::for_test_with_limits(None, 262_144);

        assert!(session.advertised_limits().is_none());
        assert_eq!(session.negotiated_packet_len(), 262_144);
        assert_eq!(session.advertised_open_handle_limit(), None);
    }
}
