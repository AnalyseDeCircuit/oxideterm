// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    NativePluginDataState, NativePluginUiState, native_plugin_password_event_value,
    native_plugin_ui_control_context, native_plugin_ui_control_key,
};
use gpui::{ListAlignment, ListState, px};
use std::sync::Arc;

#[gpui::test]
fn data_refresh_keeps_visible_row_and_selection_identity(cx: &mut gpui::TestAppContext) {
    let rows = Arc::new(vec![
        serde_json::json!({"id":"a"}),
        serde_json::json!({"id":"b"}),
        serde_json::json!({"id":"c"}),
    ]);
    let mut data = NativePluginDataState {
        list: ListState::new(3, ListAlignment::Top, px(100.0)),
        rows,
        focus: cx.update(|cx| cx.focus_handle()),
        source_schema: None,
        source_rows_slice: None,
    };
    data.list.scroll_to(gpui::ListOffset {
        item_ix: 1,
        offset_in_item: px(7.0),
    });
    data.update_rows(
        Arc::new(vec![
            serde_json::json!({"id":"new"}),
            serde_json::json!({"id":"a"}),
            serde_json::json!({"id":"b", "text":"updated"}),
            serde_json::json!({"id":"c"}),
        ]),
        Some("id"),
    );
    let anchor = data.list.logical_scroll_top();
    assert_eq!(
        data.rows[anchor.item_ix],
        serde_json::json!({"id":"b","text":"updated"})
    );
    assert_eq!(anchor.offset_in_item, px(7.0));
    data.update_rows(Arc::new(vec![serde_json::json!({"id":"c"})]), Some("id"));
    assert_eq!(data.list.logical_scroll_top().item_ix, 0);
    assert_eq!(data.list.item_count(), 1);

    let schema: Arc<crate::plugin_host::NativePluginDeclarativeUiSchema> = Arc::new(
        serde_json::from_value(serde_json::json!({
            "controls": [{
                "kind": "table",
                "id": "messages",
                "selectable": true,
                "rowKey": "id",
                "value": "a",
                "rows": [{"id": "a"}, {"id": "b"}]
            }]
        }))
        .unwrap(),
    );
    let control = &schema.controls[0];
    let context =
        native_plugin_ui_control_context("plugin.test", "tab", "messages", "root", control);
    let mut ui = NativePluginUiState::default();
    let tokens = oxideterm_theme::ThemeTokens::from_builtin(oxideterm_theme::DEFAULT_THEME);
    let (_, _, first_rows, _) = cx
        .update(|cx| ui.native_plugin_data_view(context.clone(), &schema, control, 1, &tokens, cx));
    let (_, _, reused_rows, _) = cx
        .update(|cx| ui.native_plugin_data_view(context.clone(), &schema, control, 2, &tokens, cx));
    assert!(Arc::ptr_eq(&first_rows, &reused_rows));

    let next_schema: Arc<crate::plugin_host::NativePluginDeclarativeUiSchema> = Arc::new(
        serde_json::from_value(serde_json::json!({
            "controls": [{
                "kind": "table",
                "id": "messages",
                "selectable": true,
                "rowKey": "id",
                "value": "a",
                "rows": [{"id": "a"}, {"id": "b"}, {"id": "c"}]
            }]
        }))
        .unwrap(),
    );
    let (_, _, updated_rows, _) = cx.update(|cx| {
        ui.native_plugin_data_view(
            context.clone(),
            &next_schema,
            &next_schema.controls[0],
            3,
            &tokens,
            cx,
        )
    });
    assert!(!Arc::ptr_eq(&reused_rows, &updated_rows));
    assert_eq!(updated_rows.len(), 3);

    let key = ui.sync_control(context.clone(), control, 4);
    ui.set_value(key, serde_json::json!("b"));
    ui.sync_control(context, control, 5);
    assert_eq!(ui.value(key), Some(serde_json::json!("b")));
    ui.remove_surface("plugin.test", "tab", "messages");
    assert_eq!(ui.value(key), None);
}

#[test]
fn plugin_schema_localizes_owned_labels_without_changing_command_identity() {
    let mut schema=serde_json::from_value(serde_json::json!({"title":"@title","translations":{"en":{"title":"Tools","run":"Run"},"zh-CN":{"title":"工具箱","run":"执行"}},"controls":[{"kind":"textWorkbench","id":"text","options":[{"label":"@run","value":{"command":"base64.encode"}}]}]})).unwrap();
    super::localize_native_plugin_schema(&mut schema, oxideterm_i18n::Locale::ZhCn);
    assert_eq!(schema.title.as_deref(), Some("工具箱"));
    let option = &schema.controls[0].options.as_ref().unwrap()[0];
    assert_eq!(option.label, "执行");
    assert_eq!(option.value["command"], "base64.encode");

    let mut nested = serde_json::from_value(serde_json::json!({
        "translations":{"en":{"run":"Run"}},
        "sections":[{"id":"actions","title":"@run","controls":[
            {"kind":"group","children":[{"kind":"table","rows":[{"@run":["@run","@missing"]}],
             "columnDefs":[{"key":"cmd","label":"@run"}]}]}
        ]}]
    }))
    .unwrap();
    super::localize_native_plugin_schema(&mut nested, oxideterm_i18n::Locale::ZhCn);
    assert_eq!(nested.sections[0].title.as_deref(), Some("Run"));
    let table = &nested.sections[0].controls[0].children[0];
    assert_eq!(
        table.rows.as_ref().unwrap()[0]["@run"],
        serde_json::json!(["Run", "@missing"])
    );
    assert_eq!(table.column_defs.as_ref().unwrap()[0].label, "Run");
}

