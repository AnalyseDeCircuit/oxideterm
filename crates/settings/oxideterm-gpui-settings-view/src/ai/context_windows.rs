use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    hash::{Hash, Hasher},
};

use gpui::{
    AnyElement, App, Entity, ListAlignment, ListState, MouseButton, SharedString, div, px, rgb,
    rgba, svg,
};
use oxideterm_gpui_ui::{
    button::{IconButtonOptions, icon_button},
    icons::LucideIcon,
    motion::animated_chevron,
    segmented_tab, segmented_tabs,
    switch::{SwitchOptions, switch_with},
    tooltip::tooltip_view,
    virtual_list::{
        TauriVirtualListSpec, VirtualListSignatureCache,
        sync_tauri_variable_list_state_by_signatures,
    },
};
use oxideterm_settings_model::{
    AiProviderModelPanel, ai_model_context_window_panels, ai_model_context_window_row,
    ai_provider_model_row_signature, ai_provider_views, format_ai_context_window_label,
    persisted_settings_input_value, set_ai_user_context_window,
};

use super::*;
use crate::{
    SettingsInput,
    components::{
        SettingsControls, SettingsControlsSource, SettingsWindowRequest, settings_mono_font_family,
    },
};

const ROW_HEIGHT: f32 = 44.0;
const MAX_PROVIDER_LIST_HEIGHT: f32 = 320.0;
const ROW_OVERSCAN: usize = 6;
const CONTEXT_WINDOW_INPUT_WIDTH: f32 = 96.0;
const CONTEXT_WINDOW_PRESETS: [(&str, i64); 4] = [
    ("64K", 64_000),
    ("128K", 128_000),
    ("200K", 200_000),
    ("1M", 1_000_000),
];

#[derive(Default)]
pub struct AiContextWindowState {
    pub search_query: String,
    pub customized_only: bool,
    /// Explicit per-provider expand/collapse overrides toggled by the user.
    /// Absent entries fall back to expanding the active (or sole) provider.
    provider_overrides: BTreeMap<String, bool>,
    lists: RefCell<HashMap<String, (ListState, VirtualListSignatureCache)>>,
}

impl AiContextWindowState {
    pub fn remove_provider(&mut self, provider: &str) {
        self.provider_overrides.remove(provider);
        self.lists.get_mut().remove(provider);
    }

    pub fn expand_for_search(&mut self, provider_ids: impl IntoIterator<Item = String>) {
        self.search_query.clear();
        self.customized_only = false;
        for provider_id in provider_ids {
            self.provider_overrides.insert(provider_id, true);
        }
    }

    pub fn is_provider_expanded(
        &self,
        provider_id: &str,
        is_active_provider: bool,
        panel_count: usize,
        filter_active: bool,
    ) -> bool {
        if filter_active {
            return true;
        }
        self.provider_overrides
            .get(provider_id)
            .copied()
            .unwrap_or(is_active_provider || panel_count == 1)
    }

    pub fn toggle_provider(&mut self, provider_id: &str, currently_expanded: bool) {
        self.provider_overrides
            .insert(provider_id.to_owned(), !currently_expanded);
    }

    pub fn hash_layout(&self, hasher: &mut impl Hasher) {
        self.search_query.hash(hasher);
        self.customized_only.hash(hasher);
        self.provider_overrides.hash(hasher);
    }
}

pub(crate) fn render(
    controls: &SettingsControls<'_>,
    owner: &Entity<impl AiContextOwner>,
    source: SettingsControlsSource,
    catalog_available: bool,
    cx: &App,
) -> AnyElement {
    let compaction_card = catalog_available.then(|| render_compaction_settings(controls, cx));
    let model_windows_card =
        render_model_context_windows(controls, owner, source, catalog_available, cx);
    available(
        div()
            .flex()
            .flex_col()
            .gap(px(controls.tokens.spacing.three))
            .children(compaction_card)
            .child(model_windows_card)
            .into_any_element(),
        controls.settings.ai.enabled,
    )
}

