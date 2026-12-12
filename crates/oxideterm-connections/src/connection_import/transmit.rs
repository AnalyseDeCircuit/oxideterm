use super::{
    export::{Drafts, Site, folder, protocol},
    xml::Element,
    *,
};

pub(super) fn parse_path(path: &Path) -> Drafts {
    let mut drafts = Vec::new();
    visit(&xml::plist(path)?, path, "", &mut drafts)?;
    Ok(drafts)
}

fn visit(
    node: &Element,
    path: &Path,
    parent: &str,
    out: &mut Vec<ImportedConnectionDraft>,
) -> Result<(), ConnectionImportError> {
    if node.tag == "array" {
        for child in &node.children {
            visit(child, path, parent, out)?;
        }
    } else if node.tag == "dict" {
        let name = node.property(&["nickname", "name", "title"]);
        let host = node.property(&["server", "address", "hostname", "host"]);
        if !host.is_empty() {
            let Some(
                p @ (ImportedConnectionProtocol::Sftp
                | ImportedConnectionProtocol::Ftp
                | ImportedConnectionProtocol::Ftps),
            ) = protocol(node.property(&["protocol", "type"]))
            else {
                return Ok(());
            };
            out.push(
                Site {
                    name,
                    group: parent,
                    host,
                    port: node.property(&["port"]),
                    user: node.property(&["username", "user"]),
                    remote: node.property(&["initialPath", "remotePath", "path"]),
                    password: node.plist_password(),
                    ..Default::default()
                }
                .draft(ConnectionImportSource::Transmit, path, p)?,
            );
        } else {
            let group = folder(parent, name);
            for (key, child) in node.pairs() {
                if matches!(
                    normalize_key(key).as_str(),
                    "favorites"
                        | "children"
                        | "items"
                        | "folders"
                        | "collections"
                        | "servers"
                        | "favoritescollection"
                        | "favoritecollections"
                ) {
                    visit(child, path, &group, out)?;
                }
            }
        }
    }
    Ok(())
}
