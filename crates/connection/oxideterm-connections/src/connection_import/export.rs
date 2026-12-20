use super::*;

pub(super) type Drafts = Result<Vec<ImportedConnectionDraft>, ConnectionImportError>;

pub(super) fn invalid(path: &Path, message: &str) -> ConnectionImportError {
    ConnectionImportError::Parse {
        path: path.display().to_string(),
        message: message.to_owned(),
    }
}

pub(super) fn files(path: &Path, extension: &str, parse: impl Fn(&Path) -> Drafts) -> Drafts {
    if !path.is_dir() {
        return parse(path);
    }
    let mut drafts = Vec::new();
    visit_files(path, &mut |file| {
        if file
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            drafts.extend(parse(file)?);
        }
        Ok(())
    })?;
    Ok(drafts)
}

pub(super) fn password_field(key: &str) -> bool {
    let key = normalize_key(key);
    key.contains("password")
        || key.contains("passphrase")
        || matches!(key.as_str(), "pass" | "pwd" | "passwd" | "encryptedpass")
}

pub(super) fn protocol(value: &str) -> Option<ImportedConnectionProtocol> {
    use ImportedConnectionProtocol::*;
    Some(match normalize_key(value).as_str() {
        "ssh" | "ssh1" | "ssh2" => Ssh,
        "rdp" | "rds" => Rdp,
        "vnc" => Vnc,
        "sftp" => Sftp,
        "ftp" => Ftp,
        "ftps" | "ftpes" => Ftps,
        _ => return None,
    })
}

pub(super) fn folder(parent: &str, name: &str) -> String {
    [parent, name.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

// Only allowlisted metadata crosses from the sensitive source buffer to a preview.
#[derive(Default)]
pub(super) struct Site<'a> {
    pub name: &'a str,
    pub group: &'a str,
    pub host: &'a str,
    pub port: &'a str,
    pub user: &'a str,
    pub domain: &'a str,
    pub auth: &'a str,
    pub key: &'a str,
    pub remote: &'a str,
    pub tags: &'a str,
    pub password: bool,
}

impl Site<'_> {
    pub fn draft(
        self,
        source: ConnectionImportSource,
        path: &Path,
        protocol: ImportedConnectionProtocol,
    ) -> Result<ImportedConnectionDraft, ConnectionImportError> {
        use ImportedConnectionAuthType::*;
        let host = self.host.trim();
        if host.contains(['@', '/', '\\', '?', '#', '\0', '\r', '\n'])
            || host.chars().any(char::is_whitespace)
            || self.user.contains(':')
            || [
                self.name,
                self.group,
                self.remote,
                self.key,
                self.domain,
                self.tags,
            ]
            .iter()
            .any(|s| s.contains("://") && s.contains('@'))
        {
            return Err(invalid(path, "Expected separate host and login fields"));
        }
        let mut warnings = Vec::new();
        if self.password {
            warnings.push("Password was not imported".to_owned());
        }
        let port = if self.port.trim().is_empty() {
            protocol.default_port()
        } else {
            self.port.trim().parse().unwrap_or(0)
        };
        if port == 0 {
            warnings.push("Invalid port".to_owned());
        }
        if host.is_empty() {
            warnings.push("Missing host".to_owned());
        }
        let key_path = if self.key.contains("-----BEGIN") || self.key.contains(['\r', '\n']) {
            warnings.push("Embedded key was not imported".to_owned());
            None
        } else {
            nonempty(self.key)
        };
        let auth_type = match normalize_key(self.auth).as_str() {
            "agent" | "sshagent" => Agent,
            "password" => Password,
            "certificate" | "cert" => Certificate,
            "key" | "publickey" | "privatekey" => Key,
            _ if key_path.is_some() => Key,
            _ => Password,
        };
        let username = nonempty(self.user).unwrap_or_else(|| match protocol {
            ImportedConnectionProtocol::Ftp | ImportedConnectionProtocol::Ftps => {
                "anonymous".to_owned()
            }
            ImportedConnectionProtocol::Ssh | ImportedConnectionProtocol::Sftp => {
                whoami::username()
            }
            _ => String::new(),
        });
        let mut draft = ImportedConnectionDraft {
            id: String::new(),
            source,
            source_path: path.display().to_string(),
            name: nonempty(self.name).unwrap_or_else(|| host.to_owned()),
            group: group_from_segments(self.group.split(['/', '\\'])),
            protocol,
            host: host.to_owned(),
            port,
            username,
            domain: nonempty(self.domain),
            initial_remote_path: nonempty(self.remote),
            auth_type,
            key_path,
            cert_path: None,
            proxy_chain: Vec::new(),
            tags: dedupe(
                self.tags
                    .split([',', ';', '|'])
                    .filter_map(nonempty)
                    .collect(),
            ),
            warnings,
            unsupported_fields: Vec::new(),
            duplicate: false,
            importable: !host.is_empty() && port != 0,
            note: None,
            has_password: false,
            has_saved_password: false,
        };
        draft.id = draft_id(&draft);
        Ok(draft)
    }
}

fn nonempty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