fn render_compaction_settings(controls: &SettingsControls<'_>, cx: &App) -> AnyElement {
    const THRESHOLD_PRESETS: [u8; 4] = [70, 80, 85, 90];
    let compaction = controls.settings.ai.compaction;
    let active_threshold = compaction.normalized_threshold_percent();
    let mut threshold_tabs =
        segmented_tabs(controls.tokens).w(px(controls.tokens.metrics.settings_select_width));
    if !compaction.auto_compact {
        threshold_tabs = threshold_tabs.opacity(0.45);
    }
    for preset in THRESHOLD_PRESETS {
        let dispatch = controls.dispatch.clone();
        let enabled = compaction.auto_compact;
        threshold_tabs = threshold_tabs.child(
            segmented_tab(
                controls.tokens,
                format!("{preset}%"),
                active_threshold == preset,
            )
            .min_w_0()
            .px(px(6.0))
            .when(enabled, |tab| {
                tab.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dispatch(
                        SettingsWindowRequest::Edit(Box::new(move |settings| {
                            settings.ai.compaction.auto_compact_threshold_percent = preset;
                        })),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                })
            }),
        );
    }
    controls.settings_card(
        "settings_view.ai.compaction_title",
        "settings_view.ai.compaction_hint",
        controls.separated_settings_rows(vec![
            controls.bool_row(
                "settings_view.ai.compaction_auto",
                "settings_view.ai.compaction_auto_hint",
                compaction.auto_compact,
                |settings, enabled| settings.ai.compaction.auto_compact = enabled,
                cx,
            ),
            controls.setting_row(
                "settings_view.ai.compaction_threshold",
                "settings_view.ai.compaction_threshold_hint",
                threshold_tabs.into_any_element(),
                cx,
            ),
            controls.bool_row(
                "settings_view.ai.compaction_prune_tools",
                "settings_view.ai.compaction_prune_tools_hint",
                compaction.prune_old_tool_outputs,
                |settings, enabled| settings.ai.compaction.prune_old_tool_outputs = enabled,
                cx,
            ),
        ]),
    )
}

struct VisibleProviderPanel {
    provider_index: usize,
    provider_id: String,
    provider_name: String,
    is_active_provider: bool,
    override_count: usize,
    /// `(original_model_index, model_name)` so edits always target the exact
    /// persisted slot in `settings.ai.providers[provider_index]["models"]`.
    models: Vec<(usize, String)>,
}

fn render_catalog_sync_row(controls: &SettingsControls<'_>, cx: &App) -> AnyElement {
    let settings = controls.settings;
    let offline_mode = settings.general.effective_offline_mode();
    let enabled = settings.ai.model_catalog_sync_enabled;
    if offline_mode {
        controls.setting_row(
            "settings_view.ai.ctx_catalog_sync",
            "settings_view.ai.ctx_catalog_sync_offline_hint",
            switch_with(
                controls.tokens,
                "settings-ai-model-catalog-sync",
                controls.i18n.t("settings_view.ai.ctx_catalog_sync"),
                enabled,
                SwitchOptions {
                    disabled: true,
                    ..SwitchOptions::default()
                },
            )
            .into_any_element(),
            cx,
        )
    } else {
        controls.bool_row(
            "settings_view.ai.ctx_catalog_sync",
            "settings_view.ai.ctx_catalog_sync_hint",
            enabled,
            |settings, enabled| settings.ai.model_catalog_sync_enabled = enabled,
            cx,
        )
    }
}

