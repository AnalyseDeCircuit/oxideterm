// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn plugin_license_documents_stay_within_the_installed_package() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("installed plugin");
    std::fs::create_dir(&root).unwrap();
    let license = root.join("LICENSE.txt");
    std::fs::write(&license, "Packaged license").unwrap();
    let resolved = native_plugin_package_document_url(&root, &["LICENSE", "LICENSE.txt"]).unwrap();
    // Windows canonicalizes to verbatim paths while `to_file_path` drops the
    // prefix, so compare both sides through the same canonical form.
    assert_eq!(
        url::Url::parse(&resolved)
            .unwrap()
            .to_file_path()
            .unwrap()
            .canonicalize()
            .unwrap(),
        license.canonicalize().unwrap()
    );
    assert_eq!(native_plugin_package_document_url(&root, &["NOTICE"]), None);
    #[cfg(unix)]
    {
        let external = directory.path().join("outside-license");
        std::fs::write(&external, "External file").unwrap();
        std::os::unix::fs::symlink(external, root.join("LICENSE")).unwrap();
        assert_eq!(
            native_plugin_package_document_url(&root, &["LICENSE"]),
            None
        );
    }
    for invalid in [
        "file:///etc/passwd",
        "http://example.com/LICENSE",
        "https://user:secret@example.com/LICENSE",
    ] {
        assert_eq!(native_plugin_safe_https_url(invalid), None);
    }
}

