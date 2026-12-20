use gpui::{AnyElement, App, MouseButton, div, prelude::*, px};
use oxideterm_ai::agent::{AgentOptions, DEFAULT_AGENT_CONCURRENCY, MAX_AGENT_CONCURRENCY};
use oxideterm_gpui_ui::{
    SegmentedControlOptions, segmented_control, segmented_control::sunken_segmented_item,
};
use oxideterm_settings::PersistedSettings;

use crate::{
    SettingsSelect,
    components::{SettingsControls, SettingsWindowRequest},
};

pub fn global_agent_options(settings: &PersistedSettings) -> AgentOptions {
    settings
        .ai
        .extra
        .get("subagents")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

pub fn agent_concurrency(settings: &PersistedSettings) -> usize {
    settings
        .ai
        .extra
        .get("subagentConcurrency")
        .and_then(serde_json::Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_AGENT_CONCURRENCY)
        .clamp(1, MAX_AGENT_CONCURRENCY)
}

pub fn set_agent_concurrency(settings: &mut PersistedSettings, limit: usize) {
    settings
        .ai
        .extra
        .insert("subagentConcurrency".into(), serde_json::json!(limit));
}

fn edit_options(settings: &mut PersistedSettings, edit: impl FnOnce(&mut AgentOptions)) {
    let mut options = global_agent_options(settings);
    edit(&mut options);
    settings.ai.extra.insert(
        "subagents".into(),
        serde_json::to_value(options).expect("agent options are serializable"),
    );
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn set_default_agent_model(
    settings: &mut PersistedSettings,
    model: Option<oxideterm_ai::agent::AgentModel>,
) {
    edit_options(settings, |options| options.default_model = model);
}

fn set_subagents_enabled(settings: &mut PersistedSettings, enabled: bool) {
    edit_options(settings, |options| options.enabled = enabled);
}

pub(crate) fn render(controls: &SettingsControls<'_>, model_picker: bool, cx: &App) -> AnyElement {
    let options = global_agent_options(controls.settings);
    let i18n = controls.i18n;
    let tokens = controls.tokens;

    let model_label = options
        .default_model
        .map(|model| format!("{} / {}", model.provider_id, model.model))
        .unwrap_or_else(|| i18n.t("ai.agents.inherit_model"));

    let current = agent_concurrency(controls.settings);
    let concurrency_items = (1..=MAX_AGENT_CONCURRENCY)
        .map(|limit| {
            let active = current == limit;
            let dispatch = controls.dispatch.clone();
            sunken_segmented_item(tokens, limit.to_string(), active)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if !active {
                        dispatch(
                            SettingsWindowRequest::SetAiAgentConcurrency(limit),
                            window,
                            cx,
                        );
                    }
                    cx.stop_propagation();
                })
                .into_any_element()
        })
        .collect();
    let concurrency_control = div()
        .w(px(tokens.metrics.settings_select_width))
        .flex_none()
        .child(segmented_control(
            tokens,
            "subagent-concurrency-segmented",
            SegmentedControlOptions::new(current - 1, current - 1, MAX_AGENT_CONCURRENCY).sunken(),
            concurrency_items,
        ));

    let mut card_rows = Vec::new();
    if !controls.settings.ai.tool_use.enabled {
        card_rows.push(
            controls.settings_callout(
                crate::components::SettingsCalloutTone::Warning,
                Some("lucide/alert-triangle.svg"),
                div()
                    .child(i18n.t("settings_view.ai.subagents_tools_off"))
                    .into_any_element(),
            ),
        );
    }
    let mut rows = vec![controls.bool_row(
        "ai.agents.allow",
        "settings_view.ai.subagents_scope_hint",
        options.enabled,
        set_subagents_enabled,
        cx,
    )];
    if model_picker {
        rows.push(controls.select_setting_row(
            "ai.agents.model",
            "ai.agents.model_hint",
            SettingsSelect::AiSubagentModel,
            model_label,
            tokens.metrics.settings_select_width,
            cx,
        ));
    }
    rows.push(controls.setting_row(
        "ai.agents.concurrency",
        "settings_view.ai.subagents_global_hint",
        concurrency_control.into_any_element(),
        cx,
    ));
    card_rows.extend(controls.separated_settings_rows(rows));
    super::available(
        controls.settings_card(
            "settings_view.ai.conversation_agents",
            "settings_view.ai.conversation_agents_hint",
            card_rows,
        ),
        controls.settings.ai.enabled,
    )
}
