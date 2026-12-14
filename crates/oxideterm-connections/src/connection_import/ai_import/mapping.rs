use super::*;
use serde_json::{Map, Value};
use zeroize::Zeroize;

// Parsers share a transient tree. Wipe owned strings, including map keys, before freeing it.
pub(super) struct Document(pub Value);
impl Drop for Document {
    fn drop(&mut self) {
        fn wipe(v: &mut Value) {
            match v {
                Value::String(s) => s.zeroize(),
                Value::Array(a) => a.iter_mut().for_each(wipe),
                Value::Object(m) => {
                    for (mut key, mut value) in std::mem::take(m) {
                        key.zeroize();
                        wipe(&mut value);
                    }
                }
                _ => {}
            }
        }
        wipe(&mut self.0);
    }
}

pub(super) fn at<'a>(mut node: &'a Value, path: &str) -> Option<&'a Value> {
    for field in path
        .trim_start_matches('$')
        .split(['.', '[', ']'])
        .filter(|s| !s.is_empty())
    {
        let field = field.trim_matches(['\'', '"']);
        node = if node.is_array() {
            node.get(field.parse::<usize>().ok()?)?
        } else {
            node.get(field)?
        };
    }
    Some(node)
}

fn xml_value(mut node: xml::Element) -> Value {
    if node.attributes.is_empty() && node.children.is_empty() {
        return Value::String(std::mem::take(&mut *node.text));
    }
    let mut map = Map::new();
    for (key, mut value) in node.attributes {
        map.insert(
            format!("@{key}"),
            Value::String(std::mem::take(&mut *value)),
        );
    }
    if !node.text.trim().is_empty() {
        map.insert(
            "#text".into(),
            Value::String(std::mem::take(&mut *node.text)),
        );
    }
    for mut child in node.children {
        let key = std::mem::take(&mut child.tag);
        let value = xml_value(child);
        match map.get_mut(&key) {
            None => {
                map.insert(key, value);
            }
            Some(Value::Array(a)) => a.push(value),
            Some(old) => *old = Value::Array(vec![old.take(), value]),
        }
    }
    Value::Object(map)
}

pub(super) fn parse(text: &str, format: MappingFormat) -> Result<Document, Error> {
    let bad = || invalid("Invalid structured import data");
    let text = text.trim_start_matches('\u{feff}');
    let root = match format {
        MappingFormat::Json => serde_json::from_str(text).map_err(|_| bad())?,
        MappingFormat::Yaml => serde_yaml::from_str(text).map_err(|_| bad())?,
        MappingFormat::Xml => {
            let mut node = xml::parse(text).ok_or_else(bad)?;
            let mut root = Map::new();
            root.insert(std::mem::take(&mut node.tag), xml_value(node));
            Value::Object(root)
        }
        MappingFormat::Ini => {
            let mut obj = Map::new();
            let mut section = None;
            for line in text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with([';', '#']))
            {
                if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    if obj.insert(name.into(), Value::Object(Map::new())).is_some() {
                        return Err(bad());
                    }
                    section = Some(name);
                    continue;
                }
                let (k, v) = line.split_once('=').ok_or_else(bad)?;
                let fields = if let Some(name) = section {
                    obj.get_mut(name)
                        .and_then(Value::as_object_mut)
                        .ok_or_else(bad)?
                } else {
                    &mut obj
                };
                let value = v.trim();
                let value = value
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(value);
                if fields
                    .insert(k.trim().into(), Value::String(value.into()))
                    .is_some()
                {
                    return Err(bad());
                }
            }
            Value::Object(obj)
        }
        MappingFormat::Csv => {
            let mut input = text.trim().chars().peekable();
            let header = csv::record(&mut input).ok_or_else(bad)?;
            let keys: HashSet<_> = header.iter().map(|s| s.trim()).collect();
            if keys.len() != header.len() || keys.contains("") {
                return Err(bad());
            }
            let mut rows = Vec::new();
            // Each row owns its column names. Bound that expansion independently of file size.
            let header_cost = header
                .iter()
                .map(|k| k.len() + std::mem::size_of::<Value>())
                .sum::<usize>();
            let mut remaining = LIMIT;
            while input.peek().is_some() {
                let row = csv::record(&mut input).ok_or_else(bad)?;
                if row.len() == 1 && row[0].is_empty() {
                    continue;
                }
                if row.len() != header.len() || rows.len() >= 50_000 {
                    return Err(bad());
                }
                remaining = remaining
                    .checked_sub(header_cost)
                    .ok_or_else(|| invalid("CSV exceeds expanded size limit"))?;
                rows.push(Value::Object(
                    header
                        .iter()
                        .zip(row)
                        .map(|(k, mut v)| (k.trim().into(), Value::String(std::mem::take(&mut *v))))
                        .collect(),
                ));
            }
            Value::Array(rows)
        }
    };
    Ok(Document(root))
}

