// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Registry tests covering package install, validation, and runtime contributions.

use super::*;

#[test]
fn discovery_validates_terminal_entries_source_actions_and_credential_fields() {
    let manifest = serde_json::json!({
        "id":"org.example.inventory","name":"Inventory","version":"1.0.0",
        "runtime":{"kind":"process","entry":"bin/provider"},"engines":{"oxideterm":">=2.2.4"},
        "permissions":{"capabilities":["ui.write","credentials.raw.read"]},
        "contributes":{"discoveryProviders":[{"id":"hosts","title":"Hosts","icon":"server","protocolVersion":1,
            "recommendedRefreshIntervalMinutes":10,
            "sourceActions":[{"id":"configure","title":"@configure","field":"root/site"},{"id":"inspect","title":"@inspect"}],
            "launchKinds":["terminal","ssh"],"terminalEntry":"bin/terminal","form":{"controls":[{"kind":"text","id":"site","use":"catalog"}]}}]}});
    let directory = unique_temp_dir("discovery-contributions");
    fs::create_dir_all(directory.join("bin")).unwrap();
    fs::write(directory.join("bin/terminal"), []).unwrap();
    let mut common = manifest["contributes"]["discoveryProviders"][0].clone();
    common["id"] = serde_json::json!("common");
    common["form"] = serde_json::json!({});
    common["sourceActions"] = serde_json::json!([]);
    for (pointer, replacement, error) in [
        (
            "/sourceActions/1/id",
            serde_json::json!("configure"),
            "duplicate discovery source action",
        ),
        (
            "/sourceActions/0/title",
            serde_json::json!(""),
            "sourceActions.title",
        ),
        (
            "/sourceActions/0/field",
            serde_json::json!("wrong/site"),
            "source action field",
        ),
        ("/terminalEntry", serde_json::Value::Null, "terminalEntry"),
        (
            "/recommendedRefreshIntervalMinutes",
            serde_json::json!(0),
            "Unsupported discovery provider declaration",
        ),
        (
            "/form/controls/0/kind",
            serde_json::json!("password"),
            "secretScope",
        ),
        (
            "/form/controls/0/use",
            serde_json::json!("private"),
            "discovery form",
        ),
    ] {
        let mut invalid = manifest.clone();
        *invalid["contributes"]["discoveryProviders"][0]
            .pointer_mut(pointer)
            .unwrap() = replacement;
        invalid["contributes"]["discoveryProviders"]
            .as_array_mut()
            .unwrap()
            .push(common.clone());
        let (installed, warnings) =
            discovery_providers::parse_manifest(&invalid.to_string(), &directory).unwrap();
        let available = installed
            .contributes
            .unwrap()
            .discovery_providers
            .into_iter()
            .map(|p| p.id)
            .collect::<Vec<_>>();
        assert_eq!(available, ["common"], "{pointer}");
        assert!(
            matches!(warnings.as_slice(), [reason] if reason.contains(error)),
            "{pointer}: {warnings:?}"
        );
    }
    let mut scoped = manifest.clone();
    scoped["contributes"]["discoveryProviders"][0]["form"]["controls"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"kind":"password","id":"token","secretScope":["root/site"]}));
    let parse = |manifest: &serde_json::Value| {
        discovery_providers::parse_manifest(&manifest.to_string(), &directory).unwrap()
    };
    let (installed, warnings) = parse(&scoped);
    assert!(warnings.is_empty());
    assert_eq!(
        installed.contributes.unwrap().discovery_providers[0].id,
        "hosts"
    );
    for scope in ["root/token", "root/missing"] {
        let mut invalid = scoped.clone();
        invalid["contributes"]["discoveryProviders"][0]["form"]["controls"][1]["secretScope"] =
            serde_json::json!([scope]);
        assert!(parse(&invalid).1[0].contains("non-secret fields"));
    }
    scoped["permissions"]["capabilities"] = serde_json::json!(["ui.write"]);
    assert!(parse(&scoped).1[0].contains("credentials.raw.read"));
    let declarations = serde_json::json!([
        common.clone(), common.clone(),
        {"id":"future","launchKinds":["futureTransport"]},
        {"id":"missing","title":"Missing","icon":"terminal","protocolVersion":1,"launchKinds":["terminal"],"form":{},"terminalEntry":"bin/missing"},
        manifest["contributes"]["discoveryProviders"][0].clone()
    ]);
    let mut mixed = manifest;
    mixed["contributes"]["discoveryProviders"] = declarations;
    fs::write(directory.join(PLUGIN_MANIFEST_FILENAME), mixed.to_string()).unwrap();
    fs::write(directory.join("bin/provider"), []).unwrap();
    let (installed, warnings) =
        load_native_plugin_manifest(&directory, &Default::default()).unwrap();
    let ids = installed
        .manifest
        .contributes
        .unwrap()
        .discovery_providers
        .into_iter()
        .map(|p| p.id)
        .collect::<Vec<_>>();
    assert_eq!(ids, ["hosts"]);
    assert_eq!(warnings.len(), 4);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn connection_declarations_validate_provider_permissions_and_form_boundaries() {
    let mut manifest = minimal_manifest();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Process,
        entry: "bin/provider".into(),
    });
    manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
        oxideterm: Some(">2.2.4".into()),
    });
    manifest.permissions.capabilities = vec!["ui.write".into(), "credentials.raw.read".into()];
    manifest.contributes = Some(
        serde_json::from_value(serde_json::json!({"connections":[{
            "id":"device", "title":"Device", "icon":"plug", "badge":"PG", "terminalEntry":"bin/terminal",
            "form":{"controls":[
                {"kind":"password","id":"token"},
                {"kind":"textarea","id":"body"},
                {"kind":"button","id":"run","label":"Run"}
            ]}
        }]}))
        .unwrap(),
    );
    let conn = &manifest
        .contributes
        .as_ref()
        .unwrap()
        .connections
        .as_ref()
        .unwrap()[0];
    assert_eq!(conn.badge.as_deref(), Some("PG"));
    assert!(conn.supports_reconnect);
    assert!(conn.keep_alive_in_sidebar);
    validate_native_plugin_manifest(&manifest).unwrap();
    let valid = manifest.clone();
    manifest
        .permissions
        .capabilities
        .retain(|c| c != "credentials.raw.read");
    assert_eq!(
        validate_native_plugin_manifest(&manifest).unwrap_err(),
        "Connection password fields require credentials.raw.read"
    );
    for (field, value, expected) in [
        (
            "badge",
            serde_json::json!("   "),
            "1 to 16 printable characters",
        ),
        (
            "badge",
            serde_json::json!("TOO-LONG-PROTOCOL-BADGE"),
            "1 to 16 printable characters",
        ),
        (
            "badge",
            serde_json::json!("PG\n"),
            "1 to 16 printable characters",
        ),
        (
            "terminalEntry",
            serde_json::json!("../outside"),
            "escape the plugin directory",
        ),
        (
            "form",
            serde_json::json!({"sections":[{"id":"__profile","controls":[{"kind":"text","id":"name"}]}]}),
            "section ID",
        ),
        (
            "form",
            serde_json::json!({"controls":[{
                "kind":"textWorkbench","id":"tools",
                "options":[{"label":"Encode","value":{"command":"base64.encode"}}]
            }]}),
            "fields and layout",
        ),
        (
            "form",
            serde_json::json!({"controls":[{"kind":"text","id":"a/b"}]}),
            "slashes",
        ),
    ] {
        let mut serialized = serde_json::to_value(&valid).unwrap();
        serialized["contributes"]["connections"][0][field] = value;
        let invalid = serde_json::from_value(serialized).unwrap();
        let error = validate_native_plugin_manifest(&invalid).unwrap_err();
        assert!(error.contains(expected), "{field}: {error}");
    }
}

#[test]
fn terminal_hook_declarations_require_their_capabilities() {
    let mut manifest = minimal_manifest();
    manifest.contributes = Some(
        serde_json::from_value(serde_json::json!({
            "terminalHooks": {"inputInterceptor": true, "outputProcessor": true}
        }))
        .unwrap(),
    );
    // Hooks without any capability declaration fail with the mirrored gate.
    assert_eq!(
        validate_native_plugin_manifest(&manifest).unwrap_err(),
        "contributes.terminalHooks.inputInterceptor requires the terminal.content.read and terminal.write capabilities"
    );
    manifest.permissions.capabilities = vec!["terminal.write".into()];
    assert_eq!(
        validate_native_plugin_manifest(&manifest).unwrap_err(),
        "contributes.terminalHooks.inputInterceptor requires the terminal.content.read and terminal.write capabilities"
    );
    // Both interceptor capabilities satisfy the interceptor but the output
    // processor still needs terminal.content.read alone to pass everything.
    manifest.permissions.capabilities =
        vec!["terminal.content.read".into(), "terminal.write".into()];
    validate_native_plugin_manifest(&manifest).unwrap();
    manifest.contributes = Some(
        serde_json::from_value(serde_json::json!({
            "terminalHooks": {"outputProcessor": true}
        }))
        .unwrap(),
    );
    manifest.permissions.capabilities = vec!["terminal.write".into()];
    assert_eq!(
        validate_native_plugin_manifest(&manifest).unwrap_err(),
        "contributes.terminalHooks.outputProcessor requires the terminal.content.read capability"
    );
    manifest.permissions.capabilities = vec!["terminal.content.read".into()];
    validate_native_plugin_manifest(&manifest).unwrap();
    // Declaring no hooks keeps manifests without capabilities valid.
    manifest.contributes =
        Some(serde_json::from_value(serde_json::json!({"terminalHooks": {}})).unwrap());
    manifest.permissions.capabilities.clear();
    validate_native_plugin_manifest(&manifest).unwrap();
}

use std::io::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) fn minimal_manifest() -> NativePluginManifest {
    NativePluginManifest {
        id: "com.example.demo".to_string(),
        name: "Demo".to_string(),
        version: "1.0.0".to_string(),
        description: None,
        author: None,
        license: None,
        license_url: None,
        tags: None,
        main: None,
        engines: None,
        manifest_version: None,
        format: None,
        assets: None,
        styles: None,
        shared_dependencies: None,
        repository: None,
        checksum: None,
        contributes: None,
        locales: None,
        runtime: None,
        permissions: NativePluginPermissions::default(),
    }
}