#[test]
fn plugin_pagination_keeps_order_and_clamps_after_removal() {
    let plugins = (0..23).collect::<Vec<_>>();
    let mut pagination = PluginPagination {
        page: 2,
        ..Default::default()
    };
    assert_eq!(&plugins[pagination.range(plugins.len())], &[20, 21, 22]);

    pagination.set_page_size(20);
    assert_eq!(&plugins[pagination.range(plugins.len())], &[20, 21, 22]);
    pagination.set_page_size(10);
    assert_eq!(&plugins[pagination.range(plugins.len())], &[20, 21, 22]);

    let remaining = &plugins[..12];
    assert_eq!(&remaining[pagination.range(remaining.len())], &[10, 11]);
    pagination.set_page_size(7);
    assert_eq!(
        &plugins[pagination.range(plugins.len())],
        &[7, 8, 9, 10, 11, 12, 13]
    );
    pagination.set_page_size(usize::MAX);
    assert_eq!(
        &plugins[pagination.range(plugins.len())],
        plugins.as_slice()
    );
    pagination.set_page_size(10);
    assert_eq!(pagination.range(0), 0..0);
    assert_eq!(
        &plugins[pagination.range(plugins.len())],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
}

#[test]
fn plugin_page_jump_uses_filtered_count_and_current_page_size() {
    let mut pagination = PluginPagination::default();
    pagination.range(135);
    for (input, expected) in [
        ("1", Some(0)),
        (" 8 ", Some(7)),
        ("14", Some(13)),
        ("15", None),
        ("0", None),
        ("-1", None),
        ("2.5", None),
        ("", None),
        ("no", None),
    ] {
        assert_eq!(pagination.jump_target(input), expected, "{input:?}");
    }
    pagination.set_page_size(50);
    assert_eq!(pagination.jump_target("3"), Some(2));
    assert_eq!(pagination.jump_target("4"), None);
    pagination.range(12);
    assert_eq!(pagination.jump_target("1"), Some(0));
    assert_eq!(pagination.jump_target("2"), None);
}

fn registry_entry_with_capabilities(
    capabilities_summary: Option<Vec<String>>,
) -> plugin_host::NativePluginRegistryEntry {
    plugin_host::NativePluginRegistryEntry {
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
        capabilities_summary,
        homepage: None,
        updated_at: None,
        listed_at: None,
        latest_release_at: None,
        packages: Vec::new(),
        engines: None,
        releases: Vec::new(),
        history: None,
    }
}

#[test]
fn dynamic_plugin_tags_filter_installed_ids_without_a_category_allowlist() {
    assert_eq!(
        native_plugin_filter_tags(
            ["remote-desktop", "remote-connections", "host-tools"].into_iter()
        ),
        ["host-tools", "remote-connections"]
    );
    assert!(native_plugin_tag_matches(
        &["remote-desktop".into()],
        Some("remote-connections")
    ));
    let registry = plugin_host::NativePluginRegistry::default();
    let mut first = registry_entry_with_capabilities(None);
    first.id = "com.example.first".into();
    first.tags = Some(vec![" Future-Tag ".into(), "preview".into(), "".into()]);
    let mut second = first.clone();
    second.id = "com.example.second".into();
    second.tags = Some(vec!["preview".into(), "PREVIEW".into()]);
    let entries = [first, second];
    let tags = native_plugin_tag_index(&entries);
    assert_eq!(
        native_plugin_filter_tags(
            entries
                .iter()
                .flat_map(|entry| entry.tags.as_ref().unwrap())
                .map(String::as_str)
        ),
        ["future-tag", "preview"]
    );
    for (selected, expected) in [
        (Some("future-tag"), vec!["com.example.first"]),
        (
            Some("preview"),
            vec!["com.example.first", "com.example.second"],
        ),
        (
            None,
            vec![
                "com.example.first",
                "com.example.local",
                "com.example.second",
            ],
        ),
    ] {
        let actual = [
            "com.example.first",
            "com.example.local",
            "com.example.second",
        ]
        .into_iter()
        .filter(|id| {
            native_plugin_tag_matches(
                tags.get(id)
                    .copied()
                    .unwrap_or_else(|| registry.catalog_tags(id)),
                selected,
            )
        })
        .collect::<Vec<_>>();
        assert_eq!(actual, expected, "{selected:?}");
    }
}

#[test]
fn marketplace_sorting_uses_release_and_listing_dates_before_pagination() {
    let entries = [
        (
            "c",
            "Beta",
            Some("2026-10-02T08:00:00Z"),
            Some("2026-10-02T00:00:00Z"),
        ),
        ("d", "Gamma", None, None),
        (
            "b",
            "beta",
            Some("2026-10-02T10:00:00+02:00"),
            Some("2026-08-01T00:00:00Z"),
        ),
        ("e", "Delta", Some("invalid"), Some("2026-09-30T00:00:00Z")),
        (
            "a",
            "Alpha",
            Some("2026-10-01T12:00:00Z"),
            Some("2026-09-01T00:00:00Z"),
        ),
    ]
    .map(|(id, name, released, listed)| {
        let mut entry = registry_entry_with_capabilities(None);
        entry.id = id.into();
        entry.name = name.into();
        entry.latest_release_at = released.map(str::to_string);
        entry.listed_at = listed.map(str::to_string);
        entry.updated_at = Some("2029-01-01T00:00:00Z".into());
        entry
    });
    for (sort, expected) in [
        (
            oxideterm_settings::PluginMarketplaceSort::Name,
            ["a", "b", "c", "e", "d"],
        ),
        (
            oxideterm_settings::PluginMarketplaceSort::RecentUpdates,
            ["b", "c", "a", "e", "d"],
        ),
        (
            oxideterm_settings::PluginMarketplaceSort::NewestListings,
            ["c", "e", "a", "b", "d"],
        ),
    ] {
        let mut sorted = entries.iter().collect::<Vec<_>>();
        sort_plugin_marketplace_entries(&mut sorted, sort);
        assert_eq!(
            sorted
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let mut pagination = PluginPagination::default();
        pagination.set_page_size(2);
        assert_eq!(
            sorted[pagination.range(sorted.len())]
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            expected[..2]
        );
    }
}

#[test]
fn marketplace_filters_combine_search_tag_and_installed_version() {
    let entries = [
        ("older", "language", Some("1.1.0")),
        ("current", "language", Some("1.2.0")),
        ("newer", "language", Some("2.0.0")),
        ("uninstalled", "language", None),
        ("tool", "terminal", Some("1.1.0")),
        ("pdf", "preview", None),
    ]
    .map(|(id, tag, installed)| {
        let mut entry = registry_entry_with_capabilities(None);
        entry.id = id.into();
        entry.tags = Some(vec![tag.into()]);
        (entry, installed)
    });
    for (query, tag, updates_only, expected) in [
        ("", None, true, vec!["older", "tool"]),
        ("", Some("language"), true, vec!["older"]),
        ("", Some("preview"), false, vec!["pdf"]),
        ("", Some("preview"), true, vec![]),
        ("tool", Some("language"), true, vec![]),
        ("uninstalled", Some("language"), false, vec!["uninstalled"]),
        (
            "language",
            None,
            false,
            vec!["older", "current", "newer", "uninstalled"],
        ),
    ] {
        let actual = entries
            .iter()
            .filter(|(entry, installed)| {
                native_plugin_marketplace_entry_visible(entry, query, tag, updates_only, *installed)
            })
            .map(|(entry, _)| entry.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            actual, expected,
            "query={query}, tag={tag:?}, updates_only={updates_only}"
        );
    }
}

#[test]
fn install_request_debug_redacts_package_url() {
    let pending = NativePluginInstallRequest {
        expected_id: Some("com.example.demo".to_string()),
        preparation: None,
        release: None,
        overwrite: false,
        download_url: Zeroizing::new(
            "https://token@example.invalid/demo.zip?auth=secret".to_string(),
        ),
        checksum: Some("sha256:abc".to_string()),
    };

    let debug = format!("{pending:?}");
    assert!(debug.contains("com.example.demo"));
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("token"));
    assert!(!debug.contains("secret"));
}

#[test]
fn dismissing_plugin_diagnostic_hides_only_the_exact_warning() {
    let warning = plugin_host::NativePluginDiagnostic {
        plugin_dir: PathBuf::from("plugins/demo"),
        plugin_id: Some("com.example.demo".to_string()),
        message: "legacy runtime".to_string(),
    };
    let mut dismissed = HashSet::new();

    assert!(native_plugin_diagnostic_is_visible(&warning, &dismissed));
    dismissed.insert(NativePluginDiagnosticKey::from(&warning));
    assert!(!native_plugin_diagnostic_is_visible(&warning, &dismissed));

    let replacement = plugin_host::NativePluginDiagnostic {
        message: "invalid manifest".to_string(),
        ..warning
    };
    assert!(native_plugin_diagnostic_is_visible(
        &replacement,
        &dismissed
    ));
}