pub(super) fn empty(mode: AiImportResolutionMode) -> AiImportLocalResult {
    AiImportLocalResult {
        preview: ConnectionImportPreview {
            source: SOURCE,
            total: 0,
            importable: 0,
            duplicates: 0,
            warnings: 0,
            errors: vec![],
            drafts: vec![],
            master_password_required: false,
            saved_passwords_matched: 0,
            notices: vec![],
        },
        staged_passwords: Default::default(),
        omitted_passwords: 0,
        resolved_via: mode,
    }
}

impl AiImportLocalResult {
    pub(super) fn push(
        &mut self,
        mut draft: ImportedConnectionDraft,
        password: Option<Zeroizing<String>>,
        names: &HashSet<String>,
    ) {
        let p = &mut self.preview;
        // An opaque ID binds a staged secret to this preview, not to an endpoint or array index.
        draft.id = Uuid::new_v4().to_string();
        draft.duplicate = names.contains(&draft.name);
        if let Some(secret) = password.filter(|s| draft.importable && !s.is_empty()) {
            self.staged_passwords.insert(draft.id.clone(), secret);
            draft.has_password = true;
            draft.has_saved_password = true;
            p.saved_passwords_matched += 1;
        }
        p.total += 1;
        p.importable += usize::from(draft.importable);
        p.duplicates += usize::from(draft.duplicate);
        p.warnings += draft.warnings.len();
        p.drafts.push(draft);
    }
}

pub(super) fn safe(value: &str) -> bool {
    !value.contains("-----BEGIN")
        && !value.contains('\0')
        && !value.contains("://")
        && !inspect::contains_secret(value)
}

pub fn preview_direct_ai_entries(
    entries: Vec<AiDirectImportEntry>,
    existing_names: &HashSet<String>,
    include_passwords: bool,
) -> AiImportLocalResult {
    let mut result = empty(AiImportResolutionMode::AiDirectText);
    for entry in entries {
        let port = entry.port.map(|p| p.to_string()).unwrap_or_default();
        let site = export::Site {
            host: &entry.host,
            port: &port,
            name: entry.name.as_deref().unwrap_or_default(),
            group: entry.group.as_deref().unwrap_or_default(),
            user: entry.username.as_deref().unwrap_or_default(),
            domain: entry.domain.as_deref().unwrap_or_default(),
            remote: entry.initial_remote_path.as_deref().unwrap_or_default(),
            ..Default::default()
        };
        if [
            site.name,
            site.host,
            site.group,
            site.user,
            site.domain,
            site.remote,
        ]
        .iter()
        .all(|s| {
            safe(s)
                && !entry
                    .password
                    .as_ref()
                    .is_some_and(|p| !p.is_empty() && p.as_str() == *s)
        }) && let Ok(draft) = site.draft(
            SOURCE,
            Path::new("import"),
            entry.protocol.unwrap_or_default(),
        ) {
            result.push(
                draft,
                entry.password.filter(|_| include_passwords),
                existing_names,
            );
        } else {
            result.preview.errors.push(ConnectionImportErrorInfo {
                source_path: "import".into(),
                message: "Invalid connection metadata".into(),
            });
        }
    }
    result
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn rows<'a>(v: &'a Value, field: &str) -> Vec<&'a Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(m) if at(v, field).is_none() => {
            m.values().filter(|v| v.is_object()).collect()
        }
        _ => vec![v],
    }
}

fn visit_tree<'a>(
    v: &'a Value,
    tree: &GroupTree,
    host: &str,
    parent: &str,
    depth: usize,
    output: &mut Vec<(&'a Value, String)>,
    budget: &mut usize,
) -> Result<(), Error> {
    if depth > 64 || parent.len() > 4096 {
        return Err(invalid("Invalid folder hierarchy"));
    }
    let marker = if at(v, &tree.children_field).is_some() {
        &tree.children_field
    } else {
        &tree.items_field
    };
    for folder in rows(v, marker) {
        let name = at(folder, &tree.group_name_field)
            .and_then(scalar)
            .unwrap_or_default();
        let path = export::folder(parent, &name);
        if path.len() > 4096 {
            return Err(invalid("Invalid folder hierarchy"));
        }
        if let Some(items) = at(folder, &tree.items_field) {
            for item in rows(items, host) {
                if output.len() >= 50_000 {
                    return Err(invalid("Too many records"));
                }
                *budget = budget
                    .checked_sub(path.len())
                    .ok_or_else(|| invalid("Folder paths exceed size limit"))?;
                output.push((item, path.clone()));
            }
        }
        if let Some(children) = at(folder, &tree.children_field) {
            visit_tree(children, tree, host, &path, depth + 1, output, budget)?;
        }
    }
    Ok(())
}