fn render_model_context_windows(
    controls: &SettingsControls<'_>,
    owner: &Entity<impl AiContextOwner>,
    source: SettingsControlsSource,
    catalog_available: bool,
    cx: &App,
) -> AnyElement {
    let settings = controls.settings;
    let mut card_rows = Vec::new();
    if catalog_available {
        card_rows.push(render_catalog_sync_row(controls, cx));
        card_rows.push(controls.card_separator());
    }
    let mut panels = ai_model_context_window_panels(settings, &ai_provider_views(settings));
    if panels.is_empty() {
        card_rows.push(settings_ai_model_empty_text(
            controls.tokens,
            controls
                .i18n
                .t("settings_view.ai.model_context_windows_empty"),
        ));
        return controls.settings_card(
            "settings_view.ai.model_context_windows",
            "settings_view.ai.model_context_windows_hint",
            card_rows,
        );
    }
    let active_provider_id = settings.ai.active_provider_id.as_deref();
    let active_model = settings.ai.active_model.as_deref();
    // Place the active provider first so the active model is immediately visible.
    panels.sort_by_key(|panel| active_provider_id != Some(panel.provider_id.as_str()));

    let total_overrides: usize = panels.iter().map(|panel| panel.override_count).sum();
    let (query, customized_only) = {
        let state = owner.read(cx).context_windows();
        (
            state.search_query.trim().to_ascii_lowercase(),
            state.customized_only,
        )
    };
    let filter_active = !query.is_empty() || customized_only;

    let visible_panels = panels
        .into_iter()
        .filter_map(|panel| {
            let AiProviderModelPanel {
                provider_index,
                provider_id,
                provider_name,
                models,
                ..
            } = panel;
            let is_active_provider = active_provider_id == Some(provider_id.as_str());
            let provider_overrides = settings.ai.user_context_windows.get(&provider_id);
            let provider_matches_query =
                !query.is_empty() && provider_name.to_ascii_lowercase().contains(&query);

            let mut filtered_models: Vec<(usize, String)> = models
                .into_iter()
                .enumerate()
                .filter(|(_, model)| {
                    let has_override = provider_overrides
                        .and_then(|entries| entries.get(model.as_str()))
                        .is_some();
                    if customized_only && !has_override {
                        return false;
                    }
                    if query.is_empty() || provider_matches_query {
                        return true;
                    }
                    model.to_ascii_lowercase().contains(&query)
                })
                .collect();

            if filter_active && filtered_models.is_empty() {
                return None;
            }

            // Pin the active model to the top of its provider list.
            if is_active_provider
                && let Some(active_name) = active_model
                && let Some(pos) = filtered_models
                    .iter()
                    .position(|(_, model)| model == active_name)
                && pos > 0
            {
                let active_entry = filtered_models.remove(pos);
                filtered_models.insert(0, active_entry);
            }

            let override_count = filtered_models
                .iter()
                .filter(|(_, model)| {
                    provider_overrides
                        .and_then(|entries| entries.get(model.as_str()))
                        .is_some()
                })
                .count();

            Some(VisibleProviderPanel {
                provider_index,
                provider_id,
                provider_name,
                is_active_provider,
                override_count,
                models: filtered_models,
            })
        })
        .collect::<Vec<_>>();

    card_rows.reserve(visible_panels.len() * 2 + 2);
    card_rows.push(render_filter_bar(
        controls,
        owner,
        customized_only,
        total_overrides,
        cx,
    ));
    card_rows.push(controls.card_separator());

    if visible_panels.is_empty() {
        card_rows.push(settings_ai_model_empty_text(
            controls.tokens,
            controls.i18n.t("settings_view.ai.ctx_no_matches"),
        ));
    } else {
        let panel_count = visible_panels.len();
        for (index, panel) in visible_panels.into_iter().enumerate() {
            if index > 0 {
                card_rows.push(controls.card_separator());
            }
            card_rows.push(provider(
                controls,
                owner,
                source.clone(),
                panel,
                panel_count,
                filter_active,
                cx,
            ));
        }
    }

    controls.settings_card(
        "settings_view.ai.model_context_windows",
        "settings_view.ai.model_context_windows_hint",
        card_rows,
    )
}