#[test]
fn password_event_is_redacted_without_sensitive_approval() {
    let representative_secret = "plugin-secret-value";
    let payload = native_plugin_password_event_value(representative_secret, false);

    assert_eq!(payload["present"], true);
    assert_eq!(payload["redacted"], true);
    assert!(!payload.to_string().contains(representative_secret));
}

#[gpui::test]
fn batch_edit_plugin_focus_tracks_visible_actions_and_undo_restores_mixed_fields(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{AppContext, Focusable};
    let mut ui = NativePluginUiState::default();
    cx.add_empty_window().update(|window, cx| {
        let root = cx.focus_handle();
        let [first, last] = ["host", "group"].map(|id| {
            let control =
                serde_json::from_value(serde_json::json!({"kind":"text","id":id})).unwrap();
            let context = native_plugin_ui_control_context(
                "provider",
                "connectionForm",
                "a",
                "root",
                &control,
            );
            let key = ui.sync_control(context, &control, 1);
            ui.batch_field_stop(key, 1, cx);
            ui.batch_action_handle(key, 1, cx);
            key
        });
        let control =
            serde_json::from_value(serde_json::json!({"kind":"textarea","id":"notes"})).unwrap();
        let context =
            native_plugin_ui_control_context("provider", "connectionForm", "a", "root", &control);
        let key = ui.sync_control(context, &control, 1);
        let area = cx.new(|cx| {
            super::PluginTextArea::new(
                &control,
                oxideterm_theme::default_tokens(),
                &oxideterm_i18n::I18n::default(),
                cx,
            )
        });
        let editor = area.read(cx).focus_handle(cx);
        let sub = cx.subscribe(&area, |_, _: &super::TextAreaChanged, _| {});
        ui.retain_text_area(key, area, sub);
        ui.batch_field_stop(key, 1, cx);
        ui.finish_surface_render("provider", "connectionForm", "a", 1);
        let tab = |ui: &mut NativePluginUiState,
                   reverse,
                   window: &mut gpui::Window,
                   cx: &mut gpui::App| {
            let next = ui.advance_batch_focus(reverse, window, &root);
            window.focus(&next, cx);
        };
        tab(&mut ui, false, window, cx);
        assert_eq!(ui.focused_input, Some(first));
        tab(&mut ui, false, window, cx);
        assert_eq!(ui.focused_batch_action(window), Some(first));
        tab(&mut ui, false, window, cx);
        assert_eq!(ui.focused_input, Some(last));
        tab(&mut ui, false, window, cx);
        assert_eq!(ui.focused_batch_action(window), Some(last));
        tab(&mut ui, false, window, cx);
        assert!(editor.is_focused(window));
        tab(&mut ui, true, window, cx);
        let selected = ui.focused_batch_action(window).unwrap();
        assert_eq!(selected, last);
        ui.activate_batch_action(selected);
        assert_eq!(
            ui.connection_changes("a"),
            ["root/group".to_string()].into()
        );
        assert_eq!(ui.connection_values("provider", "a").0["root/group"], "");
        ui.activate_batch_action(selected);
        assert!(ui.connection_changes("a").is_empty());
        assert!(ui.focused_batch_action(window).is_none());
        tab(&mut ui, true, window, cx);
        assert!(editor.is_focused(window));
        tab(&mut ui, false, window, cx);
        assert!(root.is_focused(window) && ui.focused_input.is_none());
        ui.finish_surface_render("provider", "connectionForm", "a", 2);
        tab(&mut ui, false, window, cx);
        assert!(root.is_focused(window) && ui.focused_input.is_none());
    });
}

