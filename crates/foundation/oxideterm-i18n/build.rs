use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use flate2::{Compression, write::ZlibEncoder};
use serde_json::Value;

const ABSENT_ENTRY_LEN: u32 = u32::MAX;

const LOCALES: &[&str] = &[
    "de", "en", "es-ES", "fr-FR", "id", "it", "ja", "ko", "pl", "pt-BR", "ru", "tr", "uk", "vi",
    "zh-CN", "zh-TW",
];

const PARTS: &[&str] = &[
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
];

fn main() {
    println!("cargo:rerun-if-changed=locales");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());

    let mut locale_entries: Vec<(&str, BTreeMap<String, String>)> =
        Vec::with_capacity(LOCALES.len());

    for &locale in LOCALES {
        let mut entries = BTreeMap::new();
        for &part in PARTS {
            let path = format!("locales/{locale}/{part}.json");
            println!("cargo:rerun-if-changed={path}");
            let source = fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
            let value =
                serde_json::from_slice(&source).unwrap_or_else(|error| panic!("{path}: {error}"));
            flatten_json("", value, &mut entries);
        }
        locale_entries.push((locale, entries));
    }

    // The catalogs outlive serialization; the union needs no copies of key text.
    let mut all_keys = BTreeSet::new();
    for (_, entries) in &locale_entries {
        all_keys.extend(entries.keys().map(String::as_str));
    }
    let sorted_keys: Vec<&str> = all_keys.into_iter().collect();
    write_compressed_table(
        &out_dir.join("keys.bin.zlib"),
        sorted_keys.iter().copied().map(Some),
    );

    let mut catalogs = String::from(
        "const KEYS_BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/keys.bin.zlib\"));\n",
    );
    for (locale, entries) in &locale_entries {
        let file_name = format!("{locale}.bin.zlib");
        write_compressed_table(
            &out_dir.join(&file_name),
            sorted_keys
                .iter()
                .map(|&key| entries.get(key).map(String::as_str)),
        );
        let const_name = locale.replace('-', "_").to_ascii_uppercase();
        writeln!(
            catalogs,
            "const {const_name}_BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file_name}\"));"
        )
        .unwrap();
    }

    write_if_changed(&out_dir.join("catalogs.rs"), catalogs.as_bytes());
}

// A locale edit reruns the whole build script. Preserve the timestamps of
// unchanged include! and include_bytes! inputs, including the shared key table.
fn write_if_changed(path: &Path, bytes: &[u8]) {
    match fs::read(path) {
        Ok(existing) if existing == bytes => return,
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("{}: {error}", path.display()),
    }
    fs::write(path, bytes).unwrap();
}

/// Encodes a table as `[count: u32][len_or_absent: u32 * count][utf8 payload]`
/// and zlib-compresses it so unused locales stay compact and out of RAM.
fn write_compressed_table<'a>(path: &Path, items: impl ExactSizeIterator<Item = Option<&'a str>>) {
    let count = u32::try_from(items.len()).expect("i18n catalog entry count overflows u32");
    let mut header = Vec::with_capacity(4 + items.len() * 4);
    header.extend_from_slice(&count.to_le_bytes());
    let mut payload = Vec::new();

    for item in items {
        match item {
            Some(text) => {
                let len = u32::try_from(text.len()).expect("i18n entry length overflows u32");
                assert!(
                    len != ABSENT_ENTRY_LEN,
                    "i18n entry length collided with absent sentinel"
                );
                header.extend_from_slice(&len.to_le_bytes());
                payload.extend_from_slice(text.as_bytes());
            }
            None => {
                header.extend_from_slice(&ABSENT_ENTRY_LEN.to_le_bytes());
            }
        }
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&header).unwrap();
    encoder.write_all(&payload).unwrap();
    let compressed = encoder.finish().unwrap();
    write_if_changed(path, &compressed);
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