fn render_filter_bar(
    controls: &SettingsControls<'_>,
    owner: &Entity<impl AiContextOwner>,
    customized_only: bool,
    total_overrides: usize,
    cx: &App,
) -> AnyElement {
    let customized_label = if total_overrides > 0 {
        format!(
            "{} ({total_overrides})",
            controls.i18n.t("settings_view.ai.ctx_filter_customized")
        )
    } else {
        controls.i18n.t("settings_view.ai.ctx_filter_customized")
    };
    let scope_tabs = segmented_tabs(controls.tokens)
        .child(
            segmented_tab(
                controls.tokens,
                controls.i18n.t("settings_view.ai.ctx_filter_all"),
                !customized_only,
            )
            .px(px(10.0))
            .on_mouse_down(MouseButton::Left, {
                let owner = owner.downgrade();
                move |_, _, cx| {
                    let _ = owner.update(cx, |state, cx| {
                        if state.context_windows().customized_only {
                            state.context_windows_mut().customized_only = false;
                            cx.notify();
                        }
                    });
                    cx.stop_propagation();
                }
            }),
        )
        .child(
            segmented_tab(controls.tokens, customized_label, customized_only)
                .px(px(10.0))
                .on_mouse_down(MouseButton::Left, {
                    let owner = owner.downgrade();
                    move |_, _, cx| {
                        let _ = owner.update(cx, |state, cx| {
                            if !state.context_windows().customized_only {
                                state.context_windows_mut().customized_only = true;
                                cx.notify();
                            }
                        });
                        cx.stop_propagation();
                    }
                }),
        );

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.0))
        .child(div().min_w_0().flex_1().flex_basis(px(220.0)).child(
            controls.settings_text_input_control_fill(
                SettingsInput::AiContextWindowSearch,
                "",
                controls.i18n.t("settings_view.ai.ctx_search_placeholder"),
                cx,
            ),
        ))
        .child(div().flex_none().child(scope_tabs))
        .into_any_element()
}

fn chevron(
    tokens: &ThemeTokens,
    id: impl Into<gpui::ElementId>,
    expanded: bool,
    size: f32,
) -> AnyElement {
    animated_chevron(
        tokens,
        id,
        svg()
            .path(LucideIcon::ChevronRight.path())
            .size(px(size))
            .text_color(rgb(tokens.ui.text_muted)),
        expanded,
    )
}

fn provider(
    controls: &SettingsControls<'_>,
    owner: &Entity<impl AiContextOwner>,
    source: SettingsControlsSource,
    data: VisibleProviderPanel,
    panel_count: usize,
    filter_active: bool,
    cx: &App,
) -> AnyElement {
    let VisibleProviderPanel {
        provider_id,
        provider_name,
        provider_index,
        is_active_provider,
        override_count,
        models,
    } = data;
    let model_count = models.len();
    let state = owner.read(cx).context_windows();
    let expanded =
        state.is_provider_expanded(&provider_id, is_active_provider, panel_count, filter_active);
    let summary = controls
        .i18n
        .t("settings_view.ai.ctx_provider_summary")
        .replace("{{count}}", &model_count.to_string())
        .replace("{{overrides}}", &override_count.to_string());
    let header_chevron = (!filter_active).then(|| {
        chevron(
            controls.tokens,
            (
                SharedString::from(format!("ai-context-provider-chevron-{provider_id}")),
                expanded as usize,
            ),
            expanded,
            14.0,
        )
    });
    let mut header = settings_ai_model_provider_header(
        controls.tokens,
        provider_name,
        summary,
        header_chevron,
        expanded,
    );
    if !filter_active {
        let owner = owner.downgrade();
        let provider_id = provider_id.clone();
        header = header.on_mouse_down(MouseButton::Left, move |_, _, cx| {
            let _ = owner.update(cx, |state, cx| {
                state
                    .context_windows_mut()
                    .toggle_provider(&provider_id, expanded);
                cx.notify();
            });
            cx.stop_propagation();
        });
    }

    let active_model_name = is_active_provider
        .then(|| controls.settings.ai.active_model.clone())
        .flatten();
    let rows = expanded.then(|| {
        let spec = TauriVirtualListSpec::new(px(ROW_HEIGHT), ROW_OVERSCAN);
        let overrides = controls.settings.ai.user_context_windows.get(&provider_id);
        let signatures = models
            .iter()
            .enumerate()
            .map(|(display_index, (_, model))| {
                let mut signature = ai_provider_model_row_signature(
                    &provider_id,
                    model,
                    overrides.and_then(|entries| entries.get(model)),
                );
                if active_model_name.as_deref() == Some(model.as_str()) {
                    signature ^= 0x9e37_79b9_7f4a_7c15;
                }
                if display_index == 0 {
                    signature ^= 0x517c_c1b7_2722_0a95;
                }
                signature
            })
            .collect::<Vec<_>>();
        let list = {
            let mut lists = state.lists.borrow_mut();
            let (list, cache) = lists.entry(provider_id.clone()).or_insert_with(|| {
                (
                    ListState::new(0, ListAlignment::Top, spec.overdraw()).measure_all(),
                    VirtualListSignatureCache::default(),
                )
            });
            sync_tauri_variable_list_state_by_signatures(
                list,
                cache,
                &format!("ai-context-models:{provider_id}"),
                &signatures,
                spec,
            );
            list.clone()
        };
        let list_height = (models.len() as f32 * ROW_HEIGHT).min(MAX_PROVIDER_LIST_HEIGHT);
        nested_ai_list(
            ("ai-context-model-scrollbar", provider_index),
            list_height,
            list,
            spec,
            move |display_index, _, cx| {
                let Some((controls, (model_index, model))) =
                    source(cx).zip(models.get(display_index))
                else {
                    return div().into_any_element();
                };
                let is_active_model = active_model_name.as_deref() == Some(model.as_str());
                model_row(
                    &controls,
                    provider_index,
                    &provider_id,
                    *model_index,
                    model,
                    is_active_model,
                    display_index == 0,
                    cx,
                )
            },
        )
        .into_any_element()
    });
    settings_ai_model_provider_section(header, rows)
}