fn plugin_package(entries: &[(&str, String)]) -> Vec<u8> {
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    let options = SimpleFileOptions::default();
    for (path, content) in entries {
        zip.start_file(path, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn plugin_tarball(entries: &[(&str, tar::EntryType, u32, &[u8])]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(encoder);
    for &(name, kind, mode, contents) in entries {
        let mut header = tar::Header::new_gnu();
        // Write names as supplied so malformed paths reach the registry validator.
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(kind);
        header.set_mode(mode);
        if matches!(kind, tar::EntryType::Symlink | tar::EntryType::Link) {
            header.set_link_name("plugin.json").unwrap();
        }
        header.set_size(contents.len() as u64);
        header.set_cksum();
        archive.append(&header, contents).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

#[cfg(unix)]
fn executable_plugin_package() -> Vec<u8> {
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    zip.start_file("plugin.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(
        serde_json::json!({
            "id": "com.example.executable",
            "name": "Executable Demo",
            "version": "1.0.0",
            "runtime": {
                "kind": "process",
                "entry": "bin/plugin"
            }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    zip.start_file(
        "bin/plugin",
        SimpleFileOptions::default().unix_permissions(0o755),
    )
    .unwrap();
    zip.write_all(b"#!/bin/sh\n").unwrap();
    zip.finish().unwrap().into_inner()
}

fn manifest_json(id: &str, version: &str) -> String {
    serde_json::json!({
        "id": id,
        "name": "Packaged Demo",
        "version": version,
        "contributes": {
            "settings": [{
                "id": "enabled",
                "type": "boolean",
                "default": true,
                "title": "Enabled"
            }]
        }
    })
    .to_string()
}

#[test]
fn plugin_paths_cannot_escape_install_directory() {
    assert!(validate_plugin_relative_path("panel/native.json").is_ok());
    assert!(validate_plugin_relative_path("../secret").is_err());
    assert!(validate_plugin_relative_path("/tmp/plugin.wasm").is_err());
    assert!(validate_native_plugin_package_url("https://example.invalid/plugin.zip").is_ok());
    assert!(validate_native_plugin_package_url("file:///tmp/plugin.zip").is_err());
}

#[test]
fn background_pack_install_update_and_uninstall_preserve_gallery_ownership() {
    let directory = unique_temp_dir("background-pack");
    let settings = directory.join("portable-profile/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, "appearance remains unchanged").unwrap();
    let id = "com.example.backgrounds";
    let make_package = |version: &str, include_night: bool| {
        let mut entries = vec![
            (
                "plugin.json",
                serde_json::json!({
                    "id": id, "name": "Backgrounds", "version": version,
                    "engines": {"oxideterm": ">=2.2.2"},
                    "contributes": {"backgrounds": ["assets/dawn.mp4", "assets/night.mp4"]}
                })
                .to_string(),
            ),
            ("assets/dawn.mp4", format!("dawn {version}")),
        ];
        if include_night {
            entries.push(("assets/night.mp4", format!("night {version}")));
        }
        plugin_package(&entries)
    };
    let install = |version: &str, include_night: bool, overwrite: bool| {
        NativePluginRegistry::install_managed_plugin_package(
            &settings,
            id,
            None,
            &make_package(version, include_night),
            overwrite,
        )
    };
    let gallery = settings.parent().unwrap().join("backgrounds");
    let initial = install("1.0.0", true, false).unwrap();
    let initial_paths = [
        gallery.join("pack-com.example.backgrounds-1.0.0-dawn.mp4"),
        gallery.join("pack-com.example.backgrounds-1.0.0-night.mp4"),
    ];
    assert_eq!(initial.imported_backgrounds, initial_paths);
    assert_eq!(fs::read(&initial_paths[0]).unwrap(), b"dawn 1.0.0");
    assert_eq!(fs::read(&initial_paths[1]).unwrap(), b"night 1.0.0");
    fs::write(&initial_paths[0], b"user-owned copy").unwrap();
    assert_eq!(
        install("1.0.0", true, true).unwrap().imported_backgrounds,
        initial_paths
    );
    assert_eq!(fs::read(&initial_paths[0]).unwrap(), b"user-owned copy");
    assert_eq!(
        oxideterm_settings::list_background_images(&settings)
            .unwrap()
            .len(),
        2
    );

    let installed_directory = native_plugins_dir(&settings).join(id);
    let original_manifest = fs::read(installed_directory.join("plugin.json")).unwrap();
    assert!(
        install("2.0.0", false, true)
            .unwrap_err()
            .contains("missing")
    );
    assert_eq!(
        fs::read(installed_directory.join("plugin.json")).unwrap(),
        original_manifest
    );

    // A failed gallery copy must restore the old package and remove only new batch files.
    let blocked = gallery.join("pack-com.example.backgrounds-2.0.0-night.mp4");
    fs::create_dir(&blocked).unwrap();
    install("2.0.0", true, true).unwrap_err();
    assert_eq!(
        fs::read(installed_directory.join("plugin.json")).unwrap(),
        original_manifest
    );
    assert!(
        !gallery
            .join("pack-com.example.backgrounds-2.0.0-dawn.mp4")
            .exists()
    );
    assert_eq!(fs::read(&initial_paths[0]).unwrap(), b"user-owned copy");
    fs::remove_dir(&blocked).unwrap();

    let updated = install("2.0.0", true, true).unwrap();
    assert_eq!(
        fs::read(&updated.imported_backgrounds[0]).unwrap(),
        b"dawn 2.0.0"
    );
    assert_eq!(
        fs::read(&updated.imported_backgrounds[1]).unwrap(),
        b"night 2.0.0"
    );
    let mut registry = NativePluginRegistry::discover(&settings);
    assert_eq!(
        registry.plugins()[0].runtime_plan,
        NativePluginRuntimePlan::ManifestOnly
    );
    registry.uninstall_plugin(id, true).unwrap();
    assert!(!installed_directory.exists());
    assert_eq!(fs::read(&initial_paths[0]).unwrap(), b"user-owned copy");
    assert_eq!(fs::read(&initial_paths[1]).unwrap(), b"night 1.0.0");
    assert_eq!(
        fs::read(&updated.imported_backgrounds[0]).unwrap(),
        b"dawn 2.0.0"
    );
    assert_eq!(
        fs::read(&updated.imported_backgrounds[1]).unwrap(),
        b"night 2.0.0"
    );
    assert_eq!(
        fs::read_to_string(&settings).unwrap(),
        "appearance remains unchanged"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn background_pack_validation_rejects_unsafe_paths_and_executable_contributions() {
    let valid = serde_json::json!({
        "id": "com.example.backgrounds", "name": "Backgrounds", "version": "1.0.0",
        "engines": {"oxideterm": ">=2.2.2"},
        "contributes": {"backgrounds": ["assets/dawn.mp4"]}
    });
    for (field, value) in [
        (
            "/contributes/backgrounds",
            serde_json::json!(["../dawn.mp4"]),
        ),
        (
            "/contributes/backgrounds",
            serde_json::json!(["C:/dawn.mp4"]),
        ),
        (
            "/contributes/backgrounds",
            serde_json::json!(["assets/dawn.exe"]),
        ),
        (
            "/contributes/backgrounds",
            serde_json::json!(["a/dawn.mp4", "b/DAWN.MP4"]),
        ),
        ("/contributes/backgrounds", serde_json::json!([])),
        ("/engines", serde_json::Value::Null),
        ("/version", serde_json::json!("../version")),
    ] {
        let mut manifest = valid.clone();
        *manifest.pointer_mut(field).unwrap() = value;
        let parsed = serde_json::from_value(manifest.clone()).unwrap();
        assert!(
            validate_native_plugin_manifest(&parsed).is_err(),
            "{manifest}"
        );
    }
    for extra in [
        serde_json::json!({"runtime": {"kind": "process", "entry": "bin/plugin"}}),
        serde_json::json!({"permissions": {"capabilities": ["sessions.read"]}}),
        serde_json::json!({"contributes": {"backgrounds": ["assets/dawn.mp4"], "apiCommands": ["run"]}}),
    ] {
        let mut manifest = valid.clone();
        for (key, value) in extra.as_object().unwrap() {
            manifest[key] = value.clone();
        }
        let parsed = serde_json::from_value(manifest.clone()).unwrap();
        assert!(
            validate_native_plugin_manifest(&parsed).is_err(),
            "{manifest}"
        );
    }
}

#[test]
fn language_packages_validate_assets_and_follow_install_update_disable_uninstall() {
    let directory = unique_temp_dir("language-package");
    let settings = directory.join("settings.json");
    let package =
        include_bytes!("../../../editor/oxideterm-editor-syntax/tests/fixtures/elixir.zip");
    let id = "com.oxideterm.language.elixir";
    NativePluginRegistry::install_managed_plugin_package(&settings, id, None, package, false)
        .unwrap();
    let mut registry = NativePluginRegistry::discover(&settings);
    assert_eq!(
        registry.plugins()[0]
            .manifest
            .contributes
            .as_ref()
            .unwrap()
            .language
            .as_ref()
            .unwrap()
            .definition
            .id,
        "elixir"
    );
    registry.set_plugin_enabled(id, false).unwrap();
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    registry.set_plugin_enabled(id, true).unwrap();
    assert_eq!(
        registry.plugins()[0].state,
        NativePluginState::ReadyManifestOnly
    );
    for corrupt in [true, false] {
        use std::io::Read as _;
        let mut source = zip::ZipArchive::new(Cursor::new(package)).unwrap();
        let mut updated = ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..source.len() {
            let mut entry = source.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if entry.name() == "plugin.json" {
                let mut manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                manifest["version"] = serde_json::json!("0.2.0");
                manifest["contributes"]["language"]["id"] = serde_json::json!("custom-elixir");
                manifest["contributes"]["language"]["grammarName"] = serde_json::json!("elixir");
                manifest["contributes"]["language"]["extensions"] =
                    serde_json::json!(["custom.ex"]);
                bytes = serde_json::to_vec(&manifest).unwrap();
            }
            if corrupt && entry.name() == "highlights.scm" {
                bytes = b"(integer) @string".to_vec();
            }
            updated
                .start_file(entry.name(), SimpleFileOptions::default())
                .unwrap();
            updated.write_all(&bytes).unwrap();
        }
        let updated = updated.finish().unwrap().into_inner();
        let result = NativePluginRegistry::install_managed_plugin_package(
            &settings, id, None, &updated, true,
        );
        if corrupt {
            assert!(result.unwrap_err().contains("checksum mismatch"));
            assert_eq!(
                NativePluginRegistry::discover(&settings).plugins()[0]
                    .manifest
                    .version,
                "0.1.0"
            );
        } else {
            result.unwrap();
            registry = NativePluginRegistry::discover(&settings);
            assert_eq!(registry.plugins()[0].manifest.version, "0.2.0");
            assert_eq!(
                registry.plugins()[0].state,
                NativePluginState::ReadyManifestOnly
            );
            let definition = &registry.plugins()[0]
                .manifest
                .contributes
                .as_ref()
                .unwrap()
                .language
                .as_ref()
                .unwrap()
                .definition;
            assert_eq!(definition.id, "custom-elixir");
            assert_eq!(definition.grammar_name.as_deref(), Some("elixir"));
            assert_eq!(definition.extensions, ["custom.ex"]);
        }
    }
    registry.uninstall_plugin(id, false).unwrap();
    assert!(!native_plugins_dir(&settings).join(id).exists());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn language_icon_assets_are_validated_on_install_and_verified_on_load() {
    use std::io::Read as _;

    let directory = unique_temp_dir("language-icon-assets");
    let settings = directory.join("settings.json");
    let package =
        include_bytes!("../../../editor/oxideterm-editor-syntax/tests/fixtures/elixir.zip");
    let id = "com.oxideterm.language.elixir";
    let dark_svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><circle cx=\"8\" cy=\"8\" r=\"6\"/></svg>".to_vec();
    let light_svg = b"<?xml version=\"1.0\"?><!-- light --><svg viewBox=\"0 0 16 16\"><rect width=\"12\" height=\"12\"/></svg>".to_vec();
    let dark_sha = install::native_plugin_sha256_hex(&dark_svg);
    let light_sha = install::native_plugin_sha256_hex(&light_svg);

    let build_package = |mutate: &dyn Fn(&mut serde_json::Value), extra_files: &[(&str, &[u8])]| {
        let mut source = zip::ZipArchive::new(Cursor::new(package)).unwrap();
        let mut updated = ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..source.len() {
            let mut entry = source.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if entry.name() == "plugin.json" {
                let mut manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                mutate(&mut manifest);
                bytes = serde_json::to_vec(&manifest).unwrap();
            }
            updated
                .start_file(entry.name(), SimpleFileOptions::default())
                .unwrap();
            updated.write_all(&bytes).unwrap();
        }
        for (path, bytes) in extra_files {
            updated
                .start_file(*path, SimpleFileOptions::default())
                .unwrap();
            updated.write_all(bytes).unwrap();
        }
        updated.finish().unwrap().into_inner()
    };

    // Missing checksum, iconLight without icon, non-SVG extension, non-SVG payload, checksum mismatch, and oversized SVG must fail install.
    let non_svg = b"<html><body>not an svg</body></html>";
    let non_svg_sha = install::native_plugin_sha256_hex(non_svg);
    let oversized_svg = format!(
        "<svg>{}</svg>",
        "a".repeat(NATIVE_PLUGIN_LANGUAGE_ICON_MAX_BYTES as usize)
    );
    let oversized_sha = install::native_plugin_sha256_hex(oversized_svg.as_bytes());
    let invalid_cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "missing iconSha256",
            build_package(
                &|manifest| {
                    manifest["contributes"]["language"]["icon"] =
                        serde_json::json!("icons/exs.svg");
                },
                &[("icons/exs.svg", &dark_svg)],
            ),
            "declared together",
        ),
        (
            "iconLight without icon",
            build_package(
                &|manifest| {
                    manifest["contributes"]["language"]["iconLight"] =
                        serde_json::json!("icons/exs_light.svg");
                    manifest["contributes"]["language"]["iconLightSha256"] =
                        serde_json::json!(light_sha);
                },
                &[("icons/exs_light.svg", &light_svg)],
            ),
            "requires icon",
        ),
        (
            "non-svg extension",
            build_package(
                &|manifest| {
                    manifest["contributes"]["language"]["icon"] =
                        serde_json::json!("icons/exs.png");
                    manifest["contributes"]["language"]["iconSha256"] = serde_json::json!(dark_sha);
                },
                &[("icons/exs.png", &dark_svg)],
            ),
            "must be SVG",
        ),
        (
            "non-svg content",
            build_package(
                &|manifest| {
                    manifest["contributes"]["language"]["icon"] =
                        serde_json::json!("icons/exs.svg");
                    manifest["contributes"]["language"]["iconSha256"] =
                        serde_json::json!(non_svg_sha);
                },
                &[("icons/exs.svg", non_svg)],
            ),
            "root element must be <svg>",
        ),
        (
            "checksum mismatch",
            build_package(
                &|manifest| {
                    manifest["contributes"]["language"]["icon"] =
                        serde_json::json!("icons/exs.svg");
                    manifest["contributes"]["language"]["iconSha256"] =
                        serde_json::json!(light_sha);
                },
                &[("icons/exs.svg", &dark_svg)],
            ),
            "checksum mismatch",
        ),
        (
            "oversized svg",
            build_package(
                &|manifest| {
                    manifest["contributes"]["language"]["icon"] =
                        serde_json::json!("icons/exs.svg");
                    manifest["contributes"]["language"]["iconSha256"] =
                        serde_json::json!(oversized_sha);
                },
                &[("icons/exs.svg", oversized_svg.as_bytes())],
            ),
            "size or checksum mismatch",
        ),
    ];
    for (label, bytes, expected_error) in invalid_cases {
        let error = NativePluginRegistry::install_managed_plugin_package(
            &settings, id, None, &bytes, false,
        )
        .unwrap_err();
        assert!(
            error.contains(expected_error),
            "{label}: expected {expected_error:?} in {error:?}"
        );
    }

    let valid_package = build_package(
        &|manifest| {
            manifest["contributes"]["language"]["icon"] = serde_json::json!("icons/exs.svg");
            manifest["contributes"]["language"]["iconLight"] =
                serde_json::json!("icons/exs_light.svg");
            manifest["contributes"]["language"]["iconSha256"] = serde_json::json!(dark_sha);
            manifest["contributes"]["language"]["iconLightSha256"] = serde_json::json!(light_sha);
        },
        &[
            ("icons/exs.svg", &dark_svg),
            ("icons/exs_light.svg", &light_svg),
        ],
    );
    NativePluginRegistry::install_managed_plugin_package(
        &settings,
        id,
        None,
        &valid_package,
        false,
    )
    .unwrap();
    let registry = NativePluginRegistry::discover(&settings);
    let installed = &registry.plugins()[0];
    let language = installed
        .manifest
        .contributes
        .as_ref()
        .unwrap()
        .language
        .as_ref()
        .unwrap();
    assert_eq!(
        load_verified_language_icon_bytes(
            &installed.install_dir,
            language.icon.as_deref().unwrap(),
            language.icon_sha256.as_deref().unwrap(),
        )
        .unwrap(),
        dark_svg
    );
    assert_eq!(
        load_verified_language_icon_bytes(
            &installed.install_dir,
            language.icon_light.as_deref().unwrap(),
            language.icon_light_sha256.as_deref().unwrap(),
        )
        .unwrap(),
        light_svg
    );

    // Post-install tampering on disk must be rejected before rendering.
    fs::write(
        installed.install_dir.join("icons/exs.svg"),
        b"<svg><path/></svg>",
    )
    .unwrap();
    assert!(
        load_verified_language_icon_bytes(&installed.install_dir, "icons/exs.svg", &dark_sha,)
            .unwrap_err()
            .contains("checksum mismatch")
    );

    #[cfg(unix)]
    {
        let external = directory.join("outside.svg");
        fs::write(&external, &dark_svg).unwrap();
        let icon_file = installed.install_dir.join("icons/exs.svg");
        fs::remove_file(&icon_file).unwrap();
        std::os::unix::fs::symlink(&external, &icon_file).unwrap();
        assert!(
            load_verified_language_icon_bytes(&installed.install_dir, "icons/exs.svg", &dark_sha)
                .unwrap_err()
                .contains("regular file")
        );
    }

    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn embedded_language_assets_are_verified_before_replacing_a_package() {
    use std::io::Read as _;
    let directory = unique_temp_dir("embedded-language-assets");
    let settings = directory.join("settings.json");
    let package = include_bytes!("../../../editor/oxideterm-editor-syntax/tests/fixtures/vue.zip");
    let id = "com.oxideterm.language.vue";
    NativePluginRegistry::install_managed_plugin_package(&settings, id, None, package, false)
        .unwrap();
    for unsafe_path in [false, true] {
        let mut source = zip::ZipArchive::new(Cursor::new(package)).unwrap();
        let mut updated = ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..source.len() {
            let mut entry = source.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if entry.name() == "plugin.json" {
                let mut manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                manifest["version"] = serde_json::json!("0.1.1");
                if unsafe_path {
                    manifest["contributes"]["language"]["injections"][0]["query"] =
                        serde_json::json!("../query.scm");
                }
                bytes = serde_json::to_vec(&manifest).unwrap();
            } else if !unsafe_path && entry.name() == "embedded/typescript/injections.scm" {
                bytes.push(b' ');
            }
            updated
                .start_file(entry.name(), SimpleFileOptions::default())
                .unwrap();
            updated.write_all(&bytes).unwrap();
        }
        let error = NativePluginRegistry::install_managed_plugin_package(
            &settings,
            id,
            None,
            &updated.finish().unwrap().into_inner(),
            true,
        )
        .unwrap_err();
        assert!(
            error.contains(if unsafe_path {
                "cannot escape"
            } else {
                "checksum mismatch"
            }),
            "{error}"
        );
        let registry = NativePluginRegistry::discover(&settings);
        let installed = &registry.plugins()[0];
        assert_eq!(installed.manifest.version, "0.1.0");
        assert_eq!(installed.state, NativePluginState::ReadyManifestOnly);
        assert_eq!(
            std::fs::read(
                installed
                    .install_dir
                    .join("embedded/typescript/injections.scm")
            )
            .unwrap(),
            zip::ZipArchive::new(Cursor::new(package))
                .unwrap()
                .by_name("embedded/typescript/injections.scm")
                .map(|mut file| {
                    let mut expected = Vec::new();
                    file.read_to_end(&mut expected).unwrap();
                    expected
                })
                .unwrap()
        );
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn cached_catalog_corrections_apply_on_offline_restart_and_install() {
    let temp_dir = unique_temp_dir("plugin-catalog-corrections");
    let settings_path = temp_dir.join("settings.json");
    let original = manifest_json("com.example.demo", "1.0.0");
    let package = plugin_package(&[("plugin.json", original.clone())]);
    NativePluginRegistry::install_plugin_package_from_bytes(&settings_path, &package, None, false)
        .unwrap();
    let mut registry = NativePluginRegistry::discover(&settings_path);
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    registry
        .set_plugin_setting_value("com.example.demo", "enabled", serde_json::json!(false))
        .unwrap();
    let config_before = fs::read(registry.config_path()).unwrap();
    let plugin_dir = registry.plugins()[0].install_dir.clone();
    // A correction may also relax the requirement embedded in an older package.
    let mut declared: serde_json::Value = serde_json::from_str(&original).unwrap();
    declared["engines"] = serde_json::json!({"oxideterm": ">=999.0.0"});
    let original = declared.to_string();
    fs::write(plugin_dir.join("plugin.json"), &original).unwrap();
    let package = plugin_package(&[("plugin.json", original.clone())]);
    let package_record = serde_json::json!({
        "target": "any", "downloadUrl": "https://example.com/plugin/1.0.0.zip",
        "checksum": native_plugin_sha256_hex(&package), "size": package.len()
    });
    let mut catalog: NativePluginRegistryIndex = serde_json::from_value(serde_json::json!({
        "version": 1, "plugins": [{
            "id": "com.example.demo", "name": "Demo", "version": "1.0.0",
            "packages": [package_record],
            "releases": [{
                "version": "1.0.0", "engines": {"oxideterm": ">=999.0.0"},
                "packages": [package_record],
                "compatibilityCorrections": [{
                    "engines": {"oxideterm": ">=999.0.0"},
                    "reason": "Requires a newer host", "recordedAt": "2026-10-04T00:00:00Z"
                }]
            }]
        }]
    }))
    .unwrap();
    NativePluginRegistry::cache_official_catalog(&settings_path, &catalog).unwrap();
    let offline = NativePluginRegistry::discover(&settings_path);
    assert_eq!(offline.plugins()[0].state, NativePluginState::Error);
    assert_eq!(offline.contributions().total_count(), 0);
    assert!(NativePluginRegistry::select_registry_release(&catalog.plugins[0]).is_none());
    assert!(
        NativePluginRegistry::install_plugin_package_from_bytes(
            &settings_path,
            &package,
            None,
            true
        )
        .unwrap_err()
        .contains("plugin_host_incompatible")
    );
    assert_eq!(
        fs::read_to_string(plugin_dir.join("plugin.json")).unwrap(),
        original
    );
    assert_eq!(fs::read(offline.config_path()).unwrap(), config_before);

    catalog.plugins[0].releases[0]
        .compatibility_corrections
        .push(
            serde_json::from_value(serde_json::json!({
                "engines": {"oxideterm": format!("={}", oxideterm_environment::app_version())},
                "reason": "Verified on this host", "recordedAt": "2026-10-04T01:00:00Z"
            }))
            .unwrap(),
        );
    NativePluginRegistry::cache_official_catalog(&settings_path, &catalog).unwrap();
    let restored = NativePluginRegistry::discover(&settings_path);
    assert_eq!(
        restored.plugins()[0].state,
        NativePluginState::ReadyManifestOnly
    );
    assert_eq!(
        restored.plugin_setting_value("com.example.demo", "enabled"),
        Some(serde_json::json!(false))
    );
    assert_eq!(
        restored.contributions().settings[0].definition.id,
        "enabled"
    );
    assert_eq!(
        NativePluginRegistry::select_registry_release(&catalog.plugins[0])
            .unwrap()
            .version,
        "1.0.0"
    );
    assert_eq!(
        fs::read_to_string(plugin_dir.join("plugin.json")).unwrap(),
        original
    );
    let cached = fs::read(catalog_cache_path(&settings_path)).unwrap();
    catalog.plugins[0].releases[0].compatibility_corrections[1]
        .reason
        .clear();
    assert!(NativePluginRegistry::cache_official_catalog(&settings_path, &catalog).is_err());
    assert_eq!(
        fs::read(catalog_cache_path(&settings_path)).unwrap(),
        cached
    );
    fs::remove_dir_all(temp_dir).unwrap();
}

#[test]
fn cached_catalog_tags_are_available_offline_and_follow_catalog_updates() {
    let directory = unique_temp_dir("plugin-catalog-tags");
    fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    let mut catalog: NativePluginRegistryIndex = serde_json::from_value(serde_json::json!({
        "version": 1,
        "plugins": [{"id": "com.example.demo", "name": "Demo", "version": "1.0.0", "tags": ["preview", "future-tag"]}]
    })).unwrap();
    NativePluginRegistry::cache_official_catalog(&settings, &catalog).unwrap();
    let registry = NativePluginRegistry::discover(&settings);
    assert_eq!(
        registry.catalog_tags("com.example.demo"),
        &["preview", "future-tag"]
    );
    assert_eq!(registry.catalog_tags("com.example.local"), &[] as &[String]);

    catalog.plugins[0].tags = Some(vec!["utilities".into()]);
    NativePluginRegistry::cache_official_catalog(&settings, &catalog).unwrap();
    let registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.catalog_tags("com.example.demo"), &["utilities"]);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn host_incompatibility_blocks_install_and_restart_without_losing_plugin_state() {
    let temp_dir = unique_temp_dir("plugin-host-compatibility");
    let settings_path = temp_dir.join("settings.json");
    let mut compatible: serde_json::Value =
        serde_json::from_str(&manifest_json("com.example.demo", "1.0.0")).unwrap();
    compatible["engines"] = serde_json::json!({"oxideterm": ">2.2.0"});
    let original = compatible.to_string();
    let package = plugin_package(&[("plugin.json", original.clone())]);
    NativePluginRegistry::install_plugin_package_from_bytes(&settings_path, &package, None, false)
        .unwrap();
    let mut registry = NativePluginRegistry::discover(&settings_path);
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    registry
        .set_plugin_setting_value("com.example.demo", "enabled", serde_json::json!(false))
        .unwrap();
    let plugin_dir = registry.plugins()[0].install_dir.clone();
    let saved_config = fs::read(registry.config_path()).unwrap();
    for requirement in [">=999.0.0", "<1.0.0", "invalid"] {
        let mut incompatible: serde_json::Value = serde_json::from_str(&original).unwrap();
        incompatible["engines"] = serde_json::json!({"oxideterm": requirement});
        let package = plugin_package(&[("plugin.json", incompatible.to_string())]);
        let error = NativePluginRegistry::install_plugin_package_from_bytes(
            &settings_path,
            &package,
            None,
            true,
        )
        .unwrap_err();
        assert!(error.contains("plugin_host_incompatible"), "{error}");
        assert_eq!(
            fs::read_to_string(plugin_dir.join("plugin.json")).unwrap(),
            original
        );

        // A copied package must be checked again, even when previously enabled.
        fs::write(plugin_dir.join("plugin.json"), incompatible.to_string()).unwrap();
        let mut restarted = NativePluginRegistry::discover(&settings_path);
        assert_eq!(restarted.plugins()[0].state, NativePluginState::Error);
        assert_eq!(restarted.contributions().total_count(), 0);
        assert!(
            restarted
                .set_plugin_enabled("com.example.demo", true)
                .unwrap_err()
                .contains("plugin_host_incompatible")
        );
        assert!(
            restarted
                .mark_runtime_active("com.example.demo")
                .unwrap_err()
                .contains("plugin_host_incompatible")
        );
        assert_eq!(fs::read(restarted.config_path()).unwrap(), saved_config);

        fs::write(plugin_dir.join("plugin.json"), &original).unwrap();
        let restored = NativePluginRegistry::discover(&settings_path);
        assert_eq!(
            restored.plugins()[0].state,
            NativePluginState::ReadyManifestOnly
        );
        assert_eq!(
            restored.contributions().settings[0].definition.id,
            "enabled"
        );
        assert_eq!(fs::read(restored.config_path()).unwrap(), saved_config);
    }
    fs::remove_dir_all(temp_dir).unwrap();
}

#[test]
fn manifest_permissions_use_camel_case_and_round_trip() {
    let manifest: NativePluginManifest = serde_json::from_value(serde_json::json!({
        "id": "com.example.demo",
        "name": "Demo",
        "version": "1.0.0",
        "permissions": {
            "capabilities": ["terminal.content.read", "terminal.input.send"]
        },
        "license": "MIT",
        "licenseUrl": "https://example.com/LICENSE"
    }))
    .unwrap();

    assert_eq!(manifest.license.as_deref(), Some("MIT"));
    assert_eq!(
        manifest.license_url.as_deref(),
        Some("https://example.com/LICENSE")
    );
    let mut value = serde_json::to_value(manifest).unwrap();
    assert_eq!(value["license"], "MIT");
    assert_eq!(value["licenseUrl"], "https://example.com/LICENSE");
    assert_eq!(
        value.pointer("/permissions/capabilities"),
        Some(&serde_json::json!([
            "terminal.content.read",
            "terminal.input.send"
        ]))
    );
    value.as_object_mut().unwrap().remove("license");
    value.as_object_mut().unwrap().remove("licenseUrl");
    let legacy: NativePluginManifest = serde_json::from_value(value).unwrap();
    assert_eq!((legacy.license, legacy.license_url), (None, None));
}

#[test]
fn host_monitor_manifest_rejects_unsafe_or_ambiguous_declarations() {
    let monitor = NativePluginHostMonitorDef {
        id: "workers".to_string(),
        title: "Workers".to_string(),
        description: None,
        commands: HashMap::from([("unknown".to_string(), "status".to_string())]),
        output: NativePluginHostMonitorOutputDef::default(),
        timeout_seconds: 10,
        max_output_bytes: 256 * 1024,
    };
    let mut contributes = NativePluginContributes {
        host_monitors: Some(vec![monitor.clone()]),
        ..NativePluginContributes::default()
    };
    assert!(validate_native_plugin_contributions(&contributes).is_err());

    let mut valid_monitor = monitor;
    valid_monitor.commands = HashMap::from([("linux".to_string(), "status".to_string())]);
    valid_monitor.output.format = NativePluginHostMonitorOutputFormat::Tsv;
    contributes.host_monitors = Some(vec![valid_monitor.clone()]);
    assert!(validate_native_plugin_contributions(&contributes).is_err());

    valid_monitor.output.columns = vec!["pid".to_string()];
    contributes.host_monitors = Some(vec![valid_monitor.clone(), valid_monitor]);
    assert!(validate_native_plugin_contributions(&contributes).is_err());
}

#[test]
fn activity_bar_manifest_rejects_duplicate_ids_and_invalid_positions() {
    let item = NativePluginActivityBarItemDef {
        id: "refresh".to_string(),
        title: "Refresh".to_string(),
        icon: "refresh-cw".to_string(),
        command: "dashboard.refresh".to_string(),
        position: "top".to_string(),
    };
    let duplicate_items = NativePluginContributes {
        activity_bar_items: Some(vec![item.clone(), item.clone()]),
        ..NativePluginContributes::default()
    };
    assert!(validate_native_plugin_contributions(&duplicate_items).is_err());

    let mut invalid_item = item;
    invalid_item.position = "middle".to_string();
    let invalid_position = NativePluginContributes {
        activity_bar_items: Some(vec![invalid_item]),
        ..NativePluginContributes::default()
    };
    assert!(validate_native_plugin_contributions(&invalid_position).is_err());
}

#[test]
fn permission_sets_normalize_order_but_distinguish_changed_capabilities() {
    let declared = vec![
        " terminal.input.send ".into(),
        "terminal.content.read".into(),
    ];
    let normalized = normalize_native_plugin_capabilities(&declared).unwrap();
    assert_eq!(normalized, ["terminal.content.read", "terminal.input.send"]);
    let mut reversed = normalized.clone();
    reversed.reverse();
    let fingerprint = native_plugin_capabilities_fingerprint(&normalized).unwrap();
    assert_eq!(
        fingerprint,
        native_plugin_capabilities_fingerprint(&reversed).unwrap()
    );
    assert_ne!(
        fingerprint,
        native_plugin_capabilities_fingerprint(&normalized[..1]).unwrap()
    );
}

#[test]
fn permission_capabilities_reject_empty_wildcard_and_duplicate_values() {
    assert!(normalize_native_plugin_capabilities(&[" ".to_string()]).is_err());
    assert!(normalize_native_plugin_capabilities(&["terminal.*".to_string()]).is_err());
    assert!(
        normalize_native_plugin_capabilities(&[
            "terminal.input.send".to_string(),
            " terminal.input.send ".to_string()
        ])
        .is_err()
    );
}

#[test]
fn manifest_validation_rejects_unsafe_permission_declarations() {
    let mut manifest = minimal_manifest();
    manifest.permissions.capabilities = vec!["terminal.*".to_string()];

    assert!(validate_native_plugin_manifest(&manifest).is_err());
}

#[test]
fn plugin_package_install_supports_flat_nested_conflict_and_updates() {
    let temp_dir = unique_temp_dir("plugin-package-install");
    let settings_path = temp_dir.join("settings.json");
    let flat_package = plugin_package(&[
        ("plugin.json", manifest_json("com.example.demo", "1.0.0")),
        ("README.md", "demo".to_string()),
    ]);
    let preview = NativePluginRegistry::inspect_plugin_package_bytes(&flat_package).unwrap();
    assert_eq!(preview.archive_format, NativePluginArchiveFormat::Zip);
    assert_eq!(preview.manifest.id, "com.example.demo");
    let result = NativePluginRegistry::install_plugin_package_from_bytes(
        &settings_path,
        &flat_package,
        None,
        false,
    )
    .unwrap();
    assert_eq!(result.manifest.id, "com.example.demo");
    assert!(!result.replaced_existing);
    assert_eq!(result.checksum, native_plugin_sha256_hex(&flat_package));

    // Simulate interruption after moving the old version, before publishing its replacement.
    let root = native_plugins_dir(&settings_path);
    let live = root.join("com.example.demo");
    let backup = root.join(".install-previous-com.example.demo");
    fs::write(root.join(".install-pending"), b"com.example.demo").unwrap();
    fs::rename(&live, &backup).unwrap();
    let recovered = NativePluginRegistry::discover(&settings_path);
    assert_eq!(recovered.plugins()[0].install_dir, live);
    assert_eq!(fs::read_to_string(live.join("README.md")).unwrap(), "demo");
    assert!(!backup.exists());

    let conflict = NativePluginRegistry::install_plugin_package_from_bytes(
        &settings_path,
        &flat_package,
        None,
        false,
    )
    .unwrap_err();
    assert!(conflict.contains("PLUGIN_ID_CONFLICT:com.example.demo"));

    let nested_package = plugin_package(&[
        (
            "oxideterm-demo-main/plugin.json",
            manifest_json("com.example.demo", "1.1.0"),
        ),
        ("oxideterm-demo-main/bin/plugin", "#!/bin/sh".to_string()),
    ]);
    let replaced = NativePluginRegistry::install_plugin_package_from_bytes(
        &settings_path,
        &nested_package,
        Some(&format!(
            "sha256:{}",
            native_plugin_sha256_hex(&nested_package)
        )),
        true,
    )
    .unwrap();
    assert!(replaced.replaced_existing);

    let registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].manifest.version, "1.1.0");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let executable_package = executable_plugin_package();
        NativePluginRegistry::install_plugin_package_from_bytes(
            &settings_path,
            &executable_package,
            None,
            false,
        )
        .unwrap();
        let installed_entry =
            native_plugins_dir(&settings_path).join("com.example.executable/bin/plugin");
        assert_ne!(
            fs::metadata(installed_entry).unwrap().permissions().mode() & 0o111,
            0
        );
    }

    let updates = NativePluginRegistry::check_plugin_updates(
        NativePluginRegistryIndex {
            version: 1,
            plugins: vec![
                NativePluginRegistryEntry {
                    id: "com.example.demo".to_string(),
                    name: "Demo".to_string(),
                    description: None,
                    author: None,
                    license: None,
                    license_url: None,
                    language: None,
                    version: "1.2.0".to_string(),
                    min_oxideterm_version: None,
                    download_url: "https://example.invalid/demo.zip".to_string(),
                    checksum: None,
                    size: None,
                    tags: None,
                    capabilities_summary: Some(vec![
                        "terminal read".to_string(),
                        "status item".to_string(),
                    ]),
                    homepage: None,
                    updated_at: None,
                    listed_at: None,
                    latest_release_at: None,
                    packages: Vec::new(),
                    engines: None,
                    releases: Vec::new(),
                    history: None,
                },
                NativePluginRegistryEntry {
                    id: "com.example.other".to_string(),
                    name: "Other".to_string(),
                    description: None,
                    author: None,
                    license: None,
                    license_url: None,
                    language: None,
                    version: "9.0.0".to_string(),
                    min_oxideterm_version: None,
                    download_url: "https://example.invalid/other.zip".to_string(),
                    checksum: None,
                    size: None,
                    tags: None,
                    capabilities_summary: None,
                    homepage: None,
                    updated_at: None,
                    listed_at: None,
                    latest_release_at: None,
                    packages: Vec::new(),
                    engines: None,
                    releases: Vec::new(),
                    history: None,
                },
            ],
        },
        &[NativePluginInstalledInfo {
            id: "com.example.demo".to_string(),
            version: "1.1.0".to_string(),
        }],
    );
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].version, "1.2.0");
    assert_eq!(
        updates[0].capabilities_summary.as_deref(),
        Some(&["terminal read".to_string(), "status item".to_string()][..])
    );
    let expected_package = plugin_package(&[(
        "plugin.json",
        manifest_json("com.example.expected", "1.0.0"),
    )]);
    let expected_manifest = NativePluginRegistry::install_plugin_package(
        &settings_path,
        "com.example.expected",
        None,
        &expected_package,
    )
    .unwrap();
    assert_eq!(expected_manifest.id, "com.example.expected");
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn local_tarball_preview_leaves_installation_unchanged_until_overwrite() {
    let profile = tempfile::tempdir().unwrap();
    let settings = profile.path().join("settings.json");
    let archive_path = profile.path().join("example.tgz");
    let installed_entry = native_plugins_dir(&settings).join("com.example.demo/bin/plugin");
    for (version, asset, overwrite) in [
        ("1.0.0", b"first".as_slice(), false),
        ("2.0.0", b"replacement".as_slice(), true),
    ] {
        let mut manifest: Value =
            serde_json::from_str(&manifest_json("com.example.demo", version)).unwrap();
        manifest["runtime"] = serde_json::json!({"kind": "process", "entry": "bin/plugin"});
        let manifest = manifest.to_string();
        let tarball = plugin_tarball(&[
            ("demo/", tar::EntryType::Directory, 0o755, b""),
            (
                "demo/plugin.json",
                tar::EntryType::Regular,
                0o644,
                manifest.as_bytes(),
            ),
            ("demo/bin/plugin", tar::EntryType::Regular, 0o7777, asset),
        ]);
        fs::write(&archive_path, &tarball).unwrap();
        let (bytes, preview) =
            NativePluginRegistry::read_and_inspect_plugin_package_file(&archive_path).unwrap();
        assert_eq!(bytes, tarball);
        assert_eq!(preview.archive_format, NativePluginArchiveFormat::TarGz);
        assert_eq!(preview.archive_size_bytes, tarball.len() as u64);
        assert_eq!(preview.manifest.id, "com.example.demo");
        assert_eq!(preview.manifest.version, version);
        if overwrite {
            assert_eq!(fs::read(&installed_entry).unwrap(), b"first".as_slice());
            let error = NativePluginRegistry::install_plugin_package_from_bytes(
                &settings, &bytes, None, false,
            )
            .unwrap_err();
            assert_eq!(
                native_plugin_conflict_id(&error).as_deref(),
                Some("com.example.demo")
            );
        } else {
            assert!(!native_plugins_dir(&settings).exists());
        }
        let result = NativePluginRegistry::install_plugin_package_from_bytes(
            &settings,
            &bytes,
            Some(&preview.sha256),
            overwrite,
        )
        .unwrap();
        assert_eq!(result.replaced_existing, overwrite);
        assert_eq!(result.manifest.version, version);
        assert_eq!(fs::read(&installed_entry).unwrap(), asset);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&installed_entry).unwrap().permissions().mode();
        assert_eq!(mode & 0o7111, 0o111);
    }
}

#[test]
fn tarball_preview_rejects_unsafe_paths_and_non_regular_entries() {
    let manifest = manifest_json("com.example.demo", "1.0.0");
    for (name, kind, message) in [
        (
            "nested/../asset",
            tar::EntryType::Regular,
            "escapes target dir",
        ),
        ("/asset", tar::EntryType::Regular, "escapes target dir"),
        ("C:asset", tar::EntryType::Regular, "invalid path"),
        ("nested\\asset", tar::EntryType::Regular, "invalid path"),
        ("asset", tar::EntryType::Symlink, "unsupported tar entry"),
        ("asset", tar::EntryType::Link, "unsupported tar entry"),
        ("asset", tar::EntryType::Fifo, "unsupported tar entry"),
    ] {
        let tarball = plugin_tarball(&[
            (
                "plugin.json",
                tar::EntryType::Regular,
                0o644,
                manifest.as_bytes(),
            ),
            (name, kind, 0o644, b""),
        ]);
        let error = NativePluginRegistry::inspect_plugin_package_bytes(&tarball).unwrap_err();
        assert!(error.contains(message), "{name} ({kind:?}): {error}");
    }
}

#[test]
fn local_plugin_preview_rejects_non_archive_and_oversized_files() {
    let error =
        NativePluginRegistry::inspect_plugin_package_bytes(b"{\"id\":\"demo\"}").unwrap_err();
    assert!(
        error.contains("expected ZIP or gzip-compressed tar"),
        "{error}"
    );

    let archive = tempfile::NamedTempFile::new().unwrap();
    archive
        .as_file()
        .set_len(PLUGIN_PACKAGE_MAX_BYTES + 1)
        .unwrap();
    let error =
        NativePluginRegistry::read_and_inspect_plugin_package_file(archive.path()).unwrap_err();
    assert!(error.contains("Plugin package too large"), "{error}");
}

#[test]
fn plugin_package_entry_limit_accepts_4096_and_rejects_the_next_entry() {
    let manifest = serde_json::to_string(&minimal_manifest()).unwrap();
    for count in [4096, 4097] {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        // Distinct ZIP names avoid deduplication. Directory entries exercise the
        // entry budget without writing thousands of individual file payloads.
        for index in 1..count {
            zip.add_directory(format!("data/{index}"), options).unwrap();
        }
        zip.start_file("plugin.json", options).unwrap();
        zip.write_all(manifest.as_bytes()).unwrap();
        let mut tar = vec![("data/", tar::EntryType::Directory, 0o755, &[][..]); count - 1];
        tar.push((
            "plugin.json",
            tar::EntryType::Regular,
            0o644,
            manifest.as_bytes(),
        ));
        for bytes in [zip.finish().unwrap().into_inner(), plugin_tarball(&tar)] {
            let result = NativePluginRegistry::inspect_plugin_package_bytes(&bytes);
            if count == 4096 {
                assert_eq!(result.unwrap().manifest.id, "com.example.demo");
            } else {
                assert!(result.unwrap_err().contains("too many entries"));
            }
        }
    }
}

#[test]
fn plugin_package_rejects_zip_slip_and_checksum_mismatch_without_replacing_existing() {
    let temp_dir = unique_temp_dir("plugin-package-safety");
    let settings_path = temp_dir.join("settings.json");
    let installed = plugin_package(&[("plugin.json", manifest_json("com.example.demo", "1.0.0"))]);
    NativePluginRegistry::install_plugin_package_from_bytes(
        &settings_path,
        &installed,
        None,
        false,
    )
    .unwrap();

    let bad_path_package = plugin_package(&[("../plugin.json", manifest_json("com.bad", "1.0.0"))]);
    let bad_path_error = NativePluginRegistry::install_plugin_package_from_bytes(
        &settings_path,
        &bad_path_package,
        None,
        true,
    )
    .unwrap_err();
    assert!(bad_path_error.contains("escapes target dir"));

    let mismatched_identity = plugin_package(&[(
        "plugin.json",
        manifest_json("com.example.unexpected", "1.0.0"),
    )]);
    let identity_error = NativePluginRegistry::install_managed_plugin_package(
        &settings_path,
        "com.example.expected",
        None,
        &mismatched_identity,
        false,
    )
    .unwrap_err();
    assert!(identity_error.contains("Plugin ID mismatch"));
    assert!(
        !native_plugins_dir(&settings_path)
            .join("com.example.unexpected")
            .exists()
    );

    let replacement =
        plugin_package(&[("plugin.json", manifest_json("com.example.demo", "2.0.0"))]);
    let checksum_error = NativePluginRegistry::install_plugin_package_from_bytes(
        &settings_path,
        &replacement,
        Some("sha256:0000"),
        true,
    )
    .unwrap_err();
    assert!(checksum_error.contains("Checksum mismatch"));
    let wrong_version = PreparedPluginInstall::stage(
        &settings_path,
        &replacement,
        String::new(),
        Some("com.example.demo"),
        Some("2.1.0"),
        None,
    );
    assert!(matches!(wrong_version, Err((PackageFailure::Integrity, _))));
    let registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].manifest.version, "1.0.0");
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn discovery_creates_missing_plugin_directory() {
    let temp_dir = unique_temp_dir("plugin-discovery-directory");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);

    assert!(!plugins_dir.exists());
    let registry = NativePluginRegistry::discover(&settings_path);

    assert!(registry.plugins().is_empty());
    assert!(registry.diagnostics().is_empty());
    assert!(plugins_dir.is_dir());
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn duplicate_installations_select_one_runtime_and_tab() {
    for (directories, expected_directory, expected_version) in [
        (
            vec![
                ("demo-local", "1.0.0-local.1"),
                ("com.example.demo", "1.0.0"),
            ],
            "com.example.demo",
            "1.0.0",
        ),
        (
            vec![
                ("demo-local", "2.0.0-local.1"),
                ("com.example.demo", "1.0.0"),
            ],
            "com.example.demo",
            "1.0.0",
        ),
        (
            vec![("demo-local", "1.0.0-local.1"), ("demo-release", "1.0.0")],
            "demo-release",
            "1.0.0",
        ),
        (
            vec![("demo", "1.0.0"), (".com.example.demo-backup", "2.0.0")],
            "demo",
            "1.0.0",
        ),
    ] {
        let root = unique_temp_dir("duplicate-plugin");
        let settings = root.join("settings.json");
        let plugins_dir = native_plugins_dir(&settings);
        for (directory, version) in directories {
            let path = plugins_dir.join(directory);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("plugin.wasm"), b"\0asm").unwrap();
            let manifest: NativePluginManifest = serde_json::from_value(serde_json::json!({
                "id": "com.example.demo",
                "name": "Demo",
                "version": version,
                "runtime": { "kind": "wasm", "entry": "plugin.wasm" },
                "contributes": { "tabs": [{ "id": "demo", "title": directory, "icon": "puzzle" }] }
            }))
            .unwrap();
            write_manifest(&path, &manifest);
        }

        let registry = NativePluginRegistry::discover(&settings);
        let selected = plugins_dir.join(expected_directory);
        assert_eq!(
            registry
                .plugins()
                .iter()
                .map(|plugin| (&plugin.install_dir, plugin.manifest.version.as_str()))
                .collect::<Vec<_>>(),
            vec![(&selected, expected_version)],
        );
        assert_eq!(
            registry
                .wasm_activation_plans()
                .iter()
                .map(|plan| &plan.install_dir)
                .collect::<Vec<_>>(),
            vec![&selected],
        );
        assert_eq!(
            registry
                .contributions()
                .tabs
                .iter()
                .map(|tab| tab.definition.title.as_str())
                .collect::<Vec<_>>(),
            vec![expected_directory],
        );
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn uninstall_plugin_removes_directory_contributions_and_optional_state() {
    let temp_dir = unique_temp_dir("plugin-uninstall");
    let settings_path = temp_dir.join("settings.json");
    let package = plugin_package(&[("plugin.json", manifest_json("com.example.demo", "1.0.0"))]);
    NativePluginRegistry::install_plugin_package_from_bytes(&settings_path, &package, None, false)
        .unwrap();

    let mut registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.contributions().settings.len(), 1);
    registry
        .set_plugin_storage_value("com.example.demo", "recent", serde_json::json!("yes"))
        .unwrap();
    assert!(
        registry
            .plugin_storage_value("com.example.demo", "recent")
            .is_some()
    );
    registry.uninstall_plugin("com.example.demo", true).unwrap();
    assert!(registry.plugins().is_empty());
    assert_eq!(registry.contributions().total_count(), 0);
    assert!(
        !native_plugins_dir(&settings_path)
            .join("com.example.demo")
            .exists()
    );
    assert_eq!(
        registry.plugin_storage_value("com.example.demo", "recent"),
        None
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn plugin_config_round_trips_disabled_and_error_state() {
    let temp_dir = unique_temp_dir("plugin-config-round-trip");
    fs::create_dir_all(&temp_dir).unwrap();
    let config_path = temp_dir.join(PLUGIN_CONFIG_FILENAME);
    let mut config = NativePluginGlobalConfig::default();
    config.plugins.insert(
        "com.example.demo".to_string(),
        NativePluginConfigEntry {
            enabled: false,
            last_error: Some("disabled by test".to_string()),
            runtime_kind: Some("wasm".to_string()),
            approved_capabilities: vec!["terminal.content.read".to_string()],
            approved_for_version: Some("1.0.0".to_string()),
            approved_runtime_kind: Some("wasm".to_string()),
            ..NativePluginConfigEntry::default()
        },
    );

    save_native_plugin_config(&config_path, &config).unwrap();
    let loaded = load_native_plugin_config(&config_path);
    let entry = loaded.plugins.get("com.example.demo").unwrap();
    assert!(!entry.enabled);
    assert_eq!(entry.last_error.as_deref(), Some("disabled by test"));
    assert_eq!(entry.runtime_kind.as_deref(), Some("wasm"));
    assert_eq!(
        entry.approved_capabilities,
        vec!["terminal.content.read".to_string()]
    );
    assert_eq!(entry.approved_for_version.as_deref(), Some("1.0.0"));
    assert_eq!(entry.approved_runtime_kind.as_deref(), Some("wasm"));
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn legacy_plugin_config_defaults_permission_approval_metadata() {
    let config: NativePluginGlobalConfig = serde_json::from_value(serde_json::json!({
        "version": 1,
        "plugins": {
            "com.example.demo": {
                "enabled": true,
                "runtimeKind": "wasm"
            }
        }
    }))
    .unwrap();
    let entry = &config.plugins["com.example.demo"];

    // Existing installations remain readable and simply have no sensitive approval snapshot.
    assert!(entry.approved_capabilities.is_empty());
    assert!(entry.approved_for_version.is_none());
    assert!(entry.approved_runtime_kind.is_none());
}

#[test]
fn corrupt_plugin_config_is_quarantined_and_recreated() {
    let temp_dir = unique_temp_dir("plugin-config-corrupt-recovery");
    fs::create_dir_all(&temp_dir).unwrap();
    let settings_path = temp_dir.join("settings.json");
    let config_path = native_plugin_config_path(&settings_path);
    fs::write(&config_path, b"{ not valid json").unwrap();

    let registry = NativePluginRegistry::discover(&settings_path);

    assert_eq!(registry.configured_plugin_count(), 0);
    assert!(config_path.exists());
    let backups: Vec<_> = fs::read_dir(&temp_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&format!(
                "{PLUGIN_CONFIG_FILENAME}.{PLUGIN_CONFIG_CORRUPT_MARKER}-"
            ))
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(backups[0].path()).unwrap(), b"{ not valid json");
    let loaded = load_native_plugin_config(&config_path);
    assert_eq!(loaded.version, PLUGIN_CONFIG_SCHEMA_VERSION);
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn runtime_state_respects_config_before_runtime_kind() {
    let disabled = NativePluginConfigEntry {
        enabled: false,
        ..NativePluginConfigEntry::default()
    };
    assert_eq!(
        native_plugin_state_for(
            &NativePluginRuntimePlan::Wasm {
                entry: "plugin.wasm".to_string()
            },
            &disabled,
        ),
        NativePluginState::Disabled
    );

    let auto_disabled = NativePluginConfigEntry {
        auto_disabled: true,
        ..NativePluginConfigEntry::default()
    };
    assert_eq!(
        native_plugin_state_for(&NativePluginRuntimePlan::ManifestOnly, &auto_disabled),
        NativePluginState::AutoDisabled
    );
}

#[test]
fn executable_native_runtime_requires_existing_entry() {
    let temp_dir = unique_temp_dir("plugin-runtime-entry");
    fs::create_dir_all(&temp_dir).unwrap();
    let plan = NativePluginRuntimePlan::Process {
        entry: "bin/plugin".to_string(),
    };
    assert!(validate_runtime_entry_exists(&temp_dir, &plan).is_err());

    let bin_dir = temp_dir.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::write(bin_dir.join("plugin"), b"#!/bin/sh\n").unwrap();
    assert!(validate_runtime_entry_exists(&temp_dir, &plan).is_ok());
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn acp_agents_require_trust_and_use_the_acp_owner_instead_of_plugin_bootstrap() {
    let root = unique_temp_dir("acp-agent");
    let settings = root.join("settings.json");
    let directory = native_plugins_dir(&settings).join("agent");
    fs::create_dir_all(directory.join("bin")).unwrap();
    fs::write(directory.join("bin/agent"), b"fixture").unwrap();
    let mut manifest = minimal_manifest();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Acp,
        entry: "bin/agent".into(),
    });
    manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
        oxideterm: Some(">=2.2.1".into()),
    });
    write_manifest(&directory, &manifest);
    let mut registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    assert_eq!(
        native_plugin_requested_capabilities(&manifest, &registry.plugins()[0].runtime_plan)
            .unwrap(),
        [NATIVE_PLUGIN_TRUSTED_PROCESS_CAPABILITY]
    );
    assert!(registry.acp_agents().is_empty());
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    assert_eq!(
        registry.acp_agents(),
        vec![NativePluginAcpAgent {
            plugin_id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            command: directory.join("bin/agent").canonicalize().unwrap(),
        }]
    );
    assert!(registry.process_activation_plans().is_empty());
    assert!(registry.wasm_activation_plans().is_empty());
    registry.set_plugin_enabled(&manifest.id, false).unwrap();
    assert!(registry.acp_agents().is_empty());
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    manifest.engines.as_mut().unwrap().oxideterm = Some(">99.0.0".into());
    write_manifest(&directory, &manifest);
    let registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.plugins()[0].state, NativePluginState::Error);
    assert!(registry.acp_agents().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn helper_manifests_preserve_published_provider_routes_and_approvals() {
    for (kind, feature, protocol, contribution) in [
        (
            NativePluginRuntimeKind::Acp,
            "acp",
            "acp",
            serde_json::json!({}),
        ),
        (
            NativePluginRuntimeKind::RemoteDesktop,
            "remote-desktop",
            "oxideterm-remote-desktop",
            serde_json::json!({"remoteDesktop": {"protocol": "rdp", "protocolVersion": 1}}),
        ),
        (
            NativePluginRuntimeKind::RemoteDesktop,
            "remote-desktop",
            "oxideterm-remote-desktop",
            serde_json::json!({"remoteDesktop": {"protocol": "vnc", "protocolVersion": 1}}),
        ),
        (
            NativePluginRuntimeKind::TerminalTransport,
            "terminal-transport",
            "oxideterm-mosh",
            serde_json::json!({"terminalTransport": {"protocol": "mosh", "protocolVersion": 1}}),
        ),
    ] {
        let root = unique_temp_dir("helper-upgrade");
        let settings = root.join("settings.json");
        let directory = native_plugins_dir(&settings).join("provider");
        fs::create_dir_all(directory.join("bin")).unwrap();
        fs::write(directory.join("bin/helper"), b"fixture").unwrap();
        let mut manifest = minimal_manifest();
        manifest.id = "com.oxideterm.terminal.mosh".into();
        manifest.runtime = Some(NativePluginRuntime {
            kind,
            entry: "bin/helper".into(),
        });
        manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
            oxideterm: Some(">=2.2.2".into()),
        });
        manifest.contributes = Some(serde_json::from_value(contribution).unwrap());
        write_manifest(&directory, &manifest);
        let mut registry = NativePluginRegistry::discover(&settings);
        registry.set_plugin_enabled(&manifest.id, true).unwrap();
        let agents = registry.acp_agents();
        let desktops = registry.remote_desktop_providers();
        let mosh = registry.mosh_executable();
        assert_eq!(
            load_native_plugin_config(registry.config_path()).plugins[&manifest.id]
                .approved_runtime_kind
                .as_deref(),
            Some(feature)
        );
        let published_manifest = manifest.clone();
        manifest.runtime.as_mut().unwrap().kind = NativePluginRuntimeKind::Helper;
        manifest.contributes.as_mut().unwrap().helper = Some(NativePluginHelperDef {
            feature: feature.into(),
            protocol: protocol.into(),
            protocol_version: 1,
        });
        write_manifest(&directory, &manifest);
        let upgraded = NativePluginRegistry::discover(&settings);
        assert_eq!(
            upgraded
                .plugins()
                .iter()
                .map(|plugin| plugin.state)
                .collect::<Vec<_>>(),
            vec![NativePluginState::ReadyProcess],
            "{feature}"
        );
        assert_eq!(upgraded.acp_agents(), agents, "{feature}");
        assert_eq!(upgraded.remote_desktop_providers(), desktops, "{feature}");
        assert_eq!(upgraded.mosh_executable(), mosh, "{feature}");
        assert!(upgraded.process_activation_plans().is_empty());
        write_manifest(&directory, &published_manifest);
        let restored = NativePluginRegistry::discover(&settings);
        assert_eq!(restored.acp_agents(), agents, "{feature}");
        assert_eq!(restored.remote_desktop_providers(), desktops, "{feature}");
        assert_eq!(restored.mosh_executable(), mosh, "{feature}");
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn discovery_classifies_native_wasm_and_process_runtime_states() {
    let temp_dir = unique_temp_dir("plugin-runtime-state");
    let plugins_dir = temp_dir.join(PLUGINS_DIR_NAME);
    let wasm_dir = plugins_dir.join("wasm");
    let process_dir = plugins_dir.join("process");
    fs::create_dir_all(&wasm_dir).unwrap();
    fs::create_dir_all(&process_dir).unwrap();

    let mut wasm_manifest = minimal_manifest();
    wasm_manifest.id = "com.example.wasm".to_string();
    wasm_manifest.name = "Wasm".to_string();
    wasm_manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Wasm,
        entry: "plugin.wasm".to_string(),
    });
    fs::write(wasm_dir.join("plugin.wasm"), b"\0asm").unwrap();
    write_manifest(&wasm_dir, &wasm_manifest);

    let mut process_manifest = minimal_manifest();
    process_manifest.id = "com.example.process".to_string();
    process_manifest.name = "Process".to_string();
    process_manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Process,
        entry: "bin/plugin".to_string(),
    });
    fs::create_dir_all(process_dir.join("bin")).unwrap();
    fs::write(process_dir.join("bin/plugin"), b"#!/bin/sh\n").unwrap();
    write_manifest(&process_dir, &process_manifest);

    let (plugins, diagnostics) =
        discover_native_plugins_in_dir(&plugins_dir, &NativePluginGlobalConfig::default());
    assert!(diagnostics.is_empty());
    assert_eq!(plugins.len(), 2);
    // Process runtimes remain disabled until the user trusts the unsandboxed boundary.
    assert_eq!(plugins[0].state, NativePluginState::Disabled);
    assert_eq!(plugins[1].state, NativePluginState::ReadyWasm);
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn remote_desktop_plugins_resolve_only_enabled_compatible_trusted_executables() {
    use oxideterm_remote_desktop::RemoteDesktopProtocol::{Rdp, Vnc};
    let root = unique_temp_dir("desktop-plugin");
    let settings = root.join("settings.json");
    let directory = native_plugins_dir(&settings).join("vnc");
    fs::create_dir_all(directory.join("bin")).unwrap();
    fs::write(directory.join("bin/helper"), b"fixture").unwrap();
    let mut manifest = minimal_manifest();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::RemoteDesktop,
        entry: "bin/helper".into(),
    });
    manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
        oxideterm: Some(">=2.2.1".into()),
    });
    let definition = NativePluginRemoteDesktopDef {
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc,
        protocol_version: 1,
        capabilities: oxideterm_remote_desktop::RemoteDesktopProviderCapabilities {
            binary_frames: true,
            resize: true,
            ..Default::default()
        },
    };
    manifest.contributes = Some(NativePluginContributes {
        remote_desktop: Some(definition.clone()),
        ..Default::default()
    });
    write_manifest(&directory, &manifest);
    let mut registry = NativePluginRegistry::discover(&settings);
    assert!(registry.remote_desktop_providers().is_empty());
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .collect::<Vec<_>>(),
        [manifest.id.as_str()]
    );
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Rdp)
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    assert_eq!(
        registry.remote_desktop_providers(),
        vec![oxideterm_remote_desktop::RemoteDesktopProviderManifest {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            description: String::new(),
            version: manifest.version.clone(),
            protocol: definition.protocol,
            capabilities: definition.capabilities.clone(),
            ui: None,
            entry: oxideterm_remote_desktop::RemoteDesktopProviderEntry {
                command: directory
                    .join("bin/helper")
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                args: vec!["--stdio".into()],
                working_dir: Some(
                    directory
                        .canonicalize()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                ),
            },
        }]
    );
    assert!(registry.process_activation_plans().is_empty());
    // A SPICE declaration must not match VNC even though both use port 5900.
    let mut spice = definition.clone();
    spice.protocol = oxideterm_remote_desktop::RemoteDesktopProtocol::Spice;
    manifest.contributes.as_mut().unwrap().remote_desktop = Some(spice);
    write_manifest(&directory, &manifest);
    let spice_registry = NativePluginRegistry::discover(&settings);
    assert_eq!(
        spice_registry
            .enabled_remote_desktop_plugin_ids(
                oxideterm_remote_desktop::RemoteDesktopProtocol::Spice
            )
            .collect::<Vec<_>>(),
        [manifest.id.as_str()]
    );
    assert!(
        spice_registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .next()
            .is_none()
    );
    assert_eq!(
        spice_registry.remote_desktop_providers()[0].protocol,
        oxideterm_remote_desktop::RemoteDesktopProtocol::Spice
    );
    manifest.contributes.as_mut().unwrap().remote_desktop = Some(definition.clone());
    write_manifest(&directory, &manifest);
    // UI reflects the installed configuration; launch still rejects a missing executable.
    fs::remove_file(directory.join("bin/helper")).unwrap();
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .collect::<Vec<_>>(),
        [manifest.id.as_str()]
    );
    assert!(registry.remote_desktop_providers().is_empty());
    fs::write(directory.join("bin/helper"), b"fixture").unwrap();
    registry.set_plugin_enabled(&manifest.id, false).unwrap();
    assert!(registry.remote_desktop_providers().is_empty());
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    manifest
        .contributes
        .as_mut()
        .unwrap()
        .remote_desktop
        .as_mut()
        .unwrap()
        .protocol_version = 2;
    write_manifest(&directory, &manifest);
    registry = NativePluginRegistry::discover(&settings);
    assert!(registry.remote_desktop_providers().is_empty());
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    assert!(
        validate_native_plugin_manifest(&manifest)
            .unwrap_err()
            .contains("protocol version")
    );
    manifest.contributes.as_mut().unwrap().remote_desktop = Some(definition);
    manifest.engines.as_mut().unwrap().oxideterm =
        Some(format!(">{}", oxideterm_environment::app_version()));
    write_manifest(&directory, &manifest);
    registry = NativePluginRegistry::discover(&settings);
    assert!(registry.remote_desktop_providers().is_empty());
    assert_eq!(registry.plugins()[0].state, NativePluginState::Error);
    assert_eq!(
        registry
            .enabled_remote_desktop_plugin_ids(Vnc)
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn process_activation_plans_and_runtime_state_transitions_are_host_owned() {
    let temp_dir = unique_temp_dir("plugin-process-activation-plan");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("process");
    fs::create_dir_all(plugin_dir.join("bin")).unwrap();
    fs::write(plugin_dir.join("bin/plugin"), b"#!/bin/sh\n").unwrap();

    let mut manifest = minimal_manifest();
    manifest.id = "com.example.process".to_string();
    manifest.name = "Process".to_string();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Process,
        entry: "bin/plugin".to_string(),
    });
    manifest.contributes = Some(
        serde_json::from_value(serde_json::json!({
            "filePreviews": [{"mimeTypes": ["application/pdf"], "command": "preview.render"}]
        }))
        .unwrap(),
    );
    write_manifest(&plugin_dir, &manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    assert!(registry.process_activation_plans().is_empty());
    assert!(registry.file_preview_provider("application/pdf").is_none());
    registry
        .set_plugin_enabled("com.example.process", true)
        .unwrap();
    let plans = registry.process_activation_plans();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].plugin_id, "com.example.process");
    assert_eq!(plans[0].entry, "bin/plugin");
    assert_eq!(registry.plugins()[0].state, NativePluginState::ReadyProcess);
    let (provider, command) = registry.file_preview_provider("application/pdf").unwrap();
    assert_eq!(provider.manifest.id, "com.example.process");
    assert_eq!(command, "preview.render");
    assert!(registry.file_preview_provider("image/png").is_none());
    let config = load_native_plugin_config(registry.config_path());
    assert_eq!(
        config.plugins["com.example.process"].approved_capabilities,
        vec![NATIVE_PLUGIN_TRUSTED_PROCESS_CAPABILITY.to_string()]
    );

    registry
        .mark_runtime_loading("com.example.process")
        .unwrap();
    assert_eq!(registry.plugins()[0].state, NativePluginState::Loading);
    registry.mark_runtime_active("com.example.process").unwrap();
    assert_eq!(registry.plugins()[0].state, NativePluginState::Active);
    registry
        .mark_runtime_error("com.example.process", "activate failed".to_string())
        .unwrap();
    assert_eq!(registry.plugins()[0].state, NativePluginState::Error);

    let config = load_native_plugin_config(registry.config_path());
    assert_eq!(
        config.plugins["com.example.process"].last_error.as_deref(),
        Some("activate failed")
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn mosh_transport_requires_a_compatible_trusted_provider_and_supported_pipe_version() {
    let root = unique_temp_dir("mosh-plugin");
    let settings = root.join("settings.json");
    let directory = native_plugins_dir(&settings).join("mosh");
    fs::create_dir_all(directory.join("bin")).unwrap();
    fs::write(directory.join("bin/helper"), b"fixture").unwrap();
    let mut manifest = minimal_manifest();
    manifest.id = "com.oxideterm.terminal.mosh".into();
    manifest.tags = Some(vec!["remote-connections".into()]);
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::TerminalTransport,
        entry: "bin/helper".into(),
    });
    manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
        oxideterm: Some(">=2.2.2".into()),
    });
    manifest.contributes = Some(
        serde_json::from_value(serde_json::json!({
            "terminalTransport": {"protocol":"mosh", "protocolVersion":1}
        }))
        .unwrap(),
    );
    write_manifest(&directory, &manifest);
    let mut registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.catalog_tags(&manifest.id), ["remote-connections"]);
    assert!(registry.mosh_executable().is_none());
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    assert_eq!(
        registry.mosh_executable(),
        Some(directory.join("bin/helper").canonicalize().unwrap())
    );
    assert!(registry.process_activation_plans().is_empty());
    registry.set_plugin_enabled(&manifest.id, false).unwrap();
    assert!(registry.mosh_executable().is_none());
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    for (range, version) in [("<2.2.2", 1), (">=2.2.2", 2)] {
        manifest.engines.as_mut().unwrap().oxideterm = Some(range.into());
        manifest
            .contributes
            .as_mut()
            .unwrap()
            .terminal_transport
            .as_mut()
            .unwrap()
            .protocol_version = version;
        write_manifest(&directory, &manifest);
        assert!(
            NativePluginRegistry::discover(&settings)
                .mosh_executable()
                .is_none()
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn et_helper_requires_an_enabled_approved_compatible_private_manifest() {
    let root = unique_temp_dir("et-plugin");
    let settings = root.join("settings.json");
    let directory = native_plugins_dir(&settings).join("et");
    let entry = directory.join("bin/oxideterm-et-plugin");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(&entry, b"fixture").unwrap();
    let mut manifest = minimal_manifest();
    manifest.id = "com.oxideterm.terminal.et".into();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Helper,
        entry: "bin/oxideterm-et-plugin".into(),
    });
    manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
        oxideterm: Some(">=2.2.2".into()),
    });
    manifest.contributes = Some(serde_json::from_value(serde_json::json!({
        "helper": {"feature": "terminal-transport", "protocol": "oxideterm-et", "protocolVersion": 1}
    })).unwrap());
    write_manifest(&directory, &manifest);
    let mut registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.et_executable(), None);
    let mut config = load_native_plugin_config(registry.config_path());
    config
        .plugins
        .entry(manifest.id.clone())
        .or_default()
        .enabled = true;
    save_native_plugin_config(registry.config_path(), &config).unwrap();
    registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.et_executable(), None);
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    assert_eq!(
        registry.et_executable(),
        Some(entry.canonicalize().unwrap())
    );
    assert_eq!(registry.mosh_executable(), None);
    assert!(registry.process_activation_plans().is_empty());
    registry.set_plugin_enabled(&manifest.id, false).unwrap();
    assert_eq!(registry.et_executable(), None);
    registry.set_plugin_enabled(&manifest.id, true).unwrap();

    let mut incompatible = manifest.clone();
    incompatible.engines.as_mut().unwrap().oxideterm = Some("<2.2.2".into());
    write_manifest(&directory, &incompatible);
    assert_eq!(
        NativePluginRegistry::discover(&settings).et_executable(),
        None
    );

    let mut no_host_range = manifest.clone();
    no_host_range.engines = None;
    assert_eq!(
        validate_native_plugin_manifest(&no_host_range).unwrap_err(),
        "Helper plugins must declare a host version range"
    );
    let mut wrong_protocol = manifest.clone();
    wrong_protocol
        .contributes
        .as_mut()
        .unwrap()
        .helper
        .as_mut()
        .unwrap()
        .protocol_version = 2;
    assert_eq!(
        validate_native_plugin_manifest(&wrong_protocol).unwrap_err(),
        "Unsupported helper feature, protocol or version"
    );
    manifest.contributes.as_mut().unwrap().terminal_transport = Some(
        serde_json::from_value(serde_json::json!({"protocol":"mosh", "protocolVersion":1}))
            .unwrap(),
    );
    assert_eq!(
        validate_native_plugin_manifest(&manifest).unwrap_err(),
        "Helper processes cannot declare ordinary plugin contributions"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
fn vcxsrv_helper_requires_explicit_approval_and_the_official_identity() {
    let root = tempfile::tempdir().unwrap();
    let settings = root.path().join("settings.json");
    let id = NativePluginRegistry::VCXSRV_ID;
    let mut manifest = serde_json::json!({
        "id": id, "name": "X11", "version": "0.1.0",
        "runtime": {"kind": "helper", "entry": "bin/vcxsrv.exe"},
        "engines": {"oxideterm": format!("={}", oxideterm_environment::app_version())},
        "permissions": {"capabilities": ["runtime.process.trusted"]},
        "contributes": {"helper": {"feature":"x11-server", "protocol":"vcxsrv","protocolVersion":1}}
    });
    let package = plugin_package(&[
        ("plugin.json", manifest.to_string()),
        ("bin/vcxsrv.exe", "fixture".into()),
    ]);
    NativePluginRegistry::install_plugin_package(&settings, id, None, &package).unwrap();
    let mut registry = NativePluginRegistry::discover(&settings);
    assert_eq!(registry.vcxsrv_executable(), None);
    registry.set_plugin_enabled(id, true).unwrap();
    assert_eq!(
        registry.vcxsrv_executable(),
        Some(
            native_plugins_dir(&settings)
                .join(id)
                .join("bin/vcxsrv.exe")
                .canonicalize()
                .unwrap()
        )
    );
    assert!(registry.process_activation_plans().is_empty());
    registry.set_plugin_enabled(id, false).unwrap();
    assert_eq!(registry.vcxsrv_executable(), None);
    manifest["id"] = "com.example.unrelated".into();
    let other = serde_json::from_value(manifest).unwrap();
    assert!(
        validate_native_plugin_manifest(&other)
            .unwrap_err()
            .contains("Unsupported X11")
    );
}

#[test]
fn security_key_provider_requires_trust_compatibility_and_private_runtime() {
    let root = unique_temp_dir("security-key-plugin");
    let settings = root.join("settings.json");
    let directory = native_plugins_dir(&settings).join("fido2");
    fs::create_dir_all(directory.join("bin")).unwrap();
    fs::write(directory.join("bin/helper"), b"fixture").unwrap();
    let mut manifest = minimal_manifest();
    manifest.id = "com.oxideterm.auth.fido2".into();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Helper,
        entry: "bin/helper".into(),
    });
    manifest.engines = Some(oxideterm_plugin_manifest::NativePluginEngines {
        oxideterm: Some(">=2.2.2".into()),
    });
    manifest.contributes = Some(
        serde_json::from_value(serde_json::json!({
            "helper": {
                "feature": "ssh-authentication",
                "protocol": "oxideterm-security-key",
                "protocolVersion": 1
            }
        }))
        .unwrap(),
    );
    write_manifest(&directory, &manifest);
    let mut registry = NativePluginRegistry::discover(&settings);
    assert!(registry.security_key_executable().is_none());
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    assert_eq!(
        registry.security_key_executable(),
        Some(directory.join("bin/helper").canonicalize().unwrap())
    );
    assert!(registry.process_activation_plans().is_empty());
    registry.set_plugin_enabled(&manifest.id, false).unwrap();
    assert!(registry.security_key_executable().is_none());
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    for (range, version) in [("<2.2.2", 1), (">=2.2.2", 2)] {
        manifest.engines.as_mut().unwrap().oxideterm = Some(range.into());
        manifest
            .contributes
            .as_mut()
            .unwrap()
            .helper
            .as_mut()
            .unwrap()
            .protocol_version = version;
        write_manifest(&directory, &manifest);
        assert!(
            NativePluginRegistry::discover(&settings)
                .security_key_executable()
                .is_none()
        );
    }
    manifest.engines.as_mut().unwrap().oxideterm = Some(">=2.2.2".into());
    manifest
        .contributes
        .as_mut()
        .unwrap()
        .helper
        .as_mut()
        .unwrap()
        .protocol_version = 1;
    for (feature, protocol) in [
        ("acp", "oxideterm-security-key"),
        ("ssh-authentication", "acp"),
    ] {
        let helper = manifest
            .contributes
            .as_mut()
            .unwrap()
            .helper
            .as_mut()
            .unwrap();
        helper.feature = feature.into();
        helper.protocol = protocol.into();
        write_manifest(&directory, &manifest);
        assert!(
            NativePluginRegistry::discover(&settings)
                .security_key_executable()
                .is_none(),
            "Unexpected SSH provider for {feature}/{protocol}"
        );
    }
    let helper = manifest
        .contributes
        .as_mut()
        .unwrap()
        .helper
        .as_mut()
        .unwrap();
    helper.feature = "ssh-authentication".into();
    helper.protocol = "oxideterm-security-key".into();
    manifest.contributes.as_mut().unwrap().tabs = Some(vec![NativePluginTabDef {
        id: "tab".into(),
        title: "Invalid extra contribution".into(),
        icon: "key".into(),
    }]);
    assert!(
        validate_native_plugin_manifest(&manifest)
            .unwrap_err()
            .contains("ordinary plugin contributions")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn wasm_activation_plans_are_host_owned() {
    let temp_dir = unique_temp_dir("plugin-wasm-activation-plan");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("wasm");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();

    let mut manifest = minimal_manifest();
    manifest.id = "com.example.wasm".to_string();
    manifest.name = "Wasm".to_string();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Wasm,
        entry: "plugin.wasm".to_string(),
    });
    write_manifest(&plugin_dir, &manifest);

    let registry = NativePluginRegistry::discover(&settings_path);
    let plans = registry.wasm_activation_plans();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].plugin_id, "com.example.wasm");
    assert_eq!(plans[0].entry, "plugin.wasm");
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn manifest_only_contributions_follow_persisted_enable_state() {
    let temp_dir = unique_temp_dir("plugin-contributions");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.contributes = Some(sample_contributes());
    // sample_contributes declares an input interceptor, whose registration the
    // host gates behind these capabilities.
    manifest.permissions.capabilities =
        vec!["terminal.content.read".into(), "terminal.write".into()];
    write_manifest(&plugin_dir, &manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    // The interceptor capabilities require approval before the plugin becomes
    // ready; enabling records the approval.
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    assert_eq!(
        registry.plugins()[0].state,
        NativePluginState::ReadyManifestOnly
    );
    let contributions = registry.contributions();
    assert_eq!(contributions.tabs.len(), 1);
    assert_eq!(contributions.sidebar_panels.len(), 1);
    assert_eq!(contributions.settings.len(), 1);
    assert_eq!(contributions.ai_tools.len(), 1);
    assert_eq!(contributions.terminal_shortcuts.len(), 1);
    assert_eq!(contributions.terminal_transports.len(), 1);
    assert_eq!(contributions.connection_hooks.len(), 1);
    assert_eq!(contributions.api_commands.len(), 1);
    assert_eq!(contributions.host_monitors.len(), 1);
    assert_eq!(contributions.terminal_toolbar_actions.len(), 1);
    assert_eq!(
        contributions.terminal_toolbar_actions[0]
            .definition
            .default_state,
        "off"
    );
    assert_eq!(
        contributions.terminal_toolbar_actions[0]
            .definition
            .states
            .len(),
        2
    );
    assert_eq!(
        contributions
            .host_monitor("com.example.demo", "workers")
            .unwrap()
            .definition
            .title,
        "Workers"
    );
    assert!(
        contributions
            .host_monitor("com.example.other", "workers")
            .is_none()
    );
    registry
        .set_plugin_enabled("com.example.demo", false)
        .unwrap();
    assert_eq!(registry.contributions().total_count(), 0);
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    let config = load_native_plugin_config(registry.config_path());
    assert!(!config.plugins["com.example.demo"].enabled);
    assert_eq!(
        config.plugins["com.example.demo"].runtime_kind.as_deref(),
        Some("manifest-only")
    );
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    assert_eq!(
        registry.plugins()[0].state,
        NativePluginState::ReadyManifestOnly
    );
    assert_eq!(registry.contributions().tabs[0].definition.id, "demo-tab");
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn plugin_setting_values_resolve_defaults_validate_and_persist() {
    let temp_dir = unique_temp_dir("plugin-setting-values");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.contributes = Some(sample_contributes());
    // sample_contributes declares an input interceptor, whose registration the
    // host gates behind these capabilities.
    manifest.permissions.capabilities =
        vec!["terminal.content.read".into(), "terminal.write".into()];
    write_manifest(&plugin_dir, &manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    // The interceptor capabilities require approval before contributions are
    // served; enabling records the approval.
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    assert_eq!(
        registry.plugin_setting_value("com.example.demo", "mode"),
        Some(Value::String("auto".to_string()))
    );
    assert!(
        registry
            .set_plugin_setting_value(
                "com.example.demo",
                "mode",
                Value::String("manual".to_string()),
            )
            .is_err()
    );
    registry
        .set_plugin_setting_value(
            "com.example.demo",
            "mode",
            Value::String("auto".to_string()),
        )
        .unwrap();

    let loaded = load_native_plugin_config(registry.config_path());
    assert_eq!(
        loaded.settings["com.example.demo"]["mode"],
        Value::String("auto".to_string())
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn plugin_storage_values_are_plugin_scoped_validated_and_persisted() {
    let temp_dir = unique_temp_dir("plugin-storage-values");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let first_plugin_dir = plugins_dir.join("demo-a");
    let second_plugin_dir = plugins_dir.join("demo-b");
    fs::create_dir_all(&first_plugin_dir).unwrap();
    fs::create_dir_all(&second_plugin_dir).unwrap();
    write_manifest(&first_plugin_dir, &minimal_manifest());
    let mut second_manifest = minimal_manifest();
    second_manifest.id = "com.example.other".to_string();
    write_manifest(&second_plugin_dir, &second_manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    registry
        .set_plugin_storage_value(
            "com.example.demo",
            "recent",
            serde_json::json!({"path": "/tmp/a"}),
        )
        .unwrap();
    registry
        .set_plugin_storage_value(
            "com.example.other",
            "recent",
            serde_json::json!({"path": "/tmp/b"}),
        )
        .unwrap();

    assert_eq!(
        registry.plugin_storage_value("com.example.demo", "recent"),
        Some(serde_json::json!({"path": "/tmp/a"}))
    );
    assert_eq!(
        registry.plugin_storage_value("com.example.other", "recent"),
        Some(serde_json::json!({"path": "/tmp/b"}))
    );

    let loaded = load_native_plugin_config(registry.config_path());
    assert_eq!(
        loaded.storage["com.example.demo"]["recent"],
        serde_json::json!({"path": "/tmp/a"})
    );
    assert!(
        registry
            .set_plugin_storage_value("com.example.demo", "", serde_json::json!({"invalid": true}),)
            .is_err()
    );
    let oversized_key = "x".repeat(PLUGIN_STORAGE_MAX_KEY_BYTES + 1);
    assert!(
        registry
            .set_plugin_storage_value("com.example.demo", &oversized_key, Value::Null)
            .is_err()
    );
    assert!(
        registry
            .set_plugin_storage_value(
                "com.example.demo",
                "too-large",
                Value::String("x".repeat(PLUGIN_STORAGE_MAX_PLUGIN_BYTES + 1)),
            )
            .is_err()
    );

    registry
        .remove_plugin_storage_value("com.example.demo", "recent")
        .unwrap();
    assert_eq!(
        registry.plugin_storage_value("com.example.demo", "recent"),
        None
    );
    let flush = registry
        .stage_storage_change(
            "com.example.demo",
            "recent",
            Some(serde_json::json!("first")),
        )
        .unwrap()
        .unwrap();
    assert!(
        registry
            .stage_storage_change(
                "com.example.demo",
                "recent",
                Some(serde_json::json!("latest"))
            )
            .unwrap()
            .is_none()
    );
    assert_eq!(
        load_native_plugin_config(registry.config_path()).storage["com.example.demo"]["recent"],
        serde_json::json!("latest")
    );
    flush().unwrap();
    assert_eq!(
        load_native_plugin_config(registry.config_path()).storage["com.example.demo"]["recent"],
        serde_json::json!("latest")
    );
    assert!(
        registry
            .stage_storage_change(
                "com.example.demo",
                "recent",
                Some(serde_json::json!("latest"))
            )
            .unwrap()
            .is_none()
    );
    let pending = registry
        .stage_storage_change(
            "com.example.demo",
            "recent",
            Some(serde_json::json!("obsolete")),
        )
        .unwrap()
        .unwrap();
    registry
        .remove_plugin_storage_value("com.example.demo", "recent")
        .unwrap();
    pending().unwrap();
    let saved = load_native_plugin_config(registry.config_path());
    assert!(!saved.storage.contains_key("com.example.demo"));
    assert_eq!(
        saved.storage["com.example.other"]["recent"]["path"],
        "/tmp/b"
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn runtime_registrations_feed_host_owned_contribution_store_and_cleanup() {
    let temp_dir = unique_temp_dir("plugin-runtime-registrations");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.contributes = Some(NativePluginContributes {
        terminal_hooks: Some(NativePluginTerminalHooksDef {
            input_interceptor: Some(true),
            output_processor: Some(true),
            shortcuts: Some(vec![NativePluginShortcutDef {
                key: "Ctrl+Shift+K".to_string(),
                command: "demo.focus".to_string(),
            }]),
        }),
        ..NativePluginContributes::default()
    });
    // The declared input interceptor and output processor are gated behind
    // these capabilities by manifest validation.
    manifest.permissions.capabilities =
        vec!["terminal.content.read".into(), "terminal.write".into()];
    write_manifest(&plugin_dir, &manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    // The interceptor capabilities require approval before the plugin serves
    // contributions; enabling records the approval.
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "cmd-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::Command,
            metadata: serde_json::json!({
                "id": "demo.run",
                "label": "Run Demo",
                "icon": "play",
                "shortcut": "cmd+shift+d",
                "section": "Demo",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "key-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::Keybinding,
            metadata: serde_json::json!({
                "keybinding": "Cmd+Shift+R",
                "command": "demo.run",
                "label": "Run Demo",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "status-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::StatusBar,
            metadata: serde_json::json!({
                "text": "Demo Ready",
                "alignment": "right",
                "priority": 10,
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "menu-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::ContextMenu,
            metadata: serde_json::json!({
                "target": "terminal",
                "items": [
                    { "label": "Run Demo", "icon": "play", "enabled": true, "tabId":"tools", "controlId":"text" }
                ],
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "theme-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "app",
                "method": "onThemeChange",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "custom-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "events",
                "method": "on",
                "name": "build.done",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "layout-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "ui",
                "method": "onLayoutChange",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "saved-forwards-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "forward",
                "method": "onSavedForwardsChange",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "transfer-progress-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "transfers",
                "method": "onProgress",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "profiler-metrics-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "profiler",
                "method": "onMetrics",
                "nodeId": "node-1",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "ide-active-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "ide",
                "method": "onActiveFileChange",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "ai-message-sub-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::EventSubscription,
            metadata: serde_json::json!({
                "namespace": "ai",
                "method": "onMessage",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "terminal-shortcut-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::TerminalShortcut,
            metadata: serde_json::json!({
                "command": "demo.focus",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "terminal-input-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::TerminalInputInterceptor,
            metadata: serde_json::json!({
                "command": "demo.input",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "terminal-output-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::TerminalOutputProcessor,
            metadata: serde_json::json!({
                "command": "demo.output",
            }),
        })
        .unwrap();

    let contributions = registry.contributions();
    assert_eq!(contributions.runtime_commands[0].command, "demo.run");
    assert_eq!(contributions.runtime_commands[0].label, "Run Demo");
    assert_eq!(
        contributions.runtime_keybindings[0].keybinding,
        "Cmd+Shift+R"
    );
    assert_eq!(
        contributions.runtime_keybindings[0].normalized_keybinding,
        "ctrl+r+shift"
    );
    assert_eq!(contributions.runtime_keybindings[0].command, "demo.run");
    assert_eq!(
        contributions.runtime_keybindings[1].keybinding,
        "Ctrl+Shift+K"
    );
    assert_eq!(
        contributions.runtime_keybindings[1].normalized_keybinding,
        "ctrl+k+shift"
    );
    assert_eq!(contributions.runtime_keybindings[1].command, "demo.focus");
    assert_eq!(
        contributions.runtime_terminal_input_interceptors[0].command,
        "demo.input"
    );
    assert_eq!(
        contributions.runtime_terminal_output_processors[0].command,
        "demo.output"
    );
    assert_eq!(
        contributions
            .runtime_keybinding_for_normalized_key("ctrl+r+shift")
            .map(|entry| entry.command.as_str()),
        Some("demo.run")
    );
    assert_eq!(contributions.runtime_status_items[0].alignment, "right");
    assert_eq!(contributions.runtime_context_menus[0].target, "terminal");
    assert_eq!(
        contributions.runtime_context_menus[0].items[0]
            .tab_id
            .as_deref(),
        Some("tools")
    );
    assert_eq!(
        contributions.runtime_context_menus[0].items[0]
            .control_id
            .as_deref(),
        Some("text")
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for(NATIVE_PLUGIN_APP_THEME_CHANGED_EVENT)[0]
            .registration_id,
        "theme-sub-1"
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for("plugin.com.example.demo:build.done")[0]
            .registration_id,
        "custom-sub-1"
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for(NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT)[0]
            .registration_id,
        "layout-sub-1"
    );
    assert_eq!(
        contributions
            .runtime_event_subscriptions_for(NATIVE_PLUGIN_FORWARD_SAVED_FORWARDS_CHANGED_EVENT)[0]
            .registration_id,
        "saved-forwards-sub-1"
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for(NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT)[0]
            .registration_id,
        "transfer-progress-sub-1"
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for(NATIVE_PLUGIN_PROFILER_METRICS_EVENT)[0]
            .filter,
        Some(serde_json::json!({ "nodeId": "node-1" }))
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for(NATIVE_PLUGIN_IDE_ACTIVE_FILE_CHANGED_EVENT)
            [0]
        .registration_id,
        "ide-active-sub-1"
    );
    assert_eq!(
        contributions.runtime_event_subscriptions_for(NATIVE_PLUGIN_AI_MESSAGE_EVENT)[0]
            .registration_id,
        "ai-message-sub-1"
    );
    assert_eq!(contributions.total_count(), 16);

    assert!(registry.dispose_runtime_registration("com.example.demo", "cmd-1"));
    assert!(registry.contributions().runtime_commands.is_empty());
    assert_eq!(
        registry.cleanup_runtime_plugin_contributions("com.example.demo"),
        14
    );
    assert_eq!(registry.contributions().total_count(), 1);
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn terminal_shortcut_registration_requires_manifest_declaration() {
    let temp_dir = unique_temp_dir("plugin-terminal-shortcut-gate");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    write_manifest(&plugin_dir, &minimal_manifest());

    let mut registry = NativePluginRegistry::discover(&settings_path);
    let error = registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "terminal-shortcut-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::TerminalShortcut,
            metadata: serde_json::json!({
                "command": "demo.focus",
            }),
        })
        .unwrap_err();

    assert!(error.contains("not declared in manifest contributes.terminalHooks.shortcuts"));
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn toggling_another_plugin_preserves_loading_and_active_tabs() {
    let directory = unique_temp_dir("plugin-toggle-runtime");
    let settings_path = directory.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("com.example.demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Wasm,
        entry: "plugin.wasm".into(),
    });
    manifest.contributes = Some(sample_contributes());
    // sample_contributes declares an input interceptor, whose registration the
    // host gates behind these capabilities.
    manifest.permissions.capabilities =
        vec!["terminal.content.read".into(), "terminal.write".into()];
    fs::write(plugin_dir.join("plugin.wasm"), b"\0asm").unwrap();
    write_manifest(&plugin_dir, &manifest);
    let other_dir = plugins_dir.join("com.example.other");
    fs::create_dir_all(&other_dir).unwrap();
    let mut other = minimal_manifest();
    other.id = "com.example.other".into();
    write_manifest(&other_dir, &other);
    let mut registry = NativePluginRegistry::discover(&settings_path);
    registry.set_plugin_enabled(&manifest.id, true).unwrap();
    registry.mark_runtime_loading(&manifest.id).unwrap();
    registry.apply_runtime_registration(PluginRegistration {
        registration_id: "view".into(), plugin_id: manifest.id.clone(), kind: PluginRegistrationKind::Tab,
        metadata: serde_json::json!({"tabId":"demo-tab","schema":{"kind":"form","controls":[{"kind":"text","id":"status","value":"Ready"}]}}),
    }).unwrap();
    let declaration = registry
        .contributions()
        .tab_contribution(&manifest.id, "demo-tab")
        .unwrap();
    let view = registry
        .contributions()
        .runtime_tab_view(&manifest.id, "demo-tab")
        .unwrap();
    for state in [NativePluginState::Loading, NativePluginState::Active] {
        match state {
            NativePluginState::Loading => registry.mark_runtime_loading(&manifest.id).unwrap(),
            NativePluginState::Active => registry.mark_runtime_active(&manifest.id).unwrap(),
            _ => unreachable!(),
        }
        registry.set_plugin_enabled(&other.id, false).unwrap();
        assert_eq!(
            registry
                .contributions()
                .tab_contribution(&manifest.id, "demo-tab"),
            Some(declaration.clone()),
            "{state:?}"
        );
        assert_eq!(
            registry
                .contributions()
                .runtime_tab_view(&manifest.id, "demo-tab"),
            Some(view.clone()),
            "{state:?}"
        );
        let mut refreshed = NativePluginRegistry::discover(&settings_path);
        refreshed.preserve_unchanged_runtimes(&registry);
        assert_eq!(
            refreshed
                .plugins()
                .iter()
                .find(|plugin| plugin.manifest.id == manifest.id)
                .unwrap()
                .state,
            state
        );
        assert_eq!(
            refreshed
                .contributions()
                .runtime_tab_view(&manifest.id, "demo-tab"),
            Some(view.clone())
        );
        registry = refreshed;
    }
    registry.uninstall_plugin(&other.id, false).unwrap();
    assert_eq!(
        registry
            .contributions()
            .runtime_tab_view(&manifest.id, "demo-tab"),
        Some(view)
    );
    let mut changed_manifest = manifest.clone();
    changed_manifest.name = "Updated demo".into();
    write_manifest(&plugin_dir, &changed_manifest);
    let mut changed = NativePluginRegistry::discover(&settings_path);
    changed.preserve_unchanged_runtimes(&registry);
    assert!(
        changed
            .contributions()
            .runtime_tab_view(&manifest.id, "demo-tab")
            .is_none()
    );
    registry.set_plugin_enabled(&manifest.id, false).unwrap();
    assert!(
        registry
            .contributions()
            .tab_contribution(&manifest.id, "demo-tab")
            .is_none()
    );
    assert!(
        registry
            .contributions()
            .runtime_tab_view(&manifest.id, "demo-tab")
            .is_none()
    );
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn terminal_hook_registration_requires_manifest_declaration() {
    let temp_dir = unique_temp_dir("plugin-terminal-hook-gate");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    write_manifest(&plugin_dir, &minimal_manifest());

    let mut registry = NativePluginRegistry::discover(&settings_path);
    let input_error = registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "terminal-input-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::TerminalInputInterceptor,
            metadata: serde_json::json!({
                "command": "demo.input",
            }),
        })
        .unwrap_err();
    let output_error = registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "terminal-output-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::TerminalOutputProcessor,
            metadata: serde_json::json!({
                "command": "demo.output",
            }),
        })
        .unwrap_err();

    assert!(input_error.contains("inputInterceptor not declared"));
    assert!(output_error.contains("outputProcessor not declared"));
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn runtime_tab_and_sidebar_views_require_manifest_declarations_and_valid_schema() {
    let temp_dir = unique_temp_dir("plugin-declarative-ui");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.contributes = Some(NativePluginContributes {
        tabs: Some(vec![NativePluginTabDef {
            id: "deploy".to_string(),
            title: "Deploy".to_string(),
            icon: "rocket".to_string(),
        }]),
        sidebar_panels: Some(vec![NativePluginSidebarDef {
            id: "jobs".to_string(),
            title: "Jobs".to_string(),
            icon: "list".to_string(),
            position: "top".to_string(),
        }]),
        activity_bar_items: Some(vec![NativePluginActivityBarItemDef {
            id: "refresh".to_string(),
            title: "Refresh".to_string(),
            icon: "refresh-cw".to_string(),
            command: "dashboard.refresh".to_string(),
            position: "top".to_string(),
        }]),
        ..NativePluginContributes::default()
    });
    write_manifest(&plugin_dir, &manifest);

    let schema = serde_json::json!({
        "kind": "form",
        "sections": [{
            "id": "deploy",
            "title": "Deploy",
            "controls": [
                { "kind": "text", "id": "target", "label": "Target" },
                { "kind": "select", "id": "env", "label": "Environment", "options": [
                    { "label": "Prod", "value": "prod" }
                ] },
                { "kind": "button", "id": "run", "label": "Run" }
            ]
        }]
    });
    let mut registry = NativePluginRegistry::discover(&settings_path);
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "tab-view-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::Tab,
            metadata: serde_json::json!({
                "tabId": "deploy",
                "schema": schema,
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "activity-item-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::ActivityBarItem,
            metadata: serde_json::json!({
                "itemId": "refresh",
            }),
        })
        .unwrap();
    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "sidebar-view-1".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::SidebarPanel,
            metadata: serde_json::json!({
                "panelId": "jobs",
                "schema": {
                    "kind": "form",
                    "controls": [
                        { "kind": "emptyState", "label": "No jobs" }
                    ]
                },
            }),
        })
        .unwrap();

    let contributions = registry.contributions();
    assert_eq!(
        contributions
            .runtime_tab_view("com.example.demo", "deploy")
            .unwrap()
            .title,
        "Deploy"
    );
    assert_eq!(contributions.runtime_sidebar_panels()[0].panel_id, "jobs");
    let activity_item = &contributions.runtime_activity_bar_items()[0];
    assert_eq!(activity_item.item_id, "refresh");
    assert_eq!(activity_item.icon, "refresh-cw");
    assert_eq!(activity_item.command, "dashboard.refresh");

    registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "activity-item-replacement".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::ActivityBarItem,
            metadata: serde_json::json!({
                "itemId": "refresh",
                "command": "runtime.cannot.override",
            }),
        })
        .unwrap();
    let activity_items = registry.contributions().runtime_activity_bar_items();
    assert_eq!(activity_items.len(), 1);
    assert_eq!(
        activity_items[0].registration_id,
        "activity-item-replacement"
    );
    assert_eq!(activity_items[0].command, "dashboard.refresh");

    let undeclared_error = registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "tab-view-2".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::Tab,
            metadata: serde_json::json!({
                "tabId": "unknown",
                "schema": { "kind": "form", "controls": [{ "kind": "divider" }] },
            }),
        })
        .unwrap_err();
    assert!(undeclared_error.contains("not declared"));

    let undeclared_activity_error = registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "activity-item-2".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::ActivityBarItem,
            metadata: serde_json::json!({
                "itemId": "unknown",
            }),
        })
        .unwrap_err();
    assert!(undeclared_activity_error.contains("not declared"));

    let schema_error = registry
        .apply_runtime_registration(PluginRegistration {
            registration_id: "tab-view-3".to_string(),
            plugin_id: "com.example.demo".to_string(),
            kind: PluginRegistrationKind::Tab,
            metadata: serde_json::json!({
                "tabId": "deploy",
                "schema": { "kind": "form", "controls": [{ "kind": "reactComponent" }] },
            }),
        })
        .unwrap_err();
    assert!(schema_error.contains("unsupported value"));

    assert!(registry.dispose_runtime_registration("com.example.demo", "tab-view-1"));
    assert!(
        registry
            .contributions()
            .runtime_tab_view("com.example.demo", "deploy")
            .is_none()
    );
    assert_eq!(
        registry.cleanup_runtime_plugin_contributions("com.example.demo"),
        2
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn disabled_or_loading_declarative_buttons_are_not_actionable() {
    let active: NativePluginDeclarativeUiControl = serde_json::from_value(serde_json::json!({
        "kind": "button", "id": "run", "label": "Run"
    }))
    .unwrap();
    let mut disabled = active.clone();
    disabled.disabled = true;
    let mut loading = active.clone();
    loading.loading = true;
    let mut icon_button = active.clone();
    icon_button.kind = "iconButton".to_string();
    icon_button.icon = Some("refresh-cw".to_string());

    assert!(native_plugin_declarative_control_is_actionable(&active));
    assert!(native_plugin_declarative_control_is_actionable(
        &icon_button
    ));
    assert!(!native_plugin_declarative_control_is_actionable(&disabled));
    assert!(!native_plugin_declarative_control_is_actionable(&loading));
}

#[test]
fn data_grid_validates_sort_columns_and_row_keys_across_row_formats() {
    use serde_json::json;

    let schema = runtime_declarative_ui_schema(&json!({"controls":[
        {"kind":"dataGrid","id":"results","selectable":true,"rowKey":"id",
         "columnDefs":[
             {"key":"amount","label":"Balance","dataType":"DECIMAL","align":"right","width":180,"sortable":true},
             {"key":"id","label":"ID","sortable":false}
         ],
         "sortBy":"amount","sortDir":"desc","showRowNumbers":false,
         "rows":[{"id":7,"amount":null},[{"$type":"decimal","value":"9.0001"},8]]},
        {"kind":"data-grid","id":"unkeyed","columns":["name"],"selectable":true,"rows":[["Alice"]]}
    ]})).unwrap();
    validate_native_plugin_declarative_ui_schema(&schema).unwrap();
    let grid = &schema.controls[0];
    let columns = grid.column_defs.as_ref().unwrap();
    assert_eq!(columns[0].data_type.as_deref(), Some("DECIMAL"));
    assert_eq!(columns[1].sortable, Some(false));
    assert_eq!(grid.show_row_numbers, Some(false));

    for (control, expected) in [
        (json!({"kind":"data-grid","columns":["id"]}), "requires id"),
        (
            json!({"kind":"dataGrid","id":"g","columns":["id","id"]}),
            "Duplicate data grid column",
        ),
        (
            json!({"kind":"dataGrid","id":"g","columns":["id"],"sortBy":"other"}),
            "sortBy",
        ),
        (
            json!({"kind":"dataGrid","id":"g","columns":["id"],"sortBy":"id","sortDir":"up"}),
            "sortDir",
        ),
        (
            json!({"kind":"dataGrid","id":"g","columns":["id"],"rows":[42]}),
            "objects or arrays",
        ),
        (
            json!({"kind":"data-grid","id":"g","columns":["name","id"],"rowKey":"id",
                "rows":[{"name":"A","id":7},["B",7]]}),
            "Duplicate",
        ),
        (
            json!({"kind":"dataGrid","id":"g","columns":["name","id"],"rowKey":"id",
                "rows":[["B"]]}),
            "scalar identity",
        ),
    ] {
        let invalid = runtime_declarative_ui_schema(&json!({"controls":[control]})).unwrap();
        let error = validate_native_plugin_declarative_ui_schema(&invalid).unwrap_err();
        assert!(error.contains(expected), "{control}: {error}");
    }

    let connection = serde_json::from_value(json!({"connections":[{
        "id":"db","title":"Database","icon":"database",
        "form":{"controls":[{"kind":"stack","children":[grid]}]}
    }]}))
    .unwrap();
    assert!(
        validate_native_plugin_contributions(&connection)
            .unwrap_err()
            .contains("fields and layout")
    );
}

#[test]
fn declarative_component_schema_accepts_shared_components_and_rejects_unsafe_shapes() {
    let schema = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 1,
        "kind": "form",
        "controls": [{
            "kind": "card",
            "variant": "inspector",
            "children": [
                { "kind": "statusBadge", "label": "Ready", "tone": "success" },
                { "kind": "textarea", "id": "payload", "value": "first\nsecond" },
                { "kind": "table", "id": "messages", "selectable": true, "rowKey": "id", "rows": [{"id":"a"}, {"id":"b"}] },
                { "kind": "textWorkbench", "id": "tools", "options":[{"label":"Encode","value":{"command":"base64.encode"}}] },
                { "kind": "select", "id": "environment", "options": [
                    { "label": "Production", "value": "production" }
                ] },
                { "kind": "slider", "id": "parallelism", "min": 1, "max": 8, "step": 1 },
                { "kind": "iconButton", "id": "refresh", "icon": "refresh-cw", "label": "Refresh" },
                { "kind": "columns", "children": [
                    { "kind": "stack", "label": "Recent work", "children": [
                        { "kind": "actionRow", "children": [
                            { "kind": "button", "id": "open", "label": "Build server" },
                            { "kind": "iconButton", "id": "pin", "icon": "pin", "label": "Pin" }
                        ] }
                    ] },
                    { "kind": "markdown", "text": "No active tasks" }
                ] }
            ]
        }]
    }))
    .unwrap();
    assert!(validate_native_plugin_declarative_ui_schema(&schema).is_ok());

    for (control, expected) in [
        (serde_json::json!({"kind":"textarea"}), "requires id"),
        (
            serde_json::json!({"kind":"textarea", "id":"body", "value":42}),
            "strings or null",
        ),
        (
            serde_json::json!({"kind":"table", "selectable":true}),
            "require id and rowKey",
        ),
        (
            serde_json::json!({"kind":"table", "id":"messages", "rowKey":"id", "rows":[{"id":"a"},{"id":"a"}]}),
            "Duplicate",
        ),
        (
            serde_json::json!({"kind":"table", "id":"messages", "rowKey":"id", "rows":[{"id":"a"},{}]}),
            "scalar identity",
        ),
    ] {
        let invalid =
            runtime_declarative_ui_schema(&serde_json::json!({"controls":[control]})).unwrap();
        assert!(
            validate_native_plugin_declarative_ui_schema(&invalid)
                .unwrap_err()
                .contains(expected)
        );
    }

    let expanded_workbench = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 1,
        "kind": "form",
        "controls": [
            { "kind": "tabs", "id": "mode", "value": "query", "options": [
                { "label": "Query", "value": "query" },
                { "label": "Structure", "value": "structure" }
            ] },
            { "kind": "split", "direction": "horizontal", "sidebarWidth": 260, "children": [
                { "kind": "stack", "children": [
                    { "kind": "searchBar", "id": "filter", "placeholder": "Filter..." },
                    { "kind": "select", "id": "db", "options": [] },
                    { "kind": "tree", "id": "objects", "selectable": true, "nodes": [
                        { "id": "public", "label": "public", "expanded": true, "children": [
                            { "id": "public.users", "label": "users", "icon": "table" }
                        ] }
                    ] }
                ] },
                { "kind": "stack", "children": [
                    { "kind": "codeEditor", "id": "sql", "language": "sql", "lineNumbers": true, "size": "large" },
                    { "kind": "collapsible", "id": "advanced", "label": "Advanced", "collapsed": true, "children": [
                        { "kind": "switch", "id": "readonly", "label": "Read-only", "value": true }
                    ] },
                    { "kind": "table", "id": "results", "selectable": true, "rowKey": "id",
                      "columnDefs": [
                          { "key": "id", "label": "ID", "style": "narrow", "width": 64, "align": "right" },
                          { "key": "name", "label": "Name", "style": "primary" }
                      ],
                      "rows": [{"id": 1, "name": "alice"}, {"id": 2, "name": "bob"}] },
                    { "kind": "list", "id": "recent", "selectable": true, "rowKey": "id",
                      "rows": [{"id": 10, "label": "SELECT 1"}] }
                ] }
            ] }
        ]
    }))
    .unwrap();
    assert!(validate_native_plugin_declarative_ui_schema(&expanded_workbench).is_ok());

    let interactive_v2 = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 1,
        "kind": "workbench",
        "controls": [
            { "kind": "split", "id": "main-split", "resizable": true, "minSize": 180, "maxSize": 520, "sidebarWidth": 260, "children": [
                { "kind": "scroll", "id": "nav-scroll", "size": "fill", "children": [
                    { "kind": "contextMenu", "id": "nav-menu", "menuItems": [
                        { "id": "refresh", "label": "Refresh", "icon": "refresh-cw" },
                        { "divider": true },
                        { "id": "delete", "label": "Delete", "tone": "danger" }
                    ], "children": [
                        { "kind": "menuButton", "id": "actions", "label": "Actions", "menuItems": [
                            { "id": "new", "label": "New" }
                        ] }
                    ] }
                ] },
                { "kind": "grid", "minColWidth": 200, "children": [
                    { "kind": "chart", "id": "cpu", "variant": "line", "unit": "%", "colSpan": 2,
                      "series": [{ "label": "CPU", "tone": "accent", "values": [12.5, 48.0, 31.2] }] }
                ] }
            ] },
            { "kind": "drawer", "id": "details", "label": "Details", "side": "right", "open": true, "children": [
                { "kind": "markdown", "text": "Inspect" }
            ] },
            { "kind": "modal", "id": "confirm-edit", "label": "Edit", "open": false, "children": [
                { "kind": "divider" }
            ] }
        ]
    }))
    .unwrap();
    assert!(validate_native_plugin_declarative_ui_schema(&interactive_v2).is_ok());

    for (invalid_control, expected) in [
        (
            serde_json::json!({ "kind": "menuButton", "id": "m", "menuItems": [] }),
            "requires menuItems",
        ),
        (
            serde_json::json!({ "kind": "chart", "id": "c", "series": [] }),
            "requires series",
        ),
        (
            serde_json::json!({ "kind": "split", "id": "s", "resizable": true, "minSize": 400, "maxSize": 200 }),
            "minSize/maxSize",
        ),
        (
            serde_json::json!({ "kind": "drawer", "id": "d", "side": "top" }),
            "\"left\" or \"right\"",
        ),
    ] {
        let invalid = runtime_declarative_ui_schema(&serde_json::json!({
            "componentVersion": 1,
            "kind": "form",
            "controls": [invalid_control]
        }))
        .unwrap();
        assert!(
            validate_native_plugin_declarative_ui_schema(&invalid)
                .unwrap_err()
                .contains(expected),
            "expected error containing {expected}"
        );
    }

    let unsupported_version = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 2,
        "kind": "form",
        "controls": [{ "kind": "divider" }]
    }))
    .unwrap();
    assert!(
        validate_native_plugin_declarative_ui_schema(&unsupported_version)
            .unwrap_err()
            .contains("componentVersion")
    );

    let duplicate_ids = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 1,
        "kind": "form",
        "controls": [{
            "kind": "stack",
            "children": [
                { "kind": "text", "id": "target" },
                { "kind": "select", "id": "target", "options": [
                    { "label": "One", "value": 1 }
                ] }
            ]
        }]
    }))
    .unwrap();
    assert!(
        validate_native_plugin_declarative_ui_schema(&duplicate_ids)
            .unwrap_err()
            .contains("Duplicate")
    );

    let invalid_range = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 1,
        "kind": "form",
        "controls": [{ "kind": "slider", "id": "range", "min": 10, "max": 1 }]
    }))
    .unwrap();
    assert!(
        validate_native_plugin_declarative_ui_schema(&invalid_range)
            .unwrap_err()
            .contains("max")
    );

    let password_with_value = runtime_declarative_ui_schema(&serde_json::json!({
        "componentVersion": 1,
        "kind": "form",
        "controls": [{ "kind": "password", "id": "secret", "value": "plaintext" }]
    }))
    .unwrap();
    assert!(
        validate_native_plugin_declarative_ui_schema(&password_with_value)
            .unwrap_err()
            .contains("initial value")
    );
}

