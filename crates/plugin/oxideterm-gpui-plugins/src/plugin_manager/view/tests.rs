// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    ManagerControl, ManagerFrame, ManagerHost, ManagerPanel, ManagerRequest, ManagerTooltip,
    NativePluginInstallRequest, NativePluginManagerTab, PluginWorkspaceEntity, SettingsInput,
    plugin_host,
};
use gpui::{AnyElement, App, AppContext, IntoElement, SharedString, TestAppContext, div};
use oxideterm_i18n::I18n;
use std::collections::HashSet;
use zeroize::Zeroizing;

struct TestHost;

impl ManagerHost for TestHost {
    fn dispatch(&self, _: ManagerRequest, _: &mut App) {}

    fn control(&self, _: ManagerControl, _: &mut App) -> AnyElement {
        div().into_any_element()
    }

    fn tooltip(&self, button: ManagerTooltip, _: &App) -> AnyElement {
        oxideterm_gpui_ui::button::icon_button_with_tooltip(
            &oxideterm_theme::default_tokens(),
            button.icon.path(),
            button.size,
            button.color,
            button.options,
            button.label,
            button.id,
            false,
            button.listener,
        )
    }

    fn page_draft<'a>(&self, _: SettingsInput, _: &'a App) -> Option<&'a str> {
        None
    }

    fn offline(&self, _: &App) -> bool {
        false
    }
}

#[gpui::test]
fn plugin_manager_exposes_separate_accessible_actions_for_repeated_rows(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let ids = ["com.example.first", "com.example.second"];
    for id in ids {
        let path = plugin_host::native_plugins_dir(&settings).join(id);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("plugin.json"),
            serde_json::json!({"id":id, "name":id, "version":"1.0.0"}).to_string(),
        )
        .unwrap();
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let plugins = cx.new(|cx| {
        PluginWorkspaceEntity::new(
            runtime.into(),
            plugin_host::NativePluginRegistry::discover(&settings),
            cx,
        )
    });
    let i18n = I18n::new(oxideterm_i18n::Locale::En);
    let (panel, window) = cx.add_window_view(|_, _| ManagerPanel {
        frame: ManagerFrame {
            tokens: oxideterm_theme::default_tokens(),
            i18n: i18n.clone(),
            has_background: false,
            sort: Default::default(),
            mono_font: SharedString::default(),
            transition: false,
        },
        plugin_entity: plugins.clone(),
        host: Box::new(TestHost),
    });
    window.simulate_accessibility_activation();
    let button_ids = |window: &mut gpui::VisualTestContext, label: &str| {
        window.run_until_parked();
        let json = window.update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|node| node["aria"]["role"] == "Button" && node["aria"]["label"] == label)
            .map(|node| node["accesskit_id"].as_str().unwrap().to_owned())
            .collect::<HashSet<_>>()
    };
    let details = i18n.t("plugin.show_details");
    let installed = button_ids(window, &details);
    assert_eq!(
        installed.len(),
        2,
        "both installed plugins need a details action"
    );

    // An update can be queued in both the catalog and the expanded update list.
    panel.update(window, |panel, cx| {
        panel.update_plugin_manager_state(cx, |manager| {
            manager.active_tab = NativePluginManagerTab::Marketplace;
            manager.package_manager_expanded = true;
            for id in ids {
                let entry = serde_json::from_value(serde_json::json!({
                    "id":id, "name":id, "version":"1.1.0", "downloadUrl":"https://example.invalid/plugin.zip"
                })).unwrap();
                manager.marketplace_entries.push(entry);
                manager.enqueue_install(NativePluginInstallRequest {
                    preparation: None, release: None,
                    expected_id: Some(id.into()),
                    download_url: Zeroizing::new("https://example.invalid/plugin.zip".into()),
                    checksum: None,
                    overwrite: false,
                });
            }
            manager.available_updates = manager.marketplace_entries.clone();
        });
        cx.notify();
    });
    let marketplace = button_ids(window, &details);
    assert_eq!(
        marketplace.len(),
        2,
        "both marketplace entries need a details action"
    );
    assert!(installed.is_disjoint(&marketplace));
    assert_eq!(
        button_ids(window, &i18n.t("common.actions.cancel")).len(),
        4
    );
}
