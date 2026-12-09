use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::PathBuf};

use serde_json::Value;

fn main() {
    println!("cargo:rerun-if-changed=locales");
    let mut catalogs = String::new();
    for locale in [
        "de", "en", "es-ES", "fr-FR", "it", "ja", "ko", "pt-BR", "vi", "zh-CN", "zh-TW",
    ] {
        let mut entries = BTreeMap::new();
        for part in [
            "ai",
            "common",
            "connections",
            "et",
            "eventLog",
            "fileManager",
            "forwards",
            "graphics",
            "ide",
            "menu",
            "modals",
            "mosh",
            "profiler",
            "sessionManager",
            "settings",
            "settings_view",
            "sftp",
            "sidebar",
            "ssh",
            "terminal",
        ] {
            let path = format!("locales/{locale}/{part}.json");
            println!("cargo:rerun-if-changed={path}");
            let source = fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
            let value =
                serde_json::from_slice(&source).unwrap_or_else(|error| panic!("{path}: {error}"));
            flatten_json("", value, &mut entries);
        }
        let name = locale.replace('-', "_").to_ascii_uppercase();
        writeln!(catalogs, "const {name}_ENTRIES: &[(&str, &str)] = &[").unwrap();
        for (key, message) in entries {
            writeln!(catalogs, "    ({key:?}, {message:?}),").unwrap();
        }
        catalogs.push_str("];\n");
    }
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("catalogs.rs");
    fs::write(path, catalogs).unwrap();
}

fn flatten_json(prefix: &str, value: Value, entries: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                let key = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_json(&key, child, entries);
            }
        }
        Value::String(message) => {
            let previous = entries.insert(prefix.to_owned(), message);
            assert!(previous.is_none(), "duplicate native locale key: {prefix}");
        }
        _ => {}
    }
}
