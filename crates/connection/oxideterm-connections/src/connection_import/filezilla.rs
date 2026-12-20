use super::{
    export::{Drafts, Site, folder, invalid},
    xml::Element,
    *,
};

pub(super) fn parse_path(path: &Path) -> Drafts {
    let mut drafts = Vec::new();
    visit(&xml::read(path)?, path, "", &mut drafts)?;
    Ok(drafts)
}

fn visit(
    node: &Element,
    path: &Path,
    parent: &str,
    out: &mut Vec<ImportedConnectionDraft>,
) -> Result<(), ConnectionImportError> {
    let mut group = parent.to_owned();
    match node.tag.as_str() {
        "Folder" => {
            group = folder(
                parent,
                if node.value().is_empty() {
                    node.get(&["Name"])
                } else {
                    node.value()
                },
            )
        }
        "Server" => {
            let protocol = match node.get(&["Protocol"]) {
                "0" => ImportedConnectionProtocol::Ftp,
                "1" => ImportedConnectionProtocol::Sftp,
                "3" | "4" | "5" | "6" => ImportedConnectionProtocol::Ftps,
                _ => return Ok(()),
            };
            let remote = remote_dir(node.get(&["RemoteDir"]))
                .ok_or_else(|| invalid(path, "Invalid FileZilla remote directory"))?;
            let name = node.get(&["Name"]);
            out.push(
                Site {
                    name: if name.is_empty() { node.value() } else { name },
                    group: parent,
                    host: node.get(&["Host"]),
                    port: node.get(&["Port"]),
                    user: node.get(&["User"]),
                    key: node.get(&["Keyfile"]),
                    remote: &remote,
                    password: node.password(),
                    ..Default::default()
                }
                .draft(ConnectionImportSource::FileZilla, path, protocol)?,
            );
            return Ok(());
        }
        _ => {}
    }
    for child in &node.children {
        visit(child, path, &group, out)?;
    }
    Ok(())
}

fn remote_dir(raw: &str) -> Option<String> {
    let Some(mut rest) = raw.strip_prefix("1 0") else {
        return Some(raw.to_owned());
    };
    if !rest.is_empty() && !rest.starts_with(' ') {
        return Some(raw.to_owned());
    }
    let mut segments = Vec::new();
    while !rest.is_empty() {
        let (len, text) = rest.strip_prefix(' ')?.split_once(' ')?;
        let count = len.parse::<usize>().ok()?.checked_sub(1)?;
        // Segment lengths count characters, including spaces, not UTF-8 bytes.
        let (offset, last) = text.char_indices().nth(count)?;
        let (segment, tail) = text.split_at(offset + last.len_utf8());
        segments.push(segment);
        rest = tail;
    }
    Some(format!("/{}", segments.join("/")))
}