fn secret_field(path: &str) -> bool {
    path.split(['.', '[', ']']).any(|key| {
        let k = normalize_key(key);
        export::password_field(&k)
            || ["secret", "token", "privatekey", "apikey", "credential"]
                .iter()
                .any(|s| k.contains(s))
    })
}

pub fn execute_mapping_recipe(
    prepared: &AiImportPreparedPayload,
    recipe: &MappingRecipe,
    include_passwords: bool,
    existing_names: &HashSet<String>,
) -> Result<AiImportLocalResult, Error> {
    execute_mapping_recipe_with_passphrase(
        prepared,
        recipe,
        include_passwords,
        None,
        existing_names,
    )
}

const PASSWORD_FAILURE: &str = "Cannot decrypt imported password";

impl ConnectionImportError {
    pub fn is_ai_password_decryption_failure(&self) -> bool {
        matches!(self, Self::Parse { message, .. } if message == PASSWORD_FAILURE)
    }
}

pub fn execute_mapping_recipe_with_passphrase(
    prepared: &AiImportPreparedPayload,
    recipe: &MappingRecipe,
    include_passwords: bool,
    passphrase: Option<&Zeroizing<String>>,
    existing_names: &HashSet<String>,
) -> Result<AiImportLocalResult, Error> {
    let text =
        std::str::from_utf8(&prepared.raw_bytes).map_err(|_| invalid("Expected UTF-8 text"))?;
    let doc = parse(text, recipe.format)?;
    map(
        &doc.0,
        recipe,
        include_passwords && prepared.include_passwords,
        passphrase,
        existing_names,
    )
}

