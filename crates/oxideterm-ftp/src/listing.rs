use std::{
    borrow::Cow,
    time::{Duration, SystemTime},
};

use suppaftp::list::ListParser;
use tokio_util::sync::CancellationToken;

use crate::{
    Error, FtpSession, Result,
    session::{COMMAND_TIMEOUT, Stream, validate_path},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub permissions: Option<u32>,
}

impl FtpSession {
    pub async fn stat(&mut self, path: &str, cancel: &CancellationToken) -> Result<Option<Entry>> {
        validate_path(path)?;
        let (parent, name) = path
            .rsplit_once('/')
            .map(|(parent, name)| (if parent.is_empty() { "/" } else { parent }, name))
            .unwrap_or((".", path));
        Ok(self
            .list(parent, cancel)
            .await?
            .into_iter()
            .find(|entry| entry.name == name))
    }

    pub async fn delete_recursive(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
    ) -> Result<u64> {
        let mut audit = self.audit_operation("file_delete_recursive", path);
        let mut removed = 0;
        let result = async {
            validate_path(path)?;
            let Some(entry) = self.stat(path, cancel).await? else {
                return Err(Error::Server(550));
            };
            let mut pending = vec![(path.to_owned(), entry.kind, false)];
            while let Some((path, kind, visited)) = pending.pop() {
                if kind == EntryKind::Directory && !visited {
                    let children = self.list(&path, cancel).await?;
                    pending.push((path.clone(), kind, true));
                    for child in children {
                        pending.push((
                            format!("{}/{}", path.trim_end_matches('/'), child.name),
                            child.kind,
                            false,
                        ));
                    }
                } else {
                    self.delete(&path, kind == EntryKind::Directory, cancel)
                        .await?;
                    removed += 1;
                }
            }
            Ok(removed)
        }
        .await;
        audit.summary(&format!("path={path}; removed={removed}"));
        audit.finish(
            match &result {
                Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                Err(Error::Cancelled) => oxideterm_audit::AuditOutcome::Cancelled,
                Err(_) if removed > 0 => oxideterm_audit::AuditOutcome::Partial,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        result
    }

    pub async fn list(&mut self, path: &str, cancel: &CancellationToken) -> Result<Vec<Entry>> {
        validate_path(path)?;
        let machine = self.machine_listing;
        let (entries, machine) = self
            .operate(cancel, Some(COMMAND_TIMEOUT), |mut stream| async move {
                let (lines, machine) = match list_with_mode(&mut stream, Some(path), machine).await
                {
                    Ok(result) => result,
                    Err(suppaftp::FtpError::UnexpectedResponse(r))
                        if matches!(r.status as u32, 450 | 500 | 501 | 504 | 550) =>
                    {
                        // Some FTP servers reject path arguments on MLSD/LIST (especially
                        // for "/"), requiring CWD followed by a bare directory listing.
                        if stream.cwd(path).await.is_ok() {
                            list_with_mode(&mut stream, None, machine).await?
                        } else {
                            return Err(suppaftp::FtpError::UnexpectedResponse(r).into());
                        }
                    }
                    Err(error) => return Err(error.into()),
                };
                let mut entries = Vec::with_capacity(lines.len());
                for line in lines {
                    if let Some(entry) = parse_entry(&line, machine)? {
                        entries.push(entry);
                    }
                }
                Ok((stream, (entries, machine)))
            })
            .await?;
        self.machine_listing = machine;
        Ok(entries)
    }
}

async fn list_with_mode(
    stream: &mut Stream,
    path: Option<&str>,
    machine: bool,
) -> std::result::Result<(Vec<String>, bool), suppaftp::FtpError> {
    if machine {
        match stream.mlsd(path).await {
            Ok(lines) => Ok((lines, true)),
            Err(suppaftp::FtpError::UnexpectedResponse(r))
                if matches!(r.status as u32, 500 | 501 | 502 | 504) =>
            {
                Ok((stream.list(path).await?, false))
            }
            Err(error) => Err(error),
        }
    } else {
        Ok((stream.list(path).await?, false))
    }
}

fn parse_entry(line: &str, machine: bool) -> Result<Option<Entry>> {
    if line.trim().is_empty() || (!machine && line.starts_with("total ")) {
        return Ok(None);
    }
    if machine {
        return parse_mlsd_entry(line);
    }
    parse_list_entry(line)
}

/// Parses a single RFC 3659 MLSD line directly instead of delegating to
/// `suppaftp::ListParser::parse_mlsd`, which rejects standard Unix root entries
/// such as `type=OS.unix=symlink` / `slink:...`, 5-digit sticky modes like
/// `UNIX.mode=01777` (`/tmp`), and filenames containing `;`.
fn parse_mlsd_entry(line: &str) -> Result<Option<Entry>> {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some((facts, name)) = line.split_once(' ') else {
        return Err(Error::Listing);
    };
    let mut kind: Option<EntryKind> = None;
    let mut size: Option<u64> = None;
    let mut modified: Option<SystemTime> = None;
    let mut permissions: Option<u32> = None;

    for part in facts.split(';') {
        if part.is_empty() {
            continue;
        }
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        if key.eq_ignore_ascii_case("type") {
            let lower = value.to_ascii_lowercase();
            match lower.as_str() {
                "cdir" | "pdir" => return Ok(None),
                "dir" => kind = Some(EntryKind::Directory),
                "file" => kind = Some(EntryKind::File),
                "link" | "os.unix=symlink" => kind = Some(EntryKind::Symlink),
                _ if lower.starts_with("os.unix=slink") => kind = Some(EntryKind::Symlink),
                // Skip non-browsable OS-specific nodes (block/char devices, FIFOs, sockets).
                _ if lower.starts_with("os.") => return Ok(None),
                _ => return Err(Error::Listing),
            }
        } else if key.eq_ignore_ascii_case("size") {
            size = value.parse::<u64>().ok();
        } else if key.eq_ignore_ascii_case("modify") {
            modified = parse_mlsd_timestamp(value);
        } else if key.eq_ignore_ascii_case("unix.mode") {
            permissions = u32::from_str_radix(value, 8).ok();
        }
    }

    let kind = kind.ok_or(Error::Listing)?;
    if matches!(name, "." | "..") {
        return Ok(None);
    }
    validate_entry_name(name)?;
    Ok(Some(Entry {
        name: name.to_owned(),
        kind,
        size,
        modified,
        permissions,
    }))
}

fn parse_mlsd_timestamp(value: &str) -> Option<SystemTime> {
    let whole = value.split_once('.').map_or(value, |(prefix, _)| prefix);
    if whole.len() != 14 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i64 = whole[0..4].parse().ok()?;
    let month: u32 = whole[4..6].parse().ok()?;
    let day: u32 = whole[6..8].parse().ok()?;
    let hour: u32 = whole[8..10].parse().ok()?;
    let minute: u32 = whole[10..12].parse().ok()?;
    let second: u32 = whole[12..14].parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second.min(59)))?;
    if secs >= 0 {
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs as u64))
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(secs.unsigned_abs()))
    }
}