#[test]
fn runtime_registration_rejects_render_time_context_menu_predicate_shape() {
    let mut store = NativePluginContributionStore::default();
    let error = store
        .apply_runtime_registration(
            PluginRegistration {
                registration_id: "menu-1".to_string(),
                plugin_id: "com.example.demo".to_string(),
                kind: PluginRegistrationKind::ContextMenu,
                metadata: serde_json::json!({
                    "target": "terminal",
                    "items": [
                        { "label": "" }
                    ],
                }),
            },
            "Demo".to_string(),
        )
        .unwrap_err();

    assert!(error.contains("label"));
}

#[test]
fn runtime_event_subscription_rejects_invalid_custom_event_name() {
    let mut store = NativePluginContributionStore::default();
    let error = store
        .apply_runtime_registration(
            PluginRegistration {
                registration_id: "custom-sub-1".to_string(),
                plugin_id: "com.example.demo".to_string(),
                kind: PluginRegistrationKind::EventSubscription,
                metadata: serde_json::json!({
                    "namespace": "events",
                    "method": "on",
                    "name": "../escape",
                }),
            },
            "Demo".to_string(),
        )
        .unwrap_err();

    assert!(error.contains("Plugin event name"));
}

#[test]
fn malformed_contribution_definition_is_rejected_with_diagnostic() {
    let temp_dir = unique_temp_dir("plugin-bad-contribution");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("demo");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.contributes = Some(NativePluginContributes {
        settings: Some(vec![NativePluginSettingDef {
            id: "mode".to_string(),
            setting_type: "select".to_string(),
            default: Value::String("auto".to_string()),
            title: "Mode".to_string(),
            description: None,
            options: None,
        }]),
        ..NativePluginContributes::default()
    });
    write_manifest(&plugin_dir, &manifest);

    let registry = NativePluginRegistry::discover(&settings_path);
    assert!(registry.plugins().is_empty());
    assert_eq!(registry.diagnostics().len(), 1);
    assert!(
        registry.diagnostics()[0]
            .message
            .contains("Select plugin settings require")
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn terminal_toolbar_contributions_validate_ids_and_default_state() {
    let action = NativePluginTerminalToolbarActionDef {
        id: "demo-mode".to_string(),
        label_key: "terminal.demo.button".to_string(),
        states: vec![NativePluginTerminalToolbarStateDef {
            id: "off".to_string(),
            label_key: "terminal.demo.off".to_string(),
            overlay: false,
        }],
        default_state: "off".to_string(),
        disabled_hint_key: None,
        overlay_tab: None,
    };
    assert!(
        validate_native_plugin_contributions(&NativePluginContributes {
            terminal_toolbar: Some(vec![action.clone()]),
            ..NativePluginContributes::default()
        })
        .is_ok()
    );

    let unknown_default = NativePluginTerminalToolbarActionDef {
        default_state: "missing".to_string(),
        ..action.clone()
    };
    let error = validate_native_plugin_contributions(&NativePluginContributes {
        terminal_toolbar: Some(vec![unknown_default]),
        ..NativePluginContributes::default()
    })
    .unwrap_err();
    assert!(error.contains("is not a declared state"), "{error}");

    let error = validate_native_plugin_contributions(&NativePluginContributes {
        terminal_toolbar: Some(vec![action.clone(), action]),
        ..NativePluginContributes::default()
    })
    .unwrap_err();
    assert!(
        error.contains("Duplicate contributes.terminalToolbar id"),
        "{error}"
    );
}

#[test]
fn terminal_toolbar_overlay_states_validate_anchor_tab() {
    let state = |id: &str, overlay: bool| NativePluginTerminalToolbarStateDef {
        id: id.to_string(),
        label_key: format!("terminal.demo.{id}"),
        overlay,
    };
    let tab = || NativePluginTabDef {
        id: "demo-tab".to_string(),
        title: "Demo".to_string(),
        icon: "star".to_string(),
    };
    let action = |states: Vec<NativePluginTerminalToolbarStateDef>, overlay_tab: Option<&str>| {
        NativePluginTerminalToolbarActionDef {
            id: "demo-mode".to_string(),
            label_key: "terminal.demo.button".to_string(),
            states,
            default_state: "off".to_string(),
            disabled_hint_key: None,
            overlay_tab: overlay_tab.map(str::to_string),
        }
    };

    for (label, action, tabs, expected) in [
        (
            "a second overlay state is rejected",
            action(
                vec![
                    state("off", false),
                    state("inline", true),
                    state("overlay", true),
                ],
                Some("demo-tab"),
            ),
            Some(vec![tab()]),
            "more than one overlay state",
        ),
        (
            "an overlay state without overlayTab is rejected",
            action(vec![state("off", false), state("overlay", true)], None),
            Some(vec![tab()]),
            "requires overlayTab",
        ),
        (
            "overlayTab pointing at an undeclared tab is rejected",
            action(
                vec![state("off", false), state("overlay", true)],
                Some("other-tab"),
            ),
            Some(vec![tab()]),
            "is not a declared tab",
        ),
        (
            "overlayTab without any contributed tabs is rejected",
            action(
                vec![state("off", false), state("overlay", true)],
                Some("demo-tab"),
            ),
            None,
            "is not a declared tab",
        ),
    ] {
        let error = validate_native_plugin_contributions(&NativePluginContributes {
            tabs,
            terminal_toolbar: Some(vec![action]),
            ..NativePluginContributes::default()
        })
        .unwrap_err();
        assert!(error.contains(expected), "{label}: {error}");
    }

    assert!(
        validate_native_plugin_contributions(&NativePluginContributes {
            tabs: Some(vec![tab()]),
            terminal_toolbar: Some(vec![action(
                vec![state("off", false), state("overlay", true)],
                Some("demo-tab"),
            )]),
            ..NativePluginContributes::default()
        })
        .is_ok()
    );
}

#[test]
fn legacy_js_plugin_cannot_be_enabled_by_native_toggle() {
    let temp_dir = unique_temp_dir("plugin-legacy-enable");
    let settings_path = temp_dir.join("settings.json");
    let plugins_dir = native_plugins_dir(&settings_path);
    let plugin_dir = plugins_dir.join("legacy");
    fs::create_dir_all(&plugin_dir).unwrap();
    let mut manifest = minimal_manifest();
    manifest.main = Some("main.js".to_string());
    write_manifest(&plugin_dir, &manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(
        registry.plugins()[0].state,
        NativePluginState::UnsupportedLegacyJs
    );
    registry
        .set_plugin_enabled("com.example.demo", false)
        .unwrap();
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    assert!(
        registry
            .set_plugin_enabled("com.example.demo", true)
            .is_err()
    );
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn sensitive_wasm_waits_for_enable_approval_before_activation() {
    let temp_dir = unique_temp_dir("plugin-wasm-permission-review");
    let settings_path = temp_dir.join("settings.json");
    let plugin_dir = native_plugins_dir(&settings_path).join("wasm");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    let mut manifest = minimal_manifest();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Wasm,
        entry: "plugin.wasm".to_string(),
    });
    manifest.permissions.capabilities = vec!["terminal.content.read".to_string()];
    write_manifest(&plugin_dir, &manifest);

    let mut registry = NativePluginRegistry::discover(&settings_path);
    let plugin = &registry.plugins()[0];
    assert_eq!(plugin.state, NativePluginState::Disabled);
    assert!(native_plugin_requires_permission_review(
        &plugin.manifest,
        &plugin.runtime_plan,
        &plugin.config
    ));
    assert!(registry.wasm_activation_plans().is_empty());

    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();
    assert_eq!(registry.plugins()[0].state, NativePluginState::ReadyWasm);
    assert_eq!(registry.wasm_activation_plans().len(), 1);
    let config = load_native_plugin_config(registry.config_path());
    let approval = &config.plugins["com.example.demo"];
    assert_eq!(
        approval.approved_capabilities,
        vec!["terminal.content.read".to_string()]
    );
    assert_eq!(approval.approved_for_version.as_deref(), Some("1.0.0"));
    assert_eq!(approval.approved_runtime_kind.as_deref(), Some("wasm"));
    let _ = fs::remove_dir_all(temp_dir);
}

#[test]
fn updates_only_require_review_for_expanded_permissions_or_runtime_changes() {
    let temp_dir = unique_temp_dir("plugin-permission-update");
    let settings_path = temp_dir.join("settings.json");
    let plugin_dir = native_plugins_dir(&settings_path).join("wasm");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    fs::write(plugin_dir.join("plugin-process"), b"executable placeholder").unwrap();
    let mut manifest = minimal_manifest();
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Wasm,
        entry: "plugin.wasm".to_string(),
    });
    manifest.permissions.capabilities = vec![
        "terminal.input.send".to_string(),
        "terminal.content.read".to_string(),
    ];
    write_manifest(&plugin_dir, &manifest);
    let mut registry = NativePluginRegistry::discover(&settings_path);
    registry
        .set_plugin_enabled("com.example.demo", true)
        .unwrap();

    // A version-only update preserves the existing approval.
    manifest.version = "1.1.0".to_string();
    write_manifest(&plugin_dir, &manifest);
    let registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].state, NativePluginState::ReadyWasm);
    assert_eq!(registry.wasm_activation_plans().len(), 1);

    // Removing a capability does not require renewed approval either.
    manifest.permissions.capabilities = vec!["terminal.content.read".to_string()];
    write_manifest(&plugin_dir, &manifest);
    let registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].state, NativePluginState::ReadyWasm);
    assert_eq!(registry.wasm_activation_plans().len(), 1);

    // A newly requested capability requires another explicit enable action.
    manifest
        .permissions
        .capabilities
        .push("file.content.read".to_string());
    write_manifest(&plugin_dir, &manifest);
    let registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    assert!(registry.wasm_activation_plans().is_empty());

    // Moving to an unsandboxed process also invalidates a WASM approval.
    manifest.permissions.capabilities = vec!["terminal.content.read".to_string()];
    manifest.runtime = Some(NativePluginRuntime {
        kind: NativePluginRuntimeKind::Process,
        entry: "plugin-process".to_string(),
    });
    write_manifest(&plugin_dir, &manifest);
    let registry = NativePluginRegistry::discover(&settings_path);
    assert_eq!(registry.plugins()[0].state, NativePluginState::Disabled);
    assert!(registry.process_activation_plans().is_empty());
    let _ = fs::remove_dir_all(temp_dir);
}

