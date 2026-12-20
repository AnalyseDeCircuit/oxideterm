use super::{
    export::{Drafts, Site, password_field, protocol},
    *,
};

pub(super) fn parse_path(path: &Path) -> Drafts {
    let text = read_sensitive_text_file(path)?;
    let mut drafts = Vec::new();
    let mut site = Site::default();
    let mut device = "";
    for line in text.lines().chain(["[end]"]) {
        let line = line.trim();
        if line.starts_with([';', '#']) {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if !site.host.is_empty()
                && (device.is_empty() || protocol(device) == Some(ImportedConnectionProtocol::Ssh))
            {
                if let Some((host, port)) = site
                    .host
                    .split_once(':')
                    .filter(|(_, p)| p.parse::<u16>().is_ok())
                {
                    site.host = host;
                    if site.port.is_empty() {
                        site.port = port;
                    }
                }
                drafts.push(site.draft(
                    ConnectionImportSource::Zoc,
                    path,
                    ImportedConnectionProtocol::Ssh,
                )?);
            }
            site = Site {
                name: section,
                ..Default::default()
            };
            device = "";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        match normalize_key(key).as_str() {
            "host" | "connect" => site.host = value,
            "name" | "title" | "entry" => site.name = value,
            "port" => site.port = value,
            "user" | "username" => site.user = value,
            "device" | "connectiontype" => device = value,
            "keyfile" => site.key = value,
            "folder" | "group" => site.group = value,
            key if password_field(key) => site.password |= !value.is_empty(),
            _ => {}
        }
    }
    Ok(drafts)
}
