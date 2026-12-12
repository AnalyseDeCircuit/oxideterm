use super::{
    export::{Drafts, Site, invalid, password_field, protocol},
    *,
};
use std::{iter::Peekable, str::Chars};

pub(super) fn parse_path(path: &Path) -> Drafts {
    let text = read_sensitive_text_file(path)?;
    let mut input = text.chars().peekable();
    let malformed = || invalid(path, "Invalid CSV quoting or column count");
    let header = record(&mut input).ok_or_else(malformed)?;
    let keys = header.iter().map(|s| normalize_key(s)).collect::<Vec<_>>();
    if !keys
        .iter()
        .any(|k| matches!(k.as_str(), "host" | "hostname" | "address" | "ip"))
    {
        return Err(invalid(path, "CSV requires a host column"));
    }
    let mut drafts = Vec::new();
    while input.peek().is_some() {
        let row = record(&mut input).ok_or_else(malformed)?;
        if row.len() == 1 && row[0].is_empty() {
            continue;
        }
        if row.len() != keys.len() {
            return Err(malformed());
        }
        let get = |names: &[&str]| {
            keys.iter()
                .zip(&row)
                .find(|(k, v)| names.contains(&k.as_str()) && !v.is_empty())
                .map(|(_, v)| v.as_str())
                .unwrap_or("")
        };
        let p = match get(&["protocol", "type"]).trim() {
            "" => ImportedConnectionProtocol::Ssh,
            value => {
                let Some(p) = protocol(value) else { continue };
                p
            }
        };
        drafts.push(
            Site {
                name: get(&["name", "title", "label"]),
                group: get(&["group", "folder"]),
                host: get(&["host", "hostname", "address", "ip"]),
                port: get(&["port"]),
                user: get(&["username", "user"]),
                domain: get(&["domain"]),
                auth: get(&["auth", "authtype"]),
                key: get(&["keypath", "privatekey"]),
                remote: get(&["initialremotepath", "remotepath", "path"]),
                tags: get(&["tags"]),
                password: keys
                    .iter()
                    .zip(&row)
                    .any(|(k, v)| password_field(k) && !v.is_empty()),
            }
            .draft(ConnectionImportSource::Csv, path, p)?,
        );
    }
    Ok(drafts)
}

// Newlines delimit records only outside quotes. Reject shifted columns rather
// than risk interpreting a password as metadata after a malformed field.
pub(super) fn record(input: &mut Peekable<Chars<'_>>) -> Option<Vec<Zeroizing<String>>> {
    let mut row = Vec::new();
    loop {
        let mut field = Zeroizing::new(String::new());
        if input.next_if_eq(&'"').is_some() {
            loop {
                match input.next()? {
                    '"' if input.next_if_eq(&'"').is_none() => break,
                    c => field.push(c),
                }
            }
        } else {
            while let Some(c) = input.next_if(|c| !matches!(c, ',' | '\r' | '\n' | '"')) {
                field.push(c);
            }
        }
        row.push(field);
        match input.next() {
            Some(',') => continue,
            Some('\r') => {
                input.next_if_eq(&'\n')?;
                break;
            }
            Some('\n') | None => break,
            _ => return None,
        }
    }
    Some(row)
}