fn write_manifest(plugin_dir: &Path, manifest: &NativePluginManifest) {
    let manifest_json = serde_json::to_vec_pretty(manifest).unwrap();
    fs::write(plugin_dir.join(PLUGIN_MANIFEST_FILENAME), manifest_json).unwrap();
}

fn sample_contributes() -> NativePluginContributes {
    NativePluginContributes {
        discovery_providers: Vec::new(),
        connections: None,
        backgrounds: None,
        helper: None,
        terminal_transport: None,
        file_previews: None,
        language: None,
        remote_agents: None,
        remote_desktop: None,
        tabs: Some(vec![NativePluginTabDef {
            id: "demo-tab".to_string(),
            title: "Demo".to_string(),
            icon: "Puzzle".to_string(),
        }]),
        sidebar_panels: Some(vec![NativePluginSidebarDef {
            id: "demo-sidebar".to_string(),
            title: "Demo".to_string(),
            icon: "Puzzle".to_string(),
            position: "bottom".to_string(),
        }]),
        activity_bar_items: None,
        settings: Some(vec![NativePluginSettingDef {
            id: "mode".to_string(),
            setting_type: "select".to_string(),
            default: Value::String("auto".to_string()),
            title: "Mode".to_string(),
            description: Some("Mode description".to_string()),
            options: Some(vec![NativePluginSettingOption {
                label: "Auto".to_string(),
                value: Value::String("auto".to_string()),
            }]),
        }]),
        terminal_hooks: Some(NativePluginTerminalHooksDef {
            input_interceptor: Some(true),
            output_processor: None,
            shortcuts: Some(vec![NativePluginShortcutDef {
                key: "Ctrl+Shift+D".to_string(),
                command: "demo.run".to_string(),
            }]),
        }),
        terminal_transports: Some(vec!["telnet".to_string()]),
        connection_hooks: Some(vec!["onConnect".to_string()]),
        ai_tools: Some(vec![NativePluginAiToolDef {
            name: "demo_tool".to_string(),
            description: "Demo tool".to_string(),
            parameters: Some(serde_json::json!({"type": "object"})),
            capabilities: Some(vec!["state.list".to_string()]),
            risk: Some("read".to_string()),
            target_kinds: Some(vec!["app-tab".to_string()]),
            result_schema: None,
        }]),
        api_commands: Some(vec!["demo_command".to_string()]),
        host_monitors: Some(vec![NativePluginHostMonitorDef {
            id: "workers".to_string(),
            title: "Workers".to_string(),
            description: Some("Worker process metadata".to_string()),
            commands: HashMap::from([("linux".to_string(), "printf '[{\"pid\":1}]'".to_string())]),
            output: NativePluginHostMonitorOutputDef::default(),
            timeout_seconds: 10,
            max_output_bytes: 256 * 1024,
        }]),
        terminal_toolbar: Some(vec![NativePluginTerminalToolbarActionDef {
            id: "demo-mode".to_string(),
            label_key: "terminal.demo.button".to_string(),
            states: vec![
                NativePluginTerminalToolbarStateDef {
                    id: "off".to_string(),
                    label_key: "terminal.demo.off".to_string(),
                    overlay: false,
                },
                NativePluginTerminalToolbarStateDef {
                    id: "on".to_string(),
                    label_key: "terminal.demo.on".to_string(),
                    overlay: false,
                },
            ],
            default_state: "off".to_string(),
            disabled_hint_key: Some("terminal.demo.unavailable".to_string()),
            overlay_tab: None,
        }]),
    }
}

