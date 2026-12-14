use russh::keys::{PublicKey, ssh_key::HashAlg};
use thiserror::Error;

use crate::{FileType, RemoteEnvInfo, RouteError, SftpError, SftpSession};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizedKeyDeployStatus {
    Deployed,
    AlreadyPresent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteAuthorizedKeysPlatform {
    Posix,
    Windows,
}

#[derive(Debug, Eq, PartialEq)]
pub struct AuthorizedKeyDeployResult {
    pub status: AuthorizedKeyDeployStatus,
    pub remote_path: String,
    pub platform: RemoteAuthorizedKeysPlatform,
    pub permissions_applied: bool,
    pub windows_admin_caveat: bool,
    pub fingerprint: String,
}

#[derive(Debug, Error)]
pub enum AuthorizedKeyDeployError {
    #[error("Invalid SSH public key: {0}")]
    InvalidPublicKey(String),
    #[error(transparent)]
    Route(#[from] RouteError),
    #[error(transparent)]
    Sftp(#[from] SftpError),
    #[error("{0}")]
    Io(String),
}

#[derive(Debug)]
pub struct NormalizedPublicKey {
    pub key: PublicKey,
    pub line: String,
    pub fingerprint: String,
}

#[derive(Debug, Eq, PartialEq)]
pub enum MergeAuthorizedKeysOutcome {
    AlreadyPresent,
    Updated(String),
}

#[derive(Debug, Eq, PartialEq)]
pub struct ResolvedAuthorizedKeysPaths {
    pub platform: RemoteAuthorizedKeysPlatform,
    pub ssh_dir: String,
    pub authorized_keys_path: String,
}

fn key_fields(line: &str) -> Option<(PublicKey, &str)> {
    let (algorithm, rest) = line.split_once([' ', '\t'])?;
    let rest = rest.trim_start_matches([' ', '\t']);
    let (data, comment) = rest.split_once([' ', '\t']).unwrap_or((rest, ""));
    let key = PublicKey::from_openssh(&format!("{algorithm} {data}")).ok()?;
    Some((key, comment))
}

pub fn parse_and_normalize_public_key(
    public_key_openssh: &str,
) -> Result<NormalizedPublicKey, AuthorizedKeyDeployError> {
    use AuthorizedKeyDeployError::InvalidPublicKey;

    if public_key_openssh.contains(['\r', '\n']) {
        return Err(InvalidPublicKey("Expected a single line".into()));
    }
    let (mut key, comment) = key_fields(public_key_openssh.trim_start())
        .ok_or_else(|| InvalidPublicKey("Expected an OpenSSH public key".into()))?;
    if comment.chars().any(char::is_control) {
        return Err(InvalidPublicKey("Control character in comment".into()));
    }
    key.set_comment(comment.trim());
    let line = key
        .to_openssh()
        .map_err(|_| InvalidPublicKey("Cannot encode public key".into()))?;
    let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
    Ok(NormalizedPublicKey {
        key,
        line,
        fingerprint,
    })
}

fn entry_key(line: &str) -> Option<PublicKey> {
    let line = line.trim_start_matches([' ', '\t']);
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    if let Some((key, _)) = key_fields(line) {
        return Some(key);
    }

    // Only the first field can contain options. Never search commands or comments for keys.
    let mut quoted = false;
    let mut chars = line.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' if quoted && chars.next_if(|(_, next)| *next == '"').is_some() => {}
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => {
                let rest = line[index..].trim_start_matches([' ', '\t']);
                return key_fields(rest).map(|(key, _)| key);
            }
            _ => {}
        }
    }
    None
}

pub fn merge_authorized_keys_content(
    existing: &str,
    normalized_key_line: &str,
    target_key: &PublicKey,
    prefer_crlf: bool,
) -> MergeAuthorizedKeysOutcome {
    if existing
        .lines()
        .filter_map(entry_key)
        .any(|key| key.key_data() == target_key.key_data())
    {
        return MergeAuthorizedKeysOutcome::AlreadyPresent;
    }
    let crlf = existing
        .split_once('\n')
        .map_or(existing.is_empty() && prefer_crlf, |(first, _)| {
            first.ends_with('\r')
        });
    let ending = if crlf { "\r\n" } else { "\n" };
    let mut updated = existing.to_owned();
    if !existing.is_empty() && !existing.ends_with('\n') {
        updated.push_str(ending);
    }
    updated.push_str(normalized_key_line);
    updated.push_str(ending);
    MergeAuthorizedKeysOutcome::Updated(updated)
}

pub fn resolve_authorized_keys_paths(
    canonical_home: &str,
    remote_env: Option<&RemoteEnvInfo>,
) -> ResolvedAuthorizedKeysPaths {
    let drive = canonical_home.trim_start_matches('/').as_bytes();
    let windows = matches!(drive, [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
        || remote_env.is_some_and(|env| env.os_type.to_ascii_lowercase().contains("windows"));
    let (platform, home) = if windows {
        (
            RemoteAuthorizedKeysPlatform::Windows,
            canonical_home.replace('\\', "/"),
        )
    } else {
        (
            RemoteAuthorizedKeysPlatform::Posix,
            canonical_home.to_owned(),
        )
    };
    let ssh_dir = format!("{}/.ssh", home.trim_end_matches('/'));
    ResolvedAuthorizedKeysPaths {
        platform,
        authorized_keys_path: format!("{ssh_dir}/authorized_keys"),
        ssh_dir,
    }
}

pub(crate) async fn deploy(
    sftp: &SftpSession,
    paths: ResolvedAuthorizedKeysPaths,
    key: NormalizedPublicKey,
) -> Result<AuthorizedKeyDeployResult, AuthorizedKeyDeployError> {
    use AuthorizedKeyDeployError::Io;

    match sftp.stat(&paths.ssh_dir).await {
        Ok(info) if info.file_type != FileType::Directory => {
            return Err(Io("Remote .ssh is not a directory".into()));
        }
        Ok(_) => {}
        Err(SftpError::FileNotFound(_)) => sftp.mkdir(&paths.ssh_dir).await?,
        Err(error) => return Err(error.into()),
    }
    let windows = paths.platform == RemoteAuthorizedKeysPlatform::Windows;
    let permissions = |result: Result<(), SftpError>| {
        if windows {
            Ok(result.is_ok())
        } else {
            result.map(|()| true)
        }
    };
    let dir_permissions = permissions(sftp.chmod(&paths.ssh_dir, 0o700).await)?;
    let path = &paths.authorized_keys_path;
    let existing = match sftp.read_file_bytes(path).await {
        // Lossy conversion would corrupt unrelated entries on the next write.
        Ok(bytes) => String::from_utf8(bytes)
            .map_err(|_| Io("Remote authorized_keys is not valid UTF-8".into()))?,
        Err(SftpError::FileNotFound(_)) => String::new(),
        Err(error) => return Err(error.into()),
    };
    let status = match merge_authorized_keys_content(&existing, &key.line, &key.key, windows) {
        MergeAuthorizedKeysOutcome::AlreadyPresent => AuthorizedKeyDeployStatus::AlreadyPresent,
        MergeAuthorizedKeysOutcome::Updated(content) => {
            sftp.write_content(path, content.as_bytes()).await?;
            AuthorizedKeyDeployStatus::Deployed
        }
    };
    let file_permissions = permissions(sftp.chmod(path, 0o600).await)?;
    Ok(AuthorizedKeyDeployResult {
        status,
        remote_path: paths.authorized_keys_path,
        platform: paths.platform,
        permissions_applied: dir_permissions && file_permissions,
        windows_admin_caveat: windows,
        fingerprint: key.fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";

    #[test]
    fn normalize_single_public_key_and_reject_injected_lines() {
        for (input, expected) in [
            (format!("  {KEY}   "), KEY.to_owned()),
            (
                format!("{KEY}   laptop user  "),
                format!("{KEY} laptop user"),
            ),
        ] {
            let parsed = parse_and_normalize_public_key(&input).unwrap();
            assert_eq!(parsed.line, expected);
            assert_eq!(
                parsed.fingerprint,
                "SHA256:UCUiLr7Pjs9wFFJMDByLgc3NrtdU344OgUM45wZPcIQ"
            );
        }
        for input in [
            String::new(),
            "   ".into(),
            "ssh-ed25519 invalid".into(),
            format!("{KEY}\n{KEY}"),
            format!("{KEY}\r"),
            format!("{KEY} bad\0comment"),
        ] {
            assert!(matches!(
                parse_and_normalize_public_key(&input),
                Err(AuthorizedKeyDeployError::InvalidPublicKey(_))
            ));
        }
    }

    #[test]
    fn merge_respects_restricted_keys_and_preserves_existing_bytes() {
        use MergeAuthorizedKeysOutcome::{AlreadyPresent, Updated};
        let key = PublicKey::from_openssh(KEY).unwrap();
        let line = format!("{KEY} new");
        for existing in [
            format!("{KEY} old\n"),
            format!("command=\"echo ssh-ed25519\",no-pty {KEY} old\r\n"),
            format!("  command=\"echo \\\"quoted\\\" text\"\t{KEY}"),
            format!("restrict {KEY}"),
        ] {
            assert_eq!(
                merge_authorized_keys_content(&existing, &line, &key, false),
                AlreadyPresent,
                "{existing}"
            );
        }
        let other = KEY.replace("ILM+", "IAM+");
        for (existing, windows, expected) in [
            (String::new(), false, format!("{line}\n")),
            (String::new(), true, format!("{line}\r\n")),
            (other.clone(), false, format!("{other}\n{line}\n")),
            (
                format!("# {KEY}\n\nbad\n"),
                true,
                format!("# {KEY}\n\nbad\n{line}\n"),
            ),
            (
                "# a\r\nbad".into(),
                false,
                format!("# a\r\nbad\r\n{line}\r\n"),
            ),
            (
                format!("command=\"echo {KEY} \" {other}\n"),
                false,
                format!("command=\"echo {KEY} \" {other}\n{line}\n"),
            ),
        ] {
            assert_eq!(
                merge_authorized_keys_content(&existing, &line, &key, windows),
                Updated(expected),
                "{existing}"
            );
        }
    }

    #[test]
    fn authorized_keys_paths_follow_drive_or_remote_os_without_changing_posix_roots() {
        use RemoteAuthorizedKeysPlatform::{Posix, Windows};
        let windows = RemoteEnvInfo {
            os_type: "Microsoft WINDOWS NT".into(),
            os_version: None,
            kernel: None,
            arch: None,
            shell: None,
            home: None,
            zdotdir: None,
            xdg_config_home: None,
            detected_at: 0,
        };
        for (home, env, platform, dir) in [
            ("/", None, Posix, "/.ssh"),
            ("/home/alice/", None, Posix, "/home/alice/.ssh"),
            ("/C:/Users/Alice", None, Windows, "/C:/Users/Alice/.ssh"),
            ("C:/Users/Alice/", None, Windows, "C:/Users/Alice/.ssh"),
            (r"C:\Users\Alice", None, Windows, "C:/Users/Alice/.ssh"),
            ("/Users/Alice", Some(&windows), Windows, "/Users/Alice/.ssh"),
        ] {
            let paths = resolve_authorized_keys_paths(home, env);
            assert_eq!(paths.platform, platform, "{home}");
            assert_eq!(paths.ssh_dir, dir);
            assert_eq!(paths.authorized_keys_path, format!("{dir}/authorized_keys"));
        }
    }
}