#[allow(clippy::too_many_arguments)]
fn model_row(
    controls: &SettingsControls<'_>,
    provider_index: usize,
    provider_id: &str,
    model_index: usize,
    model: &str,
    is_active_model: bool,
    is_first: bool,
    cx: &App,
) -> AnyElement {
    let settings = controls.settings;
    let tokens = controls.tokens;
    let mono_font = settings_mono_font_family(settings);
    let input = SettingsInput::AiModelContextWindow(provider_index, model_index);
    let row = ai_model_context_window_row(settings, provider_id, model);

    let active_badge = is_active_model.then(|| {
        settings_ai_context_source_badge(
            tokens,
            controls.i18n.t("settings_view.ai.ctx_current_model"),
            rgb(tokens.ui.accent),
            rgba((tokens.ui.accent << 8) | 0x24),
        )
    });

    let presets = CONTEXT_WINDOW_PRESETS
        .into_iter()
        .map(|(label, preset_tokens)| {
            let selected = row.override_value == Some(preset_tokens);
            let dispatch = controls.dispatch.clone();
            let provider_id = provider_id.to_owned();
            let model = model.to_owned();
            div()
                .h(px(22.0))
                .px(px(6.0))
                .rounded(px(tokens.radii.sm))
                .border_1()
                .border_color(if selected {
                    rgba((tokens.ui.accent << 8) | 0x66)
                } else {
                    rgba((tokens.ui.border << 8) | 0x4d)
                })
                .bg(if selected {
                    rgba((tokens.ui.accent << 8) | 0x1f)
                } else {
                    rgba(0x00000000)
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(10.0))
                .font_family(mono_font.clone())
                .font_weight(if selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(rgb(if selected {
                    tokens.ui.accent
                } else {
                    tokens.ui.text_muted
                }))
                .hover(|style| {
                    style
                        .bg(rgba((tokens.ui.bg_hover << 8) | 0x99))
                        .text_color(rgb(tokens.ui.text))
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    // Blur any in-progress text draft for this row before writing
                    // the preset so stale draft text cannot overwrite the selection.
                    dispatch(SettingsWindowRequest::DismissInput(input), window, cx);
                    let provider_id = provider_id.clone();
                    let model = model.clone();
                    dispatch(
                        SettingsWindowRequest::Edit(Box::new(move |settings| {
                            set_ai_user_context_window(
                                settings,
                                &provider_id,
                                &model,
                                Some(preset_tokens),
                            );
                        })),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                })
                .child(label)
                .into_any_element()
        })
        .collect();

    let placeholder = controls
        .i18n
        .t("settings_view.ai.ctx_auto_placeholder")
        .replace(
            "{{size}}",
            &format_ai_context_window_label(row.effective_value),
        );

    let reset = row.has_override.then(|| {
        let tooltip_label = controls.i18n.t("settings_view.ai.ctx_reset");
        let tooltip_tokens = *tokens;
        let dispatch = controls.dispatch.clone();
        let provider_id = provider_id.to_owned();
        let model = model.to_owned();
        icon_button(
            tokens,
            svg()
                .path(LucideIcon::RotateCcw.path())
                .size(px(13.0))
                .text_color(rgb(tokens.ui.text_muted))
                .into_any_element(),
            IconButtonOptions {
                idle_opacity: 0.75,
                ..IconButtonOptions::compact(26.0)
            },
        )
        .id(SharedString::from(format!(
            "ai-context-reset-{provider_index}-{model_index}"
        )))
        .tooltip(move |_window, cx| tooltip_view(tooltip_tokens, tooltip_label.clone(), None, cx))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            dispatch(SettingsWindowRequest::DismissInput(input), window, cx);
            let provider_id = provider_id.clone();
            let model = model.clone();
            dispatch(
                SettingsWindowRequest::Edit(Box::new(move |settings| {
                    set_ai_user_context_window(settings, &provider_id, &model, None);
                })),
                window,
                cx,
            );
            cx.stop_propagation();
        })
        .into_any_element()
    });

    settings_ai_context_window_row(
        tokens,
        ROW_HEIGHT,
        mono_font,
        model.to_owned(),
        active_badge,
        settings_ai_context_source_badge_for_source(
            tokens,
            controls.i18n.t(row.source.i18n_key()),
            row.source,
        ),
        presets,
        controls.settings_text_input_control(
            input,
            persisted_settings_input_value(settings, input).unwrap_or_default(),
            placeholder,
            CONTEXT_WINDOW_INPUT_WIDTH,
            cx,
        ),
        reset,
        row.has_override,
        is_active_model,
        is_first,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, ScrollDelta, ScrollEvent, Window, point, size};
    use oxideterm_gpui_ui::virtual_list::tauri_virtual_list;

    #[gpui::test]
    fn model_rows_consume_wheel_before_the_settings_page(cx: &mut gpui::TestAppContext) {
        struct Page(ListState, ListState, Option<ListState>);
        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let models = self.1.clone();
                let providers = self.2.clone();
                let spec = TauriVirtualListSpec::new(px(ROW_HEIGHT), ROW_OVERSCAN);
                tauri_virtual_list(self.0.clone(), spec, move |index, _, _| {
                    if index != 0 {
                        return div().h(px(300.)).into_any_element();
                    }
                    let models = models.clone();
                    let model_list = move || {
                        nested_ai_list("models", 88., models.clone(), spec, |_, _, _| {
                            div().w_full().h(px(ROW_HEIGHT))
                        })
                    };
                    let Some(cards) = &providers else {
                        return model_list().into_any_element();
                    };
                    nested_ai_list("providers", 112., cards.clone(), spec, move |ix, _, _| {
                        if ix == 0 {
                            model_list()
                        } else {
                            div().h(px(44.))
                        }
                    })
                    .into_any_element()
                })
            }
        }

        for with_cards in [false, true] {
            let list = |count| ListState::new(count, ListAlignment::Top, px(0.)).measure_all();
            let page = list(2);
            let models = list(3);
            let providers = with_cards.then(|| list(2));
            let (_, cx) =
                cx.add_window_view(|_, _| Page(page.clone(), models.clone(), providers.clone()));
            cx.simulate_resize(size(px(400.), px(200.)));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let mut wheel = |delta, inner, middle, outer| {
                cx.simulate_event(ScrollEvent {
                    position: point(px(40.), px(30.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                    ..Default::default()
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));
                assert_eq!(models.scroll_px_offset_for_scrollbar().y, px(inner));
                if let Some(cards) = &providers {
                    assert_eq!(cards.scroll_px_offset_for_scrollbar().y, px(middle));
                }
                assert_eq!(page.scroll_px_offset_for_scrollbar().y, px(outer));
            };
            // A tick reaching an edge still belongs to the list that moved.
            wheel(-60., -44., 0., 0.);
            if with_cards {
                wheel(-20., -44., -20., 0.);
            }
            wheel(-20., -44., -20., -20.);
            wheel(12., -32., -20., -20.);
        }
    }
}
