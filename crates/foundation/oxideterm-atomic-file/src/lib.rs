// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Durable atomic file replacement primitives without business-layer dependencies.

mod platform;
mod temporary;

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

use temporary::{create_temporary_file, parent_directory};

/// The destination has changed. A directory sync failure affects durability,
/// not which contents are visible. Commit in-memory state before propagating it.
#[must_use = "report the parent directory sync result after committing the new state"]
#[derive(Debug)]
pub struct Published(io::Result<()>);

impl Published {
    pub fn into_result(self) -> io::Result<()> {
        self.0
    }
}

/// An outer error means the destination was not replaced.
pub fn publish(path: &Path, contents: &[u8]) -> io::Result<Published> {
    publish_stream(path, |file| file.write_all(contents))
}

/// Like `publish`, but allows the writer to set permissions before writing.
pub fn publish_stream(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<Published> {
    write_stream_and_replace(path, write, || Ok(()))
}

/// Writes `contents` durably and atomically replaces `path`.
pub fn durable_write(path: &Path, contents: &[u8]) -> io::Result<()> {
    publish(path, contents)?.into_result()
}

/// Writes `contents` durably, then invokes `before_replace` immediately before replacement.
///
/// The callback is intentionally narrow so callers can preserve fault-injection semantics
/// without exposing temporary paths or platform replacement details.
pub fn durable_write_with_before_replace<F>(
    path: &Path,
    contents: &[u8],
    before_replace: F,
) -> io::Result<()>
where
    F: FnOnce() -> io::Result<()>,
{
    write_stream_and_replace(path, |file| file.write_all(contents), before_replace)?.into_result()
}

/// Streams contents into a private temporary file before durable atomic replacement.
pub fn durable_write_stream(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    publish_stream(path, write)?.into_result()
}

fn write_stream_and_replace(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
    before_replace: impl FnOnce() -> io::Result<()>,
) -> io::Result<Published> {
    let parent = parent_directory(path);
    fs::create_dir_all(parent)?;
    let (temporary_path, mut temporary_file) = create_temporary_file(parent, path)?;

    // The destination remains unchanged until all temporary contents are durable.
    let write_result = (|| {
        write(&mut temporary_file)?;
        temporary_file.flush()?;
        temporary_file.sync_all()?;
        drop(temporary_file);
        before_replace()?;
        replace_and_sync_parent(&temporary_path, path, parent)
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    write_result
}

/// Durably replaces `destination` with an existing file from the same directory.
pub fn durable_replace(source: &Path, destination: &Path) -> io::Result<()> {
    let destination_parent = replacement_parent(source, destination)?;
    // Sync the caller-provided source before making it visible at the destination.
    // FlushFileBuffers requires write access on Windows, even for an already-written source.
    OpenOptions::new()
        .read(true)
        .write(cfg!(windows))
        .open(source)?
        .sync_all()?;
    replace_and_sync_parent(source, destination, destination_parent)?.into_result()
}

/// Publishes a staged sibling and syncs the parent directory. The caller must
/// have flushed and synced the final contents on the writing handle. Use
/// `durable_replace` when the source was not synced by the caller.
pub fn replace_synced(source: &Path, destination: &Path) -> io::Result<()> {
    let parent = replacement_parent(source, destination)?;
    replace_and_sync_parent(source, destination, parent)?.into_result()
}

fn replacement_parent<'a>(source: &Path, destination: &'a Path) -> io::Result<&'a Path> {
    let parent = parent_directory(destination);
    if parent_directory(source) != parent {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "durable replacement requires source and destination in the same directory",
        ));
    }
    Ok(parent)
}

/// Removes `path` if present and durably records the directory entry change.
pub fn durable_remove(path: &Path) -> io::Result<()> {
    publish_removal(path)?.into_result()
}

/// On success the path is absent, even if syncing its parent subsequently failed.
pub fn publish_removal(path: &Path) -> io::Result<Published> {
    match fs::remove_file(path) {
        Ok(()) => Ok(Published(platform::sync_directory(parent_directory(path)))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Published(Ok(()))),
        Err(error) => Err(error),
    }
}

/// Persists a batch of directory-entry changes with the platform's required handle flags.
pub fn sync_directory(directory: &Path) -> io::Result<()> {
    platform::sync_directory(directory)
}

fn replace_and_sync_parent(
    source: &Path,
    destination: &Path,
    parent: &Path,
) -> io::Result<Published> {
    platform::atomic_replace(source, destination)?;
    Ok(Published(platform::sync_directory(parent)))
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use super::*;

    #[test]
    fn durable_file_lifecycle_preserves_contents_on_failure_and_cleans_up() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("state.json");

        durable_write(&path, b"old").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old");

        durable_write(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let error = durable_write_with_before_replace(&path, b"uncommitted", || {
            Err(io::Error::other("injected failure"))
        })
        .unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        let error = durable_write_stream(&path, |writer| {
            writer.write_all(b"partial")?;
            Err(io::Error::other("stream failed"))
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        durable_remove(&path).unwrap();
        durable_remove(&path).unwrap();

        #[cfg(unix)]
        {
            let long = directory.path().join("x".repeat(255));
            durable_write(&long, b"long filename").unwrap();
            assert_eq!(fs::read(&long).unwrap(), b"long filename");

            // Inject a real directory-open failure after the sibling rename.
            let staged = directory.path().join("staged");
            fs::write(&staged, b"published").unwrap();
            let published =
                replace_and_sync_parent(&staged, &long, &directory.path().join("absent")).unwrap();
            assert_eq!(
                published.into_result().unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
            assert_eq!(fs::read(&long).unwrap(), b"published");
        }
        assert!(!path.exists());
    }

    #[test]
    fn durable_replace_requires_one_directory() {
        let directory = tempfile::tempdir().unwrap();
        let other_directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.tmp");
        let destination = other_directory.path().join("state.json");
        fs::write(&source, b"state").unwrap();

        let error = durable_replace(&source, &destination).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            replace_synced(&source, &destination).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(source.exists());
        assert!(!destination.exists());
    }

    #[test]
    fn durable_replace_moves_source_over_destination() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.tmp");
        let destination = directory.path().join("state.json");
        fs::write(&source, b"new").unwrap();
        fs::write(&destination, b"old").unwrap();

        durable_replace(&source, &destination).unwrap();

        assert!(!source.exists());
        assert_eq!(fs::read(destination).unwrap(), b"new");
    }
}