#[test]
fn connection_form_drafts_keep_secrets_out_of_saved_config_and_isolate_profiles() {
    let mut state = NativePluginUiState::default();
    for (surface, kind, id, value) in [
        ("first", "text", "host", "device.local"),
        ("first", "password", "token", "private-token"),
        ("second", "text", "host", "other.local"),
    ] {
        let control =
            serde_json::from_value(serde_json::json!({"kind":kind,"id":id,"value":"initial"}))
                .unwrap();
        let context = native_plugin_ui_control_context(
            "provider",
            "connectionForm",
            surface,
            "root",
            &control,
        );
        let key = state.sync_control(context.clone(), &control, 1);
        *state.text_mut(key).unwrap() = value.to_string();
        state.sync_control(context, &control, 2);
    }
    for (kind, id) in [("checkbox", "enabled"), ("textarea", "body")] {
        let control = serde_json::from_value(serde_json::json!({"kind":kind,"id":id})).unwrap();
        let context = native_plugin_ui_control_context(
            "provider",
            "connectionForm",
            "first",
            "root",
            &control,
        );
        state.sync_control(context, &control, 2);
    }
    let (values, secrets) = state.connection_values("provider", "first");
    assert_eq!(
        values,
        [
            ("root/host".into(), serde_json::json!("device.local")),
            ("root/enabled".into(), serde_json::json!(false)),
            ("root/body".into(), serde_json::json!(""))
        ]
        .into()
    );
    assert_eq!(secrets["root/token"].as_str(), "private-token");
    // A schema may reuse a password field's ID with an unchanged source value.
    // Neither a delayed choice event nor the new plain input may expose its draft.
    let control = serde_json::from_value(serde_json::json!({
        "kind":"text","id":"token","value":"initial"
    }))
    .unwrap();
    let context =
        native_plugin_ui_control_context("provider", "connectionForm", "first", "root", &control);
    let key = native_plugin_ui_control_key(&context);
    assert!(
        state
            .commit_change(key, &serde_json::json!("stale"))
            .is_none()
    );
    assert_eq!(state.text(key), Some("private-token"));
    state.sync_control(context, &control, 3);
    assert_eq!(state.text(key), Some("initial"));
    state.remove_surface("provider", "connectionForm", "first");
    assert_eq!(
        state.connection_values("provider", "first"),
        (Default::default(), Default::default())
    );
    assert_eq!(
        state.connection_values("provider", "second").0,
        [("root/host".into(), serde_json::json!("other.local"))].into()
    );
}

#[test]
fn interactive_split_menu_chart_and_localization_respect_bounds_and_cleanup() {
    use super::{
        PluginOpenMenu, PluginSplitDrag, interactive::chart_bounds, localize_native_plugin_schema,
    };

    let mut schema: crate::plugin_host::NativePluginDeclarativeUiSchema =
        serde_json::from_value(serde_json::json!({
            "translations": {
                "zh-CN": {
                    "refresh": "刷新",
                    "cpu": "处理器",
                    "pct": "%"
                }
            },
            "controls": [
                {
                    "kind": "split",
                    "id": "main",
                    "resizable": true,
                    "minSize": 160,
                    "maxSize": 400,
                    "sidebarWidth": 240
                },
                {
                    "kind": "menuButton",
                    "id": "ops",
                    "menuItems": [{ "id": "r", "label": "@refresh" }]
                },
                {
                    "kind": "chart",
                    "id": "m",
                    "unit": "@pct",
                    "series": [{ "label": "@cpu", "values": [10.0, 42.5] }]
                }
            ]
        }))
        .unwrap();
    localize_native_plugin_schema(&mut schema, oxideterm_i18n::Locale::ZhCn);
    assert_eq!(
        schema.controls[1].menu_items.as_ref().unwrap()[0].label,
        "刷新"
    );
    assert_eq!(
        schema.controls[2].series.as_ref().unwrap()[0].label,
        "处理器"
    );
    assert_eq!(schema.controls[2].unit.as_deref(), Some("%"));

    let mut ui = NativePluginUiState::default();
    let split_ctx =
        native_plugin_ui_control_context("plugin.demo", "tab", "dash", "root", &schema.controls[0]);
    let split_key = ui.sync_control(split_ctx.clone(), &schema.controls[0], 1);
    assert_eq!(ui.split_size(split_key, 240.0, 160.0, 400.0), 240.0);
    ui.begin_split_drag(PluginSplitDrag {
        control_key: split_key,
        context: Some(split_ctx.clone()),
        vertical: false,
        start_pos: 240.0,
        start_size: 240.0,
        min_size: 160.0,
        max_size: 400.0,
    });
    assert_eq!(
        ui.update_split_drag(gpui::point(px(900.0), px(0.0))),
        Some(400.0)
    );
    assert_eq!(ui.finish_split_drag().map(|(_, s)| s), Some(400.0));
    ui.reset_split_size(split_key);
    assert_eq!(ui.split_size(split_key, 240.0, 160.0, 400.0), 240.0);

    let menu_ctx =
        native_plugin_ui_control_context("plugin.demo", "tab", "dash", "root", &schema.controls[1]);
    let menu_key = ui.sync_control(menu_ctx.clone(), &schema.controls[1], 1);
    ui.open_menu_overlay(PluginOpenMenu {
        control_key: menu_key,
        context: menu_ctx,
        event_name: "menuAction",
        row_key: None,
        position: gpui::point(px(10.0), px(20.0)),
        items: schema.controls[1].menu_items.clone().unwrap(),
    });
    assert!(ui.open_menu.is_some());
    // Stale generation drops both split size and open menu for removed controls.
    ui.finish_surface_render("plugin.demo", "tab", "dash", 2);
    assert!(ui.open_menu.is_none());

    let flat = [crate::plugin_host::NativePluginDeclarativeUiChartSeries {
        label: "flat".into(),
        tone: None,
        values: vec![5.0, 5.0],
    }];
    assert_eq!(chart_bounds(&flat), (0.0, 6.0));
    assert_eq!(
        chart_bounds(schema.controls[2].series.as_deref().unwrap()),
        (10.0, 42.5)
    );
}
