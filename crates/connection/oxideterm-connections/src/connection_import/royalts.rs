use super::{
    export::{Drafts, Site, folder, invalid, protocol},
    *,
};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Object {
    #[serde(
        rename = "Type",
        alias = "ObjectType",
        alias = "$type",
        alias = "TypeName"
    )]
    kind: String,
    #[serde(alias = "DisplayName")]
    name: String,
    #[serde(
        alias = "HostName",
        alias = "Hostname",
        alias = "Host",
        alias = "Server",
        alias = "Address"
    )]
    computer_name: String,
    #[serde(deserialize_with = "deserialize_optional_port")]
    port: Option<u16>,
    #[serde(
        alias = "Username",
        alias = "CredentialUsername",
        alias = "CredentialUserName"
    )]
    user_name: String,
    domain: String,
    #[serde(alias = "PrivateKeyFile", alias = "KeyFile")]
    key_path: String,
    #[serde(
        alias = "InitialPath",
        alias = "InitialRemotePath",
        alias = "RemoteDirectory"
    )]
    remote_path: String,
    #[serde(alias = "FileTransferProtocol", alias = "ConnectionType")]
    protocol: String,
    #[serde(alias = "password")]
    password: Option<IgnoredSensitiveField>,
    #[serde(alias = "PasswordEncrypted", alias = "encryptedPassword")]
    encrypted_password: Option<IgnoredSensitiveField>,
    credential_password: Option<IgnoredSensitiveField>,
    objects: Vec<Object>,
    items: Vec<Object>,
    children: Vec<Object>,
}

pub(super) fn parse_path(path: &Path) -> Drafts {
    let text = read_sensitive_text_file(path)?;
    let roots: Vec<Object> = if text.trim_start().starts_with('[') {
        serde_json::from_str(&text)
    } else {
        serde_json::from_str(&text).map(|object| vec![object])
    }
    .map_err(|_| invalid(path, "Invalid Royal TS JSON export"))?;
    let mut drafts = Vec::new();
    for root in roots {
        visit(root, path, "", &mut drafts)?;
    }
    Ok(drafts)
}

fn visit(
    obj: Object,
    path: &Path,
    parent: &str,
    out: &mut Vec<ImportedConnectionDraft>,
) -> Result<(), ConnectionImportError> {
    use ImportedConnectionProtocol::*;
    let kind = obj
        .kind
        .split(',')
        .next()
        .unwrap_or_default()
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = kind.strip_prefix("royal").unwrap_or(&kind);
    let mut group = parent.to_owned();
    let p = match kind.strip_suffix("connection").unwrap_or(kind) {
        "folder" => {
            group = folder(parent, &obj.name);
            None
        }
        "filetransfer" => match protocol(&obj.protocol) {
            Some(p @ (Sftp | Ftp | Ftps)) => Some(p),
            _ if obj.protocol.is_empty() => Some(Sftp),
            _ => None,
        },
        value => protocol(value),
    };
    if let Some(p) = p {
        out.push(
            Site {
                name: &obj.name,
                group: parent,
                host: &obj.computer_name,
                port: &obj.port.map(|n| n.to_string()).unwrap_or_default(),
                user: &obj.user_name,
                domain: &obj.domain,
                key: &obj.key_path,
                remote: &obj.remote_path,
                password: obj.password.is_some()
                    || obj.encrypted_password.is_some()
                    || obj.credential_password.is_some(),
                ..Default::default()
            }
            .draft(ConnectionImportSource::RoyalTs, path, p)?,
        );
    }
    for child in obj.objects.into_iter().chain(obj.items).chain(obj.children) {
        visit(child, path, &group, out)?;
    }
    Ok(())
}