pub(super) fn map(
    root: &Value,
    recipe: &MappingRecipe,
    include: bool,
    passphrase: Option<&Zeroizing<String>>,
    names: &HashSet<String>,
) -> Result<AiImportLocalResult, Error> {
    let failed = || invalid(PASSWORD_FAILURE);
    let mut decryptor = match recipe.password_decrypt.as_ref().filter(|_| include) {
        Some(spec) => Some(decrypt::Decryptor::new(
            spec,
            passphrase.ok_or_else(failed)?,
        )),
        None => None,
    };
    let bad = || invalid("Invalid or unsafe field mapping");
    let fields = &recipe.fields;
    if recipe
        .records_path
        .as_ref()
        .is_some_and(|p| secret_field(p))
    {
        return Err(bad());
    }
    let host = fields
        .host
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(bad)?;
    let source = at(root, recipe.records_path.as_deref().unwrap_or("")).ok_or_else(bad)?;
    let mut groups = HashMap::new();
    if let Some(g) = &recipe.group_lookup {
        if recipe.group_tree.is_some()
            || g.parent_id_field.as_ref().is_some_and(|s| secret_field(s))
            || [
                &g.name_field,
                &g.id_field,
                &g.groups_path,
                &g.group_id_field,
            ]
            .iter()
            .any(|s| secret_field(s))
        {
            return Err(bad());
        }
        for row in rows(at(root, &g.groups_path).ok_or_else(bad)?, &g.id_field) {
            let id = at(row, &g.id_field).and_then(scalar).ok_or_else(bad)?;
            let name = at(row, &g.name_field).and_then(scalar).ok_or_else(bad)?;
            let parent = g
                .parent_id_field
                .as_ref()
                .and_then(|p| at(row, p))
                .and_then(scalar);
            if groups.insert(id, (name, parent)).is_some() {
                return Err(bad());
            }
        }
    }
    let mut records = Vec::new();
    if let Some(t) = &recipe.group_tree {
        if [&t.group_name_field, &t.items_field, &t.children_field]
            .iter()
            .any(|s| s.is_empty() || secret_field(s))
        {
            return Err(bad());
        }
        let mut budget = LIMIT;
        visit_tree(source, t, host, "", 0, &mut records, &mut budget)?;
    } else {
        records.extend(rows(source, host).into_iter().map(|r| (r, String::new())));
    }
    if records.is_empty() || records.len() > 50_000 {
        return Err(bad());
    }
    let mut result = empty(AiImportResolutionMode::AiMapped);
    let mut budget = LIMIT;
    for (row, mut group) in records {
        let raw = fields
            .password
            .as_ref()
            .and_then(|k| at(row, k))
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty());
        let lookup = |path: &str| {
            if path.starts_with("$.") {
                at(root, path)
            } else {
                at(row, path).or_else(|| at(root, path))
            }
        };
        let mut ciphertext = None;
        let password = if let (Some(dec), Some(spec)) = (&mut decryptor, &recipe.password_decrypt) {
            let missing = match &spec.ciphertext {
                RecipeValueSource::BinarySlice { .. } => raw.is_none(),
                RecipeValueSource::JsonPath { path, .. } => {
                    ciphertext = match lookup(path) {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(v.as_str().ok_or_else(failed)?).filter(|s| !s.is_empty()),
                    };
                    ciphertext.is_none()
                }
                RecipeValueSource::Literal { value, .. } => value.is_empty(),
                RecipeValueSource::DerivedIv => return Err(failed()),
            };
            if missing && raw.is_none() {
                None
            } else {
                let bytes = dec
                    .decrypt(raw.unwrap_or_default().as_bytes(), |path| {
                        lookup(path)?.as_str()
                    })
                    .map_err(|_| failed())?;
                let secret = std::str::from_utf8(&bytes).map_err(|_| failed())?;
                if secret.is_empty() || secret.contains('\0') {
                    return Err(failed());
                }
                Some(Zeroizing::new(secret.to_owned()))
            }
        } else {
            raw.filter(|_| include)
                .map(|s| Zeroizing::new(s.to_owned()))
        };
        let is_secret = |s: &str| {
            raw == Some(s)
                || ciphertext == Some(s)
                || password.as_ref().is_some_and(|p| p.as_str() == s)
        };
        // Model-selected paths are untrusted, including aliases of a password field.
        let get = |path: &Option<String>| -> Result<String, Error> {
            let Some(path) = path else {
                return Ok(String::new());
            };
            if secret_field(path) {
                return Err(bad());
            }
            let Some(value) = at(row, path) else {
                return Ok(String::new());
            };
            let s = if let Some(items) = value.as_array() {
                items
                    .iter()
                    .filter_map(scalar)
                    .collect::<Vec<_>>()
                    .join(",")
            } else {
                scalar(value).unwrap_or_default()
            };
            if !safe(&s) || is_secret(&s) {
                return Err(bad());
            }
            Ok(s)
        };
        if let Some(g) = &recipe.group_lookup {
            let mut id = at(row, &g.group_id_field).and_then(scalar);
            let mut depth = 0;
            while let Some((name, parent)) = id.as_ref().and_then(|id| groups.get(id)) {
                depth += 1;
                if depth > 64 || group.len() + name.len() > 4096 {
                    return Err(bad());
                }
                group = export::folder(name, &group);
                id = parent.clone();
            }
        } else if group.is_empty() {
            group = get(&fields.group)?;
        }
        if !safe(&group) || is_secret(&group) {
            return Err(bad());
        }
        budget = budget.checked_sub(group.len()).ok_or_else(bad)?;
        let protocol = get(&fields.protocol)?;
        let protocol = if protocol.trim().is_empty() {
            recipe.default_protocol.unwrap_or_default()
        } else {
            recipe
                .protocol_map
                .get(&protocol)
                .copied()
                .or_else(|| export::protocol(&protocol))
                .ok_or_else(bad)?
        };
        let mut draft = export::Site {
            host: &get(&fields.host)?,
            name: &get(&fields.name)?,
            user: &get(&fields.username)?,
            port: &get(&fields.port)?,
            domain: &get(&fields.domain)?,
            remote: &get(&fields.initial_remote_path)?,
            key: &get(&fields.key_path)?,
            tags: &get(&fields.tags)?,
            group: &group,
            ..Default::default()
        }
        .draft(SOURCE, Path::new("import"), protocol)?;
        draft.note = Some(get(&fields.note)?).filter(|s| !s.trim().is_empty());
        if !include && raw.is_some() && draft.importable {
            result.omitted_passwords += 1;
        }
        // Recipe imports prefer a mapped password; external JSON keeps explicit key auth.
        if password.as_ref().is_some_and(|p| !p.is_empty()) {
            draft.auth_type = ImportedConnectionAuthType::Password;
        }
        result.push(draft, password, names);
    }
    Ok(result)
}
