use std::path::Path;

use crate::{LocalArchiveEntry, LocalArchiveInfo};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveEntryOutcome {
    Completed(u64),
    Skipped,
    Failed,
}

#[cfg(not(target_family = "wasm"))]
fn report_failure<T, E>(
    result: Result<T, E>,
    path: &Path,
    progress: &mut impl FnMut(&Path, ArchiveEntryOutcome),
) -> Result<T, E> {
    if result.is_err() {
        progress(path, ArchiveEntryOutcome::Failed);
    }
    result
}

pub fn can_extract_archive(file_name: &str) -> bool {
    file_name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip"))
}

#[cfg(not(target_family = "wasm"))]
pub fn compress_local_files(
    files: &[String],
    archive_path: &str,
    progress: &mut impl FnMut(&Path, ArchiveEntryOutcome),
) -> Result<(), String> {
    use std::fs::File;
    use walkdir::WalkDir;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    let archive_path = Path::new(archive_path);
    if let Some(parent) = archive_path.parent() {
        report_failure(std::fs::create_dir_all(parent), archive_path, progress)
            .map_err(|error| format!("Failed to create directory: {error}"))?;
    }
    let file = report_failure(File::create(archive_path), archive_path, progress)
        .map_err(|error| format!("Failed to create archive: {error}"))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o755);

    for file_path in files {
        let path = Path::new(file_path);
        if !path.exists() {
            progress(path, ArchiveEntryOutcome::Skipped);
            continue;
        }
        let base_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file");
        if path.is_dir() {
            for entry in WalkDir::new(path) {
                let entry = entry.map_err(|error| {
                    progress(error.path().unwrap_or(path), ArchiveEntryOutcome::Failed);
                    format!("Failed to read directory: {error}")
                })?;
                let entry_path = entry.path();
                if entry.file_type().is_symlink() {
                    progress(entry_path, ArchiveEntryOutcome::Skipped);
                    continue;
                }
                let relative_path = entry_path
                    .strip_prefix(path.parent().unwrap_or(path))
                    .map_err(|error| {
                        progress(entry_path, ArchiveEntryOutcome::Failed);
                        format!("Failed to calculate relative path: {error}")
                    })?;
                let name = relative_path.to_string_lossy();
                if entry_path.is_dir() {
                    let dir_name = if name.ends_with('/') {
                        name.to_string()
                    } else {
                        format!("{name}/")
                    };
                    report_failure(zip.add_directory(&dir_name, options), entry_path, progress)
                        .map_err(|error| format!("Failed to add directory: {error}"))?;
                    progress(entry_path, ArchiveEntryOutcome::Completed(0));
                } else {
                    report_failure(
                        zip.start_file(name.to_string(), options),
                        entry_path,
                        progress,
                    )
                    .map_err(|error| format!("Failed to add file: {error}"))?;
                    let mut input = report_failure(File::open(entry_path), entry_path, progress)
                        .map_err(|error| format!("Failed to open file: {error}"))?;
                    let bytes =
                        report_failure(std::io::copy(&mut input, &mut zip), entry_path, progress)
                            .map_err(|error| format!("Failed to write file: {error}"))?;
                    progress(entry_path, ArchiveEntryOutcome::Completed(bytes));
                }
            }
        } else {
            report_failure(zip.start_file(base_name, options), path, progress)
                .map_err(|error| format!("Failed to add file: {error}"))?;
            let mut input = report_failure(File::open(path), path, progress)
                .map_err(|error| format!("Failed to open file: {error}"))?;
            let bytes = report_failure(std::io::copy(&mut input, &mut zip), path, progress)
                .map_err(|error| format!("Failed to write file: {error}"))?;
            progress(path, ArchiveEntryOutcome::Completed(bytes));
        }
    }
    report_failure(zip.finish(), archive_path, progress)
        .map_err(|error| format!("Failed to finalize archive: {error}"))?;
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
pub fn extract_local_archive(
    archive_path: &str,
    dest_path: &str,
    progress: &mut impl FnMut(&Path, ArchiveEntryOutcome),
) -> Result<(), String> {
    use std::fs::File;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use zip::ZipArchive;

    let archive_path = Path::new(archive_path);
    let dest_path = Path::new(dest_path);
    report_failure(std::fs::create_dir_all(dest_path), dest_path, progress)
        .map_err(|error| format!("Failed to create destination directory: {error}"))?;
    let file = report_failure(File::open(archive_path), archive_path, progress)
        .map_err(|error| format!("Failed to open archive: {error}"))?;
    let mut archive = report_failure(ZipArchive::new(file), archive_path, progress)
        .map_err(|error| format!("Failed to read archive: {error}"))?;

    for index in 0..archive.len() {
        let entry_id = format!("archive_entry_index={index}");
        let mut file = report_failure(archive.by_index(index), Path::new(&entry_id), progress)
            .map_err(|error| format!("Failed to read entry: {error}"))?;
        let outpath = match file.enclosed_name() {
            Some(path) => dest_path.join(path),
            None => {
                progress(Path::new(&entry_id), ArchiveEntryOutcome::Skipped);
                continue;
            }
        };
        if file.is_dir() {
            report_failure(std::fs::create_dir_all(&outpath), &outpath, progress)
                .map_err(|error| format!("Failed to create directory: {error}"))?;
            progress(&outpath, ArchiveEntryOutcome::Completed(0));
        } else {
            let parent = outpath.parent().unwrap_or(dest_path);
            if !parent.exists() {
                report_failure(std::fs::create_dir_all(parent), &outpath, progress)
                    .map_err(|error| format!("Failed to create directory: {error}"))?;
            }
            let create_error = |error: std::io::Error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    format!("Refusing to overwrite existing file: {}", outpath.display())
                } else {
                    format!("Failed to create file: {error}")
                }
            };
            // A CRC error can arrive after the last payload byte. Only publish
            // complete entries, without replacing a file created during the copy.
            let extract = (|| {
                if outpath.try_exists().map_err(create_error)? {
                    return Err(create_error(std::io::ErrorKind::AlreadyExists.into()));
                }
                let builder = &mut tempfile::Builder::new();
                #[cfg(unix)]
                if file.unix_mode().is_none() {
                    // Honor the default ACL or process umask as for a new file.
                    builder.permissions(std::fs::Permissions::from_mode(0o666));
                }
                let mut temp = builder.tempfile_in(parent).map_err(create_error)?;
                let bytes = std::io::copy(&mut file, temp.as_file_mut())
                    .map_err(|error| format!("Failed to write file: {error}"))?;
                temp.persist_noclobber(&outpath)
                    .map_err(|error| create_error(error.error))?;
                Ok(bytes)
            })();
            let bytes = report_failure(extract, &outpath, progress)?;
            progress(&outpath, ArchiveEntryOutcome::Completed(bytes));
        }
        #[cfg(unix)]
        {
            if let Some(mode) = file.unix_mode() {
                std::fs::set_permissions(&outpath, std::fs::Permissions::from_mode(mode)).ok();
            }
        }
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
pub fn list_local_archive_contents(path: &str) -> Result<LocalArchiveInfo, String> {
    use std::fs::File;

    let file = File::open(path).map_err(|error| format!("Failed to open archive: {error}"))?;
    list_archive_contents(file)
}

