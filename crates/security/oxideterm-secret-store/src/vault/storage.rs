use std::{fs, io, path::Path};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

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

// Compare the canonical stream under the sibling lock. The usual write needs
// neither a second envelope nor another decode of the encrypted payload.
fn matches_disk(path: &Path, expected: &Envelope) -> Result<bool, VaultError> {
    use std::io::{BufRead, BufReader, Write};

    struct Compare(BufReader<fs::File>);
    impl Write for Compare {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let input = self.0.fill_buf()?;
            let n = input.len().min(bytes.len());
            if (n == 0 && !bytes.is_empty()) || input[..n] != bytes[..n] {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.0.consume(n);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut disk = Compare(BufReader::new(fs::File::open(path).map_err(
        |err| match err.kind() {
            io::ErrorKind::NotFound => VaultError::Missing,
            _ => err.into(),
        },
    )?));
    if serde_json::to_writer(&mut disk, expected).is_ok() && disk.0.fill_buf()?.is_empty() {
        return Ok(true);
    }
    // Older writers may differ in whitespace or field order. Preserve their
    // semantic comparison and distinguish corruption from another valid write.
    Ok(read(path)? == *expected)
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
                if !matches_disk(path, env)? {
                    return Err(VaultError::ConcurrentChange);
                }
            }
        }
        Ok(Self { _lock: lock })
    }
}

// A failed parent-directory sync can follow a successful rename. In that case
// the caller must publish the new session and retain its KEK, but report the I/O error.
pub(super) use oxideterm_atomic_file::Published;

pub(super) fn write(
    _guard: &WriteGuard,
    path: &Path,
    env: &Envelope,
) -> Result<Published, VaultError> {
    use std::io::{BufWriter, Write};
    let result = oxideterm_atomic_file::publish_stream(path, |file| {
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        let mut writer = BufWriter::new(file);
        serde_json::to_writer(&mut writer, env).map_err(io::Error::other)?;
        writer.flush()
    });
    result.map_err(Into::into)
}
