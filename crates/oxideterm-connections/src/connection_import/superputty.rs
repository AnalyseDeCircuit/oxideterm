use super::{
    export::{Drafts, Site, files, folder, protocol},
    xml::Element,
    *,
};

pub(super) fn parse_path(path: &Path) -> Drafts {
    files(path, "xml", |file| {
        let mut drafts = Vec::new();
        visit(&xml::read(file)?, file, "", &mut drafts)?;
        Ok(drafts)
    })
}

fn visit(
    node: &Element,
    path: &Path,
    parent: &str,
    out: &mut Vec<ImportedConnectionDraft>,
) -> Result<(), ConnectionImportError> {
    let mut group = parent.to_owned();
    let name = node.get(&["SessionId", "DisplayName", "Name", "SessionName"]);
    let kind = node.get(&["Type"]);
    if node.tag == "Node" && kind == "0" {
        group = folder(parent, name);
    } else if node.tag == "SessionData" || (node.tag == "Node" && kind == "1") {
        let proto = node.get(&["Proto", "Protocol"]);
        if !matches!(proto, "" | "4") && protocol(proto) != Some(ImportedConnectionProtocol::Ssh) {
            return Ok(());
        }
        let (prefix, name) = name.rsplit_once(['/', '\\']).unwrap_or(("", name));
        let args = node.get(&["ExtraArgs", "Params"]);
        // Command lines may carry credentials; never copy them into the draft.
        let password = node.password()
            || args
                .split_whitespace()
                .any(|part| part == "-pw" || part.starts_with("-pw="));
        out.push(
            Site {
                name,
                group: &folder(parent, prefix),
                host: node.get(&["Host", "ServerName", "Hostname", "Server"]),
                port: node.get(&["Port"]),
                user: node.get(&["Username", "User"]),
                key: node.get(&["PrivateKeyFile", "KeyFile"]),
                password,
                ..Default::default()
            }
            .draft(
                ConnectionImportSource::SuperPutty,
                path,
                ImportedConnectionProtocol::Ssh,
            )?,
        );
        return Ok(());
    }
    for child in &node.children {
        visit(child, path, &group, out)?;
    }
    Ok(())
}
