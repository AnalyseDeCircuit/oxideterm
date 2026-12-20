// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl ManagerPanel {
    pub(super) fn render_native_plugin_marketplace_content(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.host.offline(cx) {
            let theme = self.frame.tokens.ui;
            return self
                .manager_style()
                .native_plugin_card_surface(has_background)
                .py(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .child(ManagerStyle::render_lucide_icon(
                    LucideIcon::WifiOff,
                    24.0,
                    rgb(theme.text_muted),
                ))
                .child(
                    div()
                        .text_size(px(self.frame.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_heading))
                        .child(self.frame.i18n.t("plugin.offline_marketplace_title")),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                        .line_height(px(18.0))
                        .text_color(rgb(theme.text_muted))
                        .child(self.frame.i18n.t("plugin.offline_marketplace_desc")),
                )
                .child(div().pt(px(4.0)).child(
                    self.manager_style().render_native_plugin_manager_button(
                        LucideIcon::Upload,
                        self.frame.i18n.t("plugin.local_import"),
                        self.plugin_entity.read(cx).manager_operation_in_flight(),
                        cx.listener(|this, _event, _window, cx| {
                            this.host.dispatch(ManagerRequest::Import, cx);
                        }),
                    ),
                ))
                .into_any_element();
        }
        let expanded = self.plugin_manager_state(cx).package_manager_expanded
            || self.plugin_manager_state(cx).pending_overwrite.is_some();
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.render_native_plugin_marketplace(has_background, cx))
            .child(self.render_native_plugin_action_button(
                if expanded {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                },
                self.frame.i18n.t("plugin.url_install_title"),
                false,
                cx.listener(|this, _event, _window, cx| {
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.package_manager_expanded = !manager.package_manager_expanded;
                    });
                    cx.notify();
                }),
            ))
            .when(expanded, |content| {
                content
                    .child(self.render_native_plugin_package_manager(has_background, cx))
                    .child(self.manager_style().render_native_plugin_url_disclaimer())
            })
            .into_any_element()
    }

    fn render_native_plugin_marketplace(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let (entries, query, tag, updates_only, load_state) = {
            let manager = self.plugin_manager_state(cx);
            (
                manager.marketplace_entries.clone(),
                manager.marketplace_search_draft.clone(),
                manager.marketplace_tag.clone(),
                manager.marketplace_updates_only,
                manager.marketplace_load_state,
            )
        };
        let query = query.trim().to_lowercase();
        let plugins = self.plugin_entity.read(cx).registry().plugins();
        let mut visible_entries = entries
            .into_iter()
            .filter(|entry| {
                let installed_version = plugins
                    .iter()
                    .find(|plugin| plugin.manifest.id == entry.id)
                    .map(|plugin| plugin.manifest.version.as_str());
                native_plugin_marketplace_entry_visible(
                    entry,
                    &query,
                    tag.as_deref(),
                    updates_only,
                    installed_version,
                )
            })
            .collect::<Vec<_>>();
        let sort = self.frame.sort;
        sort_plugin_marketplace_entries(&mut visible_entries, sort);
        let entry_count = visible_entries.len();
        let range = self
            .update_plugin_manager_state(cx, |manager| manager.pagination[1].range(entry_count));
        let requested = visible_entries[range.clone()]
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        self.plugin_entity
            .update(cx, |entity, _| entity.start_catalog_history_load(requested));

        let card = self.plugin_page().marketplace(
            self.render_native_plugin_manager_icon_input(
                LucideIcon::Search,
                SettingsInput::NativePluginMarketplaceSearch,
                self.frame.i18n.t("plugin.search_placeholder"),
                cx,
            )
            .min_w(px(200.0))
            .flex_1(),
            {
                let page = self.plugin_page();
                self.host.control(
                    ManagerControl::Sort(page.sort_label(sort), page.sort_width()),
                    cx,
                )
            },
            self.render_plugin_tag_filter(NativePluginManagerTab::Marketplace, cx),
            Some(self.render_native_plugin_marketplace_filter(
                self.frame.i18n.t("plugin.marketplace_updates_only"),
                updates_only,
                cx.listener(|this, _event, _window, cx| {
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.marketplace_updates_only = !manager.marketplace_updates_only
                    });
                    cx.notify();
                }),
            )),
        );

        if visible_entries.is_empty() {
            let (icon, message, color) = match load_state {
                NativePluginMarketplaceLoadState::NotLoaded
                | NativePluginMarketplaceLoadState::Cached
                | NativePluginMarketplaceLoadState::Loading => (
                    LucideIcon::RefreshCw,
                    self.frame.i18n.t("plugin.loading_marketplace"),
                    theme.text_muted,
                ),
                NativePluginMarketplaceLoadState::Failed => (
                    LucideIcon::ShieldAlert,
                    self.frame.i18n.t("plugin.marketplace_load_error"),
                    theme.error,
                ),
                NativePluginMarketplaceLoadState::Loaded
                    if query.is_empty() && tag.is_none() && !updates_only =>
                {
                    (
                        LucideIcon::Puzzle,
                        self.frame.i18n.t("plugin.marketplace_empty"),
                        theme.text_muted,
                    )
                }
                NativePluginMarketplaceLoadState::Loaded => (
                    LucideIcon::Search,
                    self.frame.i18n.t("plugin.no_search_results"),
                    theme.text_muted,
                ),
            };
            return self
                .plugin_page()
                .empty_marketplace(card, icon, message, color);
        }
        let top = self.render_plugin_pagination(
            NativePluginManagerTab::Marketplace,
            entry_count,
            false,
            cx,
        );
        let rows = {
            let view = self.manager_view(cx);
            visible_entries[range]
                .iter()
                .map(|entry| view.render_native_plugin_marketplace_row(entry, has_background))
                .collect::<Vec<_>>()
        };
        let footer = self.render_plugin_pagination(
            NativePluginManagerTab::Marketplace,
            entry_count,
            true,
            cx,
        );
        self.plugin_page().results(card, top, rows, footer)
    }

    pub(super) fn render_plugin_tag_filter(
        &self,
        tab: NativePluginManagerTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plugins = self.plugin_entity.read(cx);
        let manager = plugins.manager_state();
        let registry = plugins.registry();
        let (tag, tag_lists) = match tab {
            NativePluginManagerTab::Installed => (
                &manager.installed_tag,
                registry
                    .plugins()
                    .iter()
                    .map(|plugin| {
                        native_plugin_tags_for_id(
                            &plugin.manifest.id,
                            &manager.marketplace_entries,
                            registry,
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            NativePluginManagerTab::Marketplace => (
                &manager.marketplace_tag,
                manager
                    .marketplace_entries
                    .iter()
                    .map(|entry| entry.tags.as_deref().unwrap_or_default())
                    .collect(),
            ),
        };
        let tags = native_plugin_filter_tags(tag_lists.into_iter().flatten().map(String::as_str));
        let owner = cx.entity();
        self.plugin_page().tags(tags, tag, move |value, _, cx| {
            owner.update(cx, |this, cx| {
                this.update_plugin_manager_state(cx, |manager| {
                    match tab {
                        NativePluginManagerTab::Installed => manager.installed_tag = value.clone(),
                        NativePluginManagerTab::Marketplace => {
                            manager.marketplace_tag = value.clone()
                        }
                    }
                    manager.pagination[native_plugin_manager_tab_index(tab)].page = 0;
                    manager.section_list_state.splice(
                        PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                            ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                        1,
                    );
                });
                cx.notify();
            })
        })
    }

    fn render_native_plugin_marketplace_filter(
        &self,
        label: String,
        active: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.plugin_page().filter(label, active, listener)
    }
}
