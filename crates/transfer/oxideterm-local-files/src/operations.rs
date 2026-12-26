use cap_primitives::fs as cap;
use std::{fs::File, io, path::Path};

pub fn copy_recursively(source: &Path, target: &Path) -> std::io::Result<()> {
    copy_recursively_with_progress(source, target, &mut |_, _| {})
}

pub fn local_operation_unit_count(path: &Path) -> usize {
    if !path.is_dir() {
        return 1;
    }
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.path() != path)
        .count()
        .saturating_add(1)
}

/// Emits one result per object: copied bytes for success, or `None` for the failed path.
pub fn copy_recursively_with_progress(
    source: &Path,
    target: &Path,
    progress: &mut impl FnMut(&Path, Option<u64>),
) -> std::io::Result<()> {
    copy_batch_tree(source, target, &std::cell::Cell::new(1), progress)
}

pub(crate) fn copy_batch_tree(
    source: &Path,
    target: &Path,
    discovered: &std::cell::Cell<usize>,
    progress: &mut impl FnMut(&Path, Option<u64>),
) -> std::io::Result<()> {
    let (parent, name, directory) =
        prepare_copy(source, target).inspect_err(|_| progress(source, None))?;
    copy_tree(source, &parent, &name, directory, discovered, progress)
}

fn prepare_copy(source: &Path, target: &Path) -> io::Result<(File, std::ffi::OsString, bool)> {
    let directory = source.symlink_metadata()?.is_dir();
    let (ancestor, missing) =
        crate::paths::resolve_destination(directory.then_some(source), target)?;
    // Resolve user-selected aliases once. From the filesystem root onward, do
    // not follow a replacement link in any checked component.
    let root = ancestor
        .ancestors()
        .last()
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut parent = cap::open_ambient_dir(root, cap_primitives::ambient_authority())?;
    for component in ancestor.strip_prefix(root).map_err(io::Error::other)? {
        parent = cap::open_dir_nofollow(&parent, Path::new(component))?;
    }
    let mut missing = missing.into_iter();
    let name = missing.next().ok_or(io::ErrorKind::AlreadyExists)?;
    for part in missing.rev() {
        parent = create_directory(&parent, Path::new(&part))?;
    }
    Ok((parent, name, directory))
}

fn create_directory(parent: &File, name: &Path) -> io::Result<File> {
    // Never merge into a directory or link installed after name selection.
    cap::create_dir(parent, name, &cap::DirOptions::new())?;
    cap::open_dir_nofollow(parent, name)
}

fn copy_tree(
    source: &Path,
    parent: &File,
    name: &std::ffi::OsStr,
    directory: bool,
    discovered: &std::cell::Cell<usize>,
    progress: &mut impl FnMut(&Path, Option<u64>),
) -> std::io::Result<()> {
    let name = Path::new(name);
    if !directory {
        let copied = copy_file(source, parent, name).inspect_err(|_| progress(source, None))?;
        progress(source, Some(copied));
        return Ok(());
    }
    let output = create_directory(parent, name).inspect_err(|_| progress(source, None))?;
    // Count children during the only directory read and close the iterator before descending.
    let children = std::fs::read_dir(source)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<io::Result<Vec<_>>>()
        })
        .inspect_err(|_| progress(source, None))?;
    discovered.set(discovered.get().saturating_add(children.len()));
    for child in children {
        let path = source.join(&child);
        let is_dir = path
            .symlink_metadata()
            .inspect_err(|_| progress(&path, None))?
            .is_dir();
        copy_tree(&path, &output, &child, is_dir, discovered, progress)?;
    }
    // Unix permits renaming an open directory. Do not report a successful
    // move fallback (which deletes the source) if our output was displaced.
    #[cfg(unix)]
    verify_output(parent, name, &output).inspect_err(|_| progress(source, None))?;
    progress(source, Some(0));
    Ok(())
}

