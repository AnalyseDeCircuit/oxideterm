// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use sha2::{Digest, Sha256};

// A recursive batch must not hold one open descriptor per file.
pub(super) struct Source {
    path: PathBuf,
    file: Option<File>,
    remaining: u64,
}

impl Seek for Source {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let mut file = File::open(&self.path)?;
        let length = file.metadata()?.len();
        if length != self.remaining {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let offset = file.seek(pos)?;
        self.remaining = length
            .checked_sub(offset)
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        self.file = (self.remaining > 0).then_some(file);
        Ok(offset)
    }
}

impl Read for Source {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let Some(file) = &mut self.file else {
            return Ok(0);
        };
        let n = file.read(out)?;
        self.remaining = self.remaining.saturating_sub(n as u64);
        if self.remaining == 0 {
            self.file = None;
        }
        Ok(n)
    }
}

fn fingerprint(path: &Path, transfer: &ModemTransfer) -> Result<String, ModemWorkerError> {
    let mut reader = File::open(path).map_err(failed)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 32768];
    loop {
        if transfer.is_stopped() {
            return Err(ModemWorkerError::Cancelled);
        }
        let n = reader.read(&mut buf).map_err(failed)?;
        if n == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&buf[..n]);
    }
}

pub(super) fn upload_entries(
    job: &ModemWorkerJob,
    paths: &[PathBuf],
    config: &KermitConfig,
    event_tx: &std::sync::mpsc::Sender<ModemWorkerEvent>,
) -> Result<Vec<KermitSendStreamEntry<ProgressReader<Source>>>, ModemWorkerError> {
    let mut pending = Vec::new();
    for path in paths.iter().rev() {
        pending.push((path.clone(), local_file_name(path)?));
    }
    let mut entries = Vec::new();
    while let Some((path, file_name)) = pending.pop() {
        if job.transfer.is_stopped() {
            return Err(ModemWorkerError::Cancelled);
        }
        let metadata = std::fs::symlink_metadata(&path).map_err(failed)?;
        if metadata.is_dir() && config.recursive {
            let mut children = Vec::new();
            for entry in std::fs::read_dir(&path).map_err(failed)? {
                if job.transfer.is_stopped() {
                    return Err(ModemWorkerError::Cancelled);
                }
                children.push(entry.map_err(failed)?.path());
            }
            children.sort_unstable();
            for child in children.into_iter().rev() {
                let leaf = local_file_name(&child)?;
                pending.push((child, format!("{file_name}/{leaf}")));
            }
            continue;
        }
        // Do not follow a link out of a selected directory or read a device/FIFO.
        if !metadata.is_file() {
            return Err(ModemWorkerError::Failed(ModemFailure::FileIo));
        }
        let file_size = metadata.len();
        let identity = (config.request_resume
            && config.enable_attributes
            && config.enable_resend
            && config.mode == KermitTransferMode::Binary
            && file_size > 0)
            .then(|| fingerprint(&path, &job.transfer))
            .transpose()?;
        #[cfg(unix)]
        let permissions = {
            use std::os::unix::fs::PermissionsExt;
            Some(metadata.permissions().mode() & 0o777)
        };
        #[cfg(not(unix))]
        let permissions = None;
        let reader = ProgressReader::new(
            Source {
                path,
                remaining: file_size,
                file: None,
            },
            Some(file_name.clone()),
            file_size,
            event_tx.clone(),
            job.payload_bytes.clone(),
        );
        entries.push(KermitSendStreamEntry {
            file_name,
            file_size,
            identity,
            permissions,
            reader,
            mode: config.mode,
            mtime_utc: metadata
                .modified()
                .ok()
                .map(|mtime| {
                    chrono::DateTime::<chrono::Utc>::from(mtime)
                        .format("%Y%m%d %H:%M:%S")
                        .to_string()
                })
                .filter(|s| s.len() == 17),
        });
    }
    if entries.is_empty() {
        return Err(ModemWorkerError::Failed(ModemFailure::FileIo));
    }
    Ok(entries)
}

pub(super) fn download_parent(root: &Path, name: &str) -> Result<PathBuf, ModemTransferError> {
    let mut parent = root.to_owned();
    let Some((relative, _)) = name.rsplit_once('/') else {
        return Ok(parent);
    };
    for segment in relative.split('/') {
        if matches!(segment, "" | "." | "..")
            || segment.contains([':', '\\'])
            || segment.ends_with(['.', ' '])
        {
            return Err(ModemError::InvalidFileName.into());
        }
        parent.push(segment);
        match std::fs::create_dir(&parent) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        let meta = std::fs::symlink_metadata(&parent)?;
        if !meta.is_dir() || meta.is_symlink() {
            return Err(ModemError::InvalidFileName.into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(ModemError::InvalidFileName.into());
            }
        }
    }
    Ok(parent)
}
