use std::{fs, io, path::Path};

#[cfg(unix)]
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
};

use super::{VaultError, format::Envelope};

pub(super) fn read(path: &Path) -> Result<Envelope, VaultError> {
    let bytes = fs::read(path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => VaultError::Missing,
        _ => err.into(),
    })?;
    let env: Envelope = serde_json::from_slice(&bytes).map_err(|_| VaultError::Corrupted)?;
    env.validate()?;
    Ok(env)
}

pub(super) struct WriteGuard {
    _lock: fs::File,
}

impl WriteGuard {
    // A stable sibling inode serializes the file and keychain parts of a commit
    // across processes. The vault inode itself changes on every replacement.
    pub fn acquire(path: &Path, previous: Option<&Envelope>) -> Result<Self, VaultError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let mut dir = fs::DirBuilder::new();
            #[cfg(unix)]
            dir.mode(0o700);
            dir.recursive(true).create(parent)?;
        }
        let mut name = path.as_os_str().to_owned();
        name.push(".lock");
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        options.mode(0o600);
        let lock = options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(name)?;
        lock.lock()?;
        match previous {
            None => match fs::symlink_metadata(path) {
                Ok(_) => return Err(VaultError::AlreadyExists),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            },
            Some(env) => {
                if read(path)? != *env {
                    return Err(VaultError::ConcurrentChange);
                }
            }
        }
        Ok(Self { _lock: lock })
    }
}

// A failed parent-directory sync can follow a successful rename. In that case
// the caller must publish the new session and retain its KEK, but report the I/O error.
pub(super) struct Published(pub io::Result<()>);

pub(super) fn write(
    _guard: &WriteGuard,
    path: &Path,
    env: &Envelope,
) -> Result<Published, VaultError> {
    let bytes = serde_json::to_vec(env)?;
    #[cfg(unix)]
    let result = oxideterm_atomic_file::durable_write_stream(path, |file| {
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(&bytes)
    });
    #[cfg(not(unix))]
    let result = oxideterm_atomic_file::durable_write(path, &bytes);
    match result {
        Ok(()) => Ok(Published(Ok(()))),
        Err(e) if fs::read(path).is_ok_and(|current| current == bytes) => Ok(Published(Err(e))),
        Err(e) => Err(e.into()),
    }
}