fn is_posix_special_device_line(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.len() >= 11
        && matches!(bytes[0], b'b' | b'c' | b'p' | b's')
        && bytes[1..10]
            .iter()
            .all(|b| matches!(b, b'-' | b'r' | b'w' | b'x' | b's' | b'S' | b't' | b'T'))
        && (bytes[10].is_ascii_whitespace() || matches!(bytes[10], b'+' | b'.' | b'@'))
}

fn strip_posix_acl_marker(line: &str) -> Cow<'_, str> {
    let bytes = line.as_bytes();
    if bytes.len() > 11
        && matches!(bytes[0], b'-' | b'd' | b'l')
        && matches!(bytes[10], b'+' | b'.' | b'@')
        && bytes[11].is_ascii_whitespace()
    {
        let mut normalized = String::with_capacity(line.len() - 1);
        normalized.push_str(&line[..10]);
        normalized.push_str(&line[11..]);
        return Cow::Owned(normalized);
    }
    Cow::Borrowed(line)
}

fn parse_list_entry(line: &str) -> Result<Option<Entry>> {
    if is_posix_special_device_line(line) {
        return Ok(None);
    }
    let normalized = strip_posix_acl_marker(line);
    let file = ListParser::parse_posix(&normalized)
        .or_else(|_| ListParser::parse_dos(line))
        .map_err(|_| Error::Listing)?;
    if matches!(file.name(), "." | "..") {
        return Ok(None);
    }
    validate_entry_name(file.name())?;
    let kind = if file.is_symlink() {
        EntryKind::Symlink
    } else if file.is_directory() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let posix = matches!(line.as_bytes().first(), Some(b'-' | b'd' | b'l'));
    let permissions = if posix {
        use suppaftp::list::PosixPexQuery;
        let mut mode = 0;
        for (who, shift) in [
            (PosixPexQuery::Owner, 6),
            (PosixPexQuery::Group, 3),
            (PosixPexQuery::Others, 0),
        ] {
            let bits = (u32::from(file.can_read(who)) << 2)
                | (u32::from(file.can_write(who)) << 1)
                | u32::from(file.can_execute(who));
            mode |= bits << shift;
        }
        Some(mode)
    } else {
        None
    };
    Ok(Some(Entry {
        name: file.name().to_owned(),
        kind,
        size: Some(file.size() as u64),
        modified: Some(file.modified()),
        permissions,
    }))
}