#[test]
fn remote_agent_packages_stay_manifest_only_and_reject_invalid_payloads() {
    let build_zip = |manifest: serde_json::Value, payload: &[u8]| -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        writer.start_file("plugin.json", options).unwrap();
        writer
            .write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        writer
            .start_file("agents/oxideterm-agent-x86_64-linux-musl", options)
            .unwrap();
        writer.write_all(payload).unwrap();
        writer.finish().unwrap().into_inner()
    };

    let elf_payload = b"\x7fELF\x02\x01\x01\x00synthetic-remote-agent";
    let elf_sha256 = format!("{:x}", Sha256::digest(elf_payload));
    let id = "com.oxideterm.ide.agent";
    let valid_manifest = serde_json::json!({
        "id": id,
        "name": "OxideTerm Remote Agent",
        "version": "1.0.0",
        "engines": { "oxideterm": ">=2.5.0" },
        "contributes": {
            "remoteAgents": {
                "compatibilityVersion": 7,
                "targets": {
                    "x86_64-linux-musl": {
                        "path": "agents/oxideterm-agent-x86_64-linux-musl",
                        "sha256": elf_sha256,
                    }
                }
            }
        }
    });

    let directory = unique_temp_dir("remote-agent-package");
    let settings = directory.join("settings.json");
    let valid_zip = build_zip(valid_manifest.clone(), elf_payload);
    NativePluginRegistry::install_managed_plugin_package(&settings, id, None, &valid_zip, false)
        .unwrap();

    let registry = NativePluginRegistry::discover(&settings);
    let installed = registry
        .plugins()
        .iter()
        .find(|p| p.manifest.id == id)
        .unwrap();
    assert_eq!(installed.state, NativePluginState::ReadyManifestOnly);
    assert_eq!(
        installed.runtime_plan,
        NativePluginRuntimePlan::ManifestOnly
    );

    // Reject executable runtime kinds: remote-agent packs must never run locally.
    let mut executable_manifest = valid_manifest.clone();
    executable_manifest["runtime"] = serde_json::json!({
        "kind": "process",
        "entry": "agents/oxideterm-agent-x86_64-linux-musl"
    });
    let executable_zip = build_zip(executable_manifest, elf_payload);
    let error = NativePluginRegistry::install_managed_plugin_package(
        &settings,
        id,
        None,
        &executable_zip,
        true,
    )
    .unwrap_err();
    assert!(
        error.contains("manifest-only"),
        "expected manifest-only rejection, got: {error}"
    );

    // Reject non-ELF payloads even when their SHA-256 matches the manifest.
    let non_elf_payload = b"#!/bin/sh\necho not-an-elf\n";
    let mut non_elf_manifest = valid_manifest.clone();
    non_elf_manifest["contributes"]["remoteAgents"]["targets"]["x86_64-linux-musl"]["sha256"] =
        serde_json::json!(format!("{:x}", Sha256::digest(non_elf_payload)));
    let non_elf_zip = build_zip(non_elf_manifest, non_elf_payload);
    let error = NativePluginRegistry::install_managed_plugin_package(
        &settings,
        id,
        None,
        &non_elf_zip,
        true,
    )
    .unwrap_err();
    assert!(
        error.contains("Linux ELF"),
        "expected ELF validation rejection, got: {error}"
    );

    // Reject checksum mismatches.
    let tampered_zip = build_zip(valid_manifest, b"\x7fELF\x02\x01\x01\x00tampered");
    let error = NativePluginRegistry::install_managed_plugin_package(
        &settings,
        id,
        None,
        &tampered_zip,
        true,
    )
    .unwrap_err();
    assert!(
        error.contains("checksum verification"),
        "expected checksum mismatch rejection, got: {error}"
    );

    let _ = fs::remove_dir_all(&directory);
}

pub(super) fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("oxideterm-{label}-{nanos}"))
}
