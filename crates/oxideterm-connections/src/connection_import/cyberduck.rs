use super::{
    export::{Drafts, Site, files, invalid, protocol},
    *,
};

pub(super) fn parse_path(path: &Path) -> Drafts {
    files(path, "duck", |file| {
        let dict = xml::plist(file)?;
        if dict.tag != "dict" {
            return Err(invalid(file, "Expected a Cyberduck bookmark"));
        }
        let Some(
            p @ (ImportedConnectionProtocol::Sftp
            | ImportedConnectionProtocol::Ftp
            | ImportedConnectionProtocol::Ftps),
        ) = protocol(dict.property(&["Protocol"]))
        else {
            return Ok(Vec::new());
        };
        let group = if path.is_dir() {
            file.parent()
                .and_then(|p| p.strip_prefix(path).ok())
                .and_then(Path::to_str)
                .unwrap_or("")
        } else {
            ""
        };
        let draft = Site {
            name: dict.property(&["Nickname"]),
            group,
            host: dict.property(&["Hostname"]),
            port: dict.property(&["Port"]),
            user: dict.property(&["Username"]),
            remote: dict.property(&["Path"]),
            key: dict.property(&["Private Key File", "PrivateKeyFile"]),
            password: dict.plist_password(),
            ..Default::default()
        }
        .draft(ConnectionImportSource::Cyberduck, file, p)?;
        Ok(vec![draft])
    })
}