const MAX_PREVIEW_ENTRIES: usize = 100_000;
const PREVIEW_DIRECTORY_BUDGET: u64 = 32 * 1024 * 1024;

/// ZipArchive allocates the directory before exposing len(). Check the declared
/// budget first, including ZIP64, and still enforce actual entries below.
fn check_preview_directory(
    source: &mut (impl std::io::Read + std::io::Seek),
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, SeekFrom};
    let size = source.seek(SeekFrom::End(0))?;
    let len = size.min(u16::MAX as u64 + 22 + 20);
    source.seek(SeekFrom::Start(size - len))?;
    let mut tail = vec![0; len as usize];
    source.read_exact(&mut tail)?;
    let invalid = || Error::new(ErrorKind::InvalidData, "Invalid archive directory");
    let pos = tail
        .windows(22)
        .enumerate()
        .rev()
        .find_map(|(i, part)| {
            (part.starts_with(b"PK\x05\x06")
                && i + 22 + u16::from_le_bytes([part[20], part[21]]) as usize == tail.len())
            .then_some(i)
        })
        .ok_or_else(invalid)?;
    let end = &tail[pos..];
    let mut entries = u16::from_le_bytes([end[10], end[11]]) as u64;
    let mut bytes = u32::from_le_bytes(end[12..16].try_into().unwrap()) as u64;
    if pos >= 20 && &tail[pos - 20..pos - 16] == b"PK\x06\x07" {
        let offset = u64::from_le_bytes(tail[pos - 12..pos - 4].try_into().unwrap());
        source.seek(SeekFrom::Start(offset))?;
        let mut record = [0; 56];
        source.read_exact(&mut record)?;
        if !record.starts_with(b"PK\x06\x06") {
            return Err(invalid());
        }
        entries = u64::from_le_bytes(record[32..40].try_into().unwrap());
        bytes = u64::from_le_bytes(record[40..48].try_into().unwrap());
    }
    if entries > MAX_PREVIEW_ENTRIES as u64 || bytes > PREVIEW_DIRECTORY_BUDGET {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Archive preview directory limit exceeded",
        ));
    }
    source.rewind()
}