pub(crate) fn validate_entry_name(name: &str) -> Result<()> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':', '\0', '\r', '\n'])
    {
        Err(Error::InvalidInput)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_preserve_unknown_metadata_and_reject_path_escape() {
        let entry = parse_entry("type=file; report.md", true).unwrap().unwrap();
        assert_eq!(entry.name, "report.md");
        assert_eq!(
            (entry.kind, entry.size, entry.modified, entry.permissions),
            (EntryKind::File, None, None, None)
        );
        let entry = parse_entry(
            "type=file;size=123;modify=20260101000000;UNIX.mode=0640; report.md",
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!((entry.size, entry.permissions), (Some(123), Some(0o640)));
        for line in [
            "type=file; ../escape",
            "type=file; C:escape",
            "type=file; x\\y",
        ] {
            assert!(matches!(parse_entry(line, true), Err(Error::InvalidInput)));
        }
        let entry = parse_entry("01-01-26  12:00PM       <DIR>          notes", false)
            .unwrap()
            .unwrap();
        assert_eq!(
            (entry.name.as_str(), entry.kind, entry.permissions),
            ("notes", EntryKind::Directory, None)
        );
    }

    #[test]
    fn root_directory_listings_handle_unix_mlsd_extensions_sticky_modes_and_posix_acls() {
        // RFC 3659 Unix symlinks and 5-digit sticky-bit modes common in Linux "/".
        let bin = parse_entry(
            "type=OS.unix=symlink;modify=20260101000000;UNIX.mode=0777; bin",
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (bin.name.as_str(), bin.kind, bin.permissions),
            ("bin", EntryKind::Symlink, Some(0o777))
        );
        assert_eq!(
            bin.modified,
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600))
        );

        let lib = parse_entry("type=OS.unix=slink:/usr/lib;UNIX.mode=0777; lib", true)
            .unwrap()
            .unwrap();
        assert_eq!((lib.name.as_str(), lib.kind), ("lib", EntryKind::Symlink));

        let tmp = parse_entry(
            "type=dir;modify=20260101000000.250;UNIX.mode=01777; tmp",
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (tmp.name.as_str(), tmp.kind, tmp.permissions),
            ("tmp", EntryKind::Directory, Some(0o1777))
        );

        let semi = parse_entry("type=file;size=7; a;b.txt", true)
            .unwrap()
            .unwrap();
        assert_eq!((semi.name.as_str(), semi.size), ("a;b.txt", Some(7)));

        // Non-browsable root entries (cdir with "/", Unix special device nodes) are skipped.
        assert!(parse_entry("type=cdir; /", true).unwrap().is_none());
        assert!(
            parse_entry("type=OS.unix=char;UNIX.mode=0666; null", true)
                .unwrap()
                .is_none()
        );

        // POSIX LIST entries with ACL/SELinux markers parse cleanly and device lines are skipped.
        let acl_dir = parse_entry("drwxr-xr-x+ 2 root root 4096 Jan 01 2026 etc", false)
            .unwrap()
            .unwrap();
        assert_eq!(
            (acl_dir.name.as_str(), acl_dir.kind, acl_dir.permissions),
            ("etc", EntryKind::Directory, Some(0o755))
        );
        let selinux_dir = parse_entry("drwxrwxrwt. 10 root root 4096 Jan 01 2026 tmp", false)
            .unwrap()
            .unwrap();
        assert_eq!(
            (selinux_dir.name.as_str(), selinux_dir.kind),
            ("tmp", EntryKind::Directory)
        );
        assert!(
            parse_entry("crw-rw-rw- 1 root root 1, 3 Jan 01 2026 null", false)
                .unwrap()
                .is_none()
        );
    }
}