#[cfg(unix)]
fn verify_output(parent: &File, name: &Path, output: &File) -> io::Result<()> {
    use cap::MetadataExt as _;
    use std::os::unix::fs::MetadataExt as _;
    let current = cap::stat(parent, name, cap::FollowSymlinks::No)?;
    let created = output.metadata()?;
    if (current.dev(), current.ino()) != (created.dev(), created.ino()) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(())
}

fn copy_file(source: &Path, parent: &File, name: &Path) -> io::Result<u64> {
    let input = File::open(source)?;
    let metadata = input.metadata()?;
    if !metadata.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Preserve APFS cloning without reopening the destination by path.
    #[cfg(target_os = "macos")]
    {
        use rustix::{
            fs::{CloneFlags, fclonefileat},
            io::Errno,
        };
        match fclonefileat(&input, parent, name, CloneFlags::empty()) {
            Ok(()) => return Ok(metadata.len()),
            Err(Errno::XDEV | Errno::NOTSUP | Errno::NOSYS) => {}
            Err(err) => return Err(err.into()),
        }
    }
    let mut options = cap::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use cap::OpenOptionsExt;
        use std::os::unix::fs::PermissionsExt;
        options.mode(metadata.permissions().mode());
    }
    let output = cap::open(parent, name, &options)?;
    #[cfg(target_os = "macos")]
    {
        use rustix::fs::{
            CopyfileFlags, copyfile_state_alloc, copyfile_state_free, copyfile_state_get_copied,
            fcopyfile,
        };
        let state = copyfile_state_alloc()?;
        // SAFETY: The freshly allocated state is private to this copy, and is
        // released on both success and failure before returning either result.
        unsafe {
            let bytes = fcopyfile(&input, &output, state, CopyfileFlags::ALL)
                .and_then(|()| copyfile_state_get_copied(state));
            copyfile_state_free(state)?;
            Ok(bytes?)
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let bytes = io::copy(&mut &input, &mut &output)?;
        output.set_permissions(metadata.permissions())?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recursive_copy_reports_completed_file_bytes() {
        let root = std::env::temp_dir().join(format!(
            "oxideterm-copy-audit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = root.join("source");
        let target = root.join("missing/parents/target");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::write(source.join("nested/data.txt"), b"example").unwrap();

        let mut completed = Vec::new();
        copy_recursively_with_progress(&source, &target, &mut |path, bytes| {
            completed.push((path.strip_prefix(&source).unwrap().to_path_buf(), bytes));
        })
        .unwrap();

        assert_eq!(
            std::fs::read(target.join("nested/data.txt")).unwrap(),
            b"example"
        );
        assert!(completed.contains(&(Path::new("nested/data.txt").to_path_buf(), Some(7))));
        assert!(completed.contains(&(Path::new("nested").to_path_buf(), Some(0))));
        let nested = source.join("nested/copy");
        assert_eq!(
            copy_recursively(&source, &nested).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert!(!nested.exists());
        #[cfg(unix)]
        {
            let alias = root.join("alias");
            std::os::unix::fs::symlink(source.join("nested"), &alias).unwrap();
            assert!(copy_recursively(&source, &alias.join("copy")).is_err());
            assert!(!nested.exists());
        }
        let mut counts = Vec::new();
        crate::duplicate_local_files(vec![source.to_string_lossy().into_owned()], 1, None, |p| {
            counts.push((p.current, p.total))
        })
        .unwrap();
        assert_eq!(counts, [(1, 3), (2, 3), (3, 3)]);
        assert_eq!(
            std::fs::read(root.join("source (1)/nested/data.txt")).unwrap(),
            b"example"
        );
        let destination = root.join("moved");
        std::fs::create_dir(&destination).unwrap();
        counts.clear();
        crate::paste_local_files(
            vec![source.to_string_lossy().into_owned()],
            destination.to_string_lossy().into_owned(),
            crate::LocalClipboardMode::Cut,
            1,
            None,
            |p| counts.push((p.current, p.total)),
        )
        .unwrap();
        assert_eq!(counts, [(1, 1)]);
        assert_eq!(
            std::fs::read(destination.join("source/nested/data.txt")).unwrap(),
            b"example"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recursive_copy_rejects_its_own_tree_before_writing() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::create_dir(root.path().join("sibling")).unwrap();
        let file = source.join("original.txt");
        std::fs::write(&file, b"original").unwrap();

        for target in [
            source.clone(),
            source.join("copy"),
            source.join("nested/new/copy"),
            root.path().join("sibling/../source/copy"),
        ] {
            let mut events = Vec::new();
            let error = copy_recursively_with_progress(&source, &target, &mut |path, bytes| {
                events.push((path.to_path_buf(), bytes));
            })
            .unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{target:?}");
            assert_eq!(events, vec![(source.clone(), None)]);
        }
        let unresolved = root.path().join("missing/../source/copy");
        assert_eq!(
            copy_recursively(&source, &unresolved)
                .unwrap_err()
                .to_string(),
            "fileManager.destinationInsideSource"
        );
        for mode in [
            crate::LocalClipboardMode::Cut,
            crate::LocalClipboardMode::Copy,
        ] {
            let result = crate::paste_local_files(
                vec![source.to_string_lossy().into_owned()],
                source.join("missing/..").to_string_lossy().into_owned(),
                mode,
                1,
                None,
                |_| panic!("invalid destination reported success"),
            );
            assert_eq!(result.unwrap_err(), "fileManager.destinationInsideSource");
        }
        assert!(!source.join("missing").exists());
        assert!(!source.join("source").exists());
        assert!(!root.path().join("missing").exists());
        assert_eq!(std::fs::read(file).unwrap(), b"original");
        assert!(!source.join("copy").exists());
        assert!(!source.join("nested/new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn recursive_copy_rejects_replaced_outputs_without_writing_through_links() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("a"), b"alpha").unwrap();
        std::fs::write(source.join("b"), b"beta").unwrap();
        let redirected = root.path().join("redirected");
        std::fs::create_dir(&redirected).unwrap();
        for replace_root in [false, true] {
            let target = root.path().join(if replace_root { "tree" } else { "leaf" });
            let mut failed = Vec::new();
            let mut next = None;
            let result = copy_recursively_with_progress(&source, &target, &mut |path, bytes| {
                if bytes.is_none() {
                    failed.push(path.to_owned());
                } else if next.is_none() {
                    // Change the destination between two real writes, independent of read_dir order.
                    let other = if path.ends_with("a") { "b" } else { "a" };
                    next = Some(source.join(other));
                    if replace_root {
                        std::fs::rename(&target, root.path().join("detached")).unwrap();
                        symlink(&redirected, &target).unwrap();
                    } else {
                        symlink(path, target.join(other)).unwrap();
                    }
                }
            });
            assert!(result.is_err());
            let other = next.unwrap();
            if replace_root {
                assert_eq!(failed, [source.clone()]);
                assert!(!redirected.join(other.file_name().unwrap()).exists());
            } else {
                assert_eq!(failed, [other]);
            }
            assert_eq!(std::fs::read(source.join("a")).unwrap(), b"alpha");
            assert_eq!(std::fs::read(source.join("b")).unwrap(), b"beta");
        }
    }

    #[cfg(unix)]
    #[test]
    fn recursive_copy_cut_renames_a_dangling_link_without_resolving_its_referent() {
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join("link");
        let destination = root.path().join("destination");
        std::fs::create_dir(&destination).unwrap();
        std::os::unix::fs::symlink("missing", &link).unwrap();
        crate::paste_local_files(
            vec![link.to_string_lossy().into_owned()],
            destination.to_string_lossy().into_owned(),
            crate::LocalClipboardMode::Cut,
            1,
            None,
            |_| {},
        )
        .unwrap();
        assert_eq!(
            std::fs::read_link(destination.join("link")).unwrap(),
            Path::new("missing")
        );
        assert_eq!(
            link.symlink_metadata().unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn recursive_copy_reports_the_failed_object() {
        let missing = std::env::temp_dir().join(format!(
            "oxideterm-copy-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut events = Vec::new();
        let result = copy_recursively_with_progress(
            &missing,
            &missing.with_extension("copy"),
            &mut |path, bytes| {
                events.push((path.to_path_buf(), bytes));
            },
        );
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(events, vec![(missing, None)]);
    }
}

use super::{join_local_path, local_file_audit_context, local_file_operation, validate_local_name};

pub fn create_local_folder(current_path: &str, name: &str) -> Result<(), String> {
    let audit = local_file_operation("file_mkdir", &join_local_path(current_path, name));
    let result = validate_local_name(name)
        .map(|_| join_local_path(current_path, name))
        .and_then(|path| std::fs::create_dir(&path).map_err(|error| error.to_string()));
    audit.result(&result);
    result
}

pub fn create_local_file(current_path: &str, name: &str) -> Result<(), String> {
    let audit = local_file_operation(
        "file_save",
        &format!(
            "path={}; mode=create_new",
            join_local_path(current_path, name)
        ),
    );
    let result = validate_local_name(name)
        .map(|_| join_local_path(current_path, name))
        .and_then(|path| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
    audit.finish(
        if result.is_ok() {
            oxideterm_audit::AuditOutcome::Succeeded
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        result.is_ok().then_some(0),
    );
    result
}

pub fn rename_local_entry(
    current_path: &str,
    old_name: &str,
    new_name: &str,
) -> Result<(), String> {
    let old_path = join_local_path(current_path, old_name);
    let new_path = join_local_path(current_path, new_name);
    let audit = local_file_operation("file_rename", &format!("{old_path} → {new_path}"));
    let result = validate_local_name(new_name)
        .and_then(|_| std::fs::rename(&old_path, &new_path).map_err(|error| error.to_string()));
    audit.result(&result);
    result
}

pub fn delete_local_entries(current_path: &str, names: &[String]) -> Option<String> {
    let context = local_file_audit_context(oxideterm_audit::AuditSource::User);
    let mut audit = oxideterm_audit::AuditOperation::in_context(
        context.as_ref(),
        oxideterm_audit::AuditCategory::File,
        "file_delete_recursive",
        Some(&format!("path={current_path}; requested={}", names.len())),
    );
    let child_context = context.map(|mut context| {
        context.parent_id = audit.id().map(str::to_owned);
        context
    });
    let mut error = None;
    let mut removed = 0usize;
    let mut failed_path = None;
    for name in names {
        let path = join_local_path(current_path, name);
        let path_ref = std::path::Path::new(&path);
        let is_directory = path_ref.is_dir();
        let child = oxideterm_audit::AuditOperation::in_context(
            child_context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            if is_directory {
                "file_delete_recursive"
            } else {
                "file_delete"
            },
            Some(&path),
        );
        let result = if is_directory {
            std::fs::remove_dir_all(path_ref)
        } else {
            std::fs::remove_file(path_ref)
        };
        child.result(&result);
        if let Err(err) = result {
            error = Some(err.to_string());
            failed_path = Some(path);
            break;
        }
        removed += 1;
    }
    audit.summary(&format!("path={current_path}; requested={}; removed={removed}; unprocessed={}; failed_path={}; nested_items=unavailable:remove_dir_all", names.len(), names.len().saturating_sub(removed + usize::from(error.is_some())), failed_path.as_deref().unwrap_or("none")));
    audit.finish(
        if error.is_none() {
            oxideterm_audit::AuditOutcome::Succeeded
        } else if removed > 0 {
            oxideterm_audit::AuditOutcome::Partial
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );
    error
}