pub fn list_archive_contents(
    mut source: impl std::io::Read + std::io::Seek,
) -> Result<LocalArchiveInfo, String> {
    check_preview_directory(&mut source).map_err(|error| error.to_string())?;
    let mut archive =
        zip::ZipArchive::new(source).map_err(|error| format!("Failed to read archive: {error}"))?;
    const NAME_BUDGET: usize = 16 * 1024 * 1024;
    if archive.len() > MAX_PREVIEW_ENTRIES {
        return Err("Archive preview entry limit exceeded".into());
    }
    let mut remaining = NAME_BUDGET;
    let mut entries = Vec::with_capacity(archive.len());
    let mut total_files = 0;
    let mut total_dirs = 0;
    let mut total_size = 0u64;
    let mut compressed_size = 0u64;

    for index in 0..archive.len() {
        let file = archive
            .by_index_raw(index)
            .map_err(|error| format!("Failed to read entry {index}: {error}"))?;
        remaining = remaining
            .checked_sub(file.name().len())
            .ok_or("Archive preview name limit exceeded")?;
        let name = file.name().to_string();
        let is_dir = file.is_dir();
        let size = file.size();
        let comp_size = file.compressed_size();
        let modified = file.last_modified().map(|dt| {
            [
                dt.year(),
                dt.month() as u16,
                dt.day() as u16,
                dt.hour() as u16,
                dt.minute() as u16,
                dt.second() as u16,
            ]
        });
        if is_dir {
            total_dirs += 1;
        } else {
            total_files += 1;
            total_size = total_size.checked_add(size).ok_or("Invalid ZIP size")?;
            compressed_size = compressed_size
                .checked_add(comp_size)
                .ok_or("Invalid ZIP size")?;
        }
        let display_name = Path::new(&name)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| name.clone());
        entries.push(LocalArchiveEntry {
            name: display_name,
            path: name,
            is_dir,
            size,
            compressed_size: comp_size,
            modified,
        });
    }
    entries.sort_by(|left, right| match (left.is_dir, right.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => left.path.cmp(&right.path),
    });
    Ok(LocalArchiveInfo {
        entries,
        total_files,
        total_dirs,
        total_size,
        compressed_size,
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn extraction_is_offered_only_for_zip_suffixes() {
        for name in ["file.zip", "file.ZIP", ".zip"] {
            assert!(can_extract_archive(name), "{name}");
        }
        for name in [
            "zip",
            "library.jar",
            "file.tar",
            "file.tar.gz",
            "file.tgz",
            "data.gz",
            "data.bz2",
            "file.zip.xz",
            "file.7z",
        ] {
            assert!(!can_extract_archive(name), "{name}");
        }
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "oxideterm-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn compression_reports_written_bytes_and_skipped_source() {
        let root = temp_root("archive");
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("source.txt");
        let missing = root.join("missing.txt");
        let archive = root.join("out.zip");
        std::fs::write(&source, b"test").unwrap();
        let mut events = Vec::new();
        compress_local_files(
            &[
                source.to_string_lossy().into_owned(),
                missing.to_string_lossy().into_owned(),
            ],
            &archive.to_string_lossy(),
            &mut |path, outcome| events.push((path.to_path_buf(), outcome)),
        )
        .unwrap();

        assert_eq!(
            events,
            vec![
                (source, ArchiveEntryOutcome::Completed(4)),
                (missing, ArchiveEntryOutcome::Skipped)
            ]
        );
        let info = list_local_archive_contents(archive.to_str().unwrap()).unwrap();
        assert_eq!(info.entries[0].path, "source.txt");
        assert_eq!(info.total_size, 4);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
        let mut content = String::new();
        zip.by_name("source.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "test");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn damaged_archive_entry_does_not_block_retry() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("input.zip");
        let destination = root.path().join("destination");
        let output = destination.join("item.txt");
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("item.txt", options).unwrap();
        let payload = b"intact";
        zip.write_all(payload).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        // Corrupt the stored payload, leaving the expected CRC unchanged.
        let mut broken = bytes.clone();
        let pos = broken
            .windows(payload.len())
            .position(|w| w == payload)
            .unwrap();
        broken[pos] ^= 1;
        std::fs::write(&archive, broken).unwrap();
        let mut events = Vec::new();
        let mut extract = || {
            extract_local_archive(
                &archive.to_string_lossy(),
                &destination.to_string_lossy(),
                &mut |path, outcome| events.push((path.to_path_buf(), outcome)),
            )
        };
        assert!(extract().is_err());
        assert!(std::fs::read_dir(&destination).unwrap().next().is_none());
        std::fs::write(&archive, bytes).unwrap();
        extract().unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), payload);
        assert_eq!(
            events,
            [
                (output.clone(), ArchiveEntryOutcome::Failed),
                (output, ArchiveEntryOutcome::Completed(payload.len() as u64)),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn extraction_preserves_default_and_explicit_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("input.zip");
        let dest = root.path().join("destination");
        std::fs::create_dir(&dest).unwrap();
        std::fs::File::create(dest.join("reference")).unwrap();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("plain", options).unwrap();
        zip.start_file("script", options.unix_permissions(0o700))
            .unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        // ZipWriter supplies a default mode. Clear the four external attribute
        // bytes at offset 38 in the first central directory header to omit it.
        let mut reader = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        let header = reader.by_name("plain").unwrap().central_header_start() as usize;
        bytes[header + 38..header + 42].fill(0);
        std::fs::write(&archive, bytes).unwrap();

        extract_local_archive(
            &archive.to_string_lossy(),
            &dest.to_string_lossy(),
            &mut |_, _| {},
        )
        .unwrap();
        let mode = |name: &str| {
            let metadata = std::fs::metadata(dest.join(name)).unwrap();
            metadata.permissions().mode() & 0o777
        };
        assert_eq!(mode("plain"), mode("reference"));
        assert_eq!(mode("script"), 0o700);
    }

    #[test]
    fn extraction_reports_completed_and_failed_entries_without_overwriting() {
        let root = temp_root("extract");
        let destination = root.join("destination");
        std::fs::create_dir_all(&destination).unwrap();
        let archive = root.join("input.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("first.txt", options).unwrap();
        zip.write_all(b"new").unwrap();
        zip.start_file("second.txt", options).unwrap();
        zip.write_all(b"archive").unwrap();
        zip.finish().unwrap();
        std::fs::write(destination.join("second.txt"), b"existing").unwrap();

        let mut events = Vec::new();
        let result = extract_local_archive(
            &archive.to_string_lossy(),
            &destination.to_string_lossy(),
            &mut |path, outcome| events.push((path.to_path_buf(), outcome)),
        );
        assert!(result.is_err());
        assert_eq!(
            events,
            vec![
                (
                    destination.join("first.txt"),
                    ArchiveEntryOutcome::Completed(3)
                ),
                (destination.join("second.txt"), ArchiveEntryOutcome::Failed),
            ]
        );
        assert_eq!(
            std::fs::read(destination.join("first.txt")).unwrap(),
            b"new"
        );
        assert_eq!(
            std::fs::read(destination.join("second.txt")).unwrap(),
            b"existing"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
