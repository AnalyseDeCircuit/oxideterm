use crate::{
    SettingsSelect, SettingsSlider,
    components::{SettingsCalloutTone, SettingsControls, SettingsWindowRequest},
    options::set_ai_enabled,
    slider::control::render_appearance_slider,
};
use gpui::{AnyElement, App, MouseButton, div, prelude::*, px, rgb};
use oxideterm_gpui_ui::{
    button::{IconButtonOptions, icon_button_with_tooltip},
    icons::LucideIcon,
    select::SelectAnchorId,
    switch::switch,
    typography::tabular_nums_features,
};
use oxideterm_settings::{MAX_AI_FONT_SIZE, MIN_AI_FONT_SIZE};
use oxideterm_settings_model::{SettingsSectionId, ai_provider_views};

fn web_search(controls: &SettingsControls<'_>, cx: &App) -> AnyElement {
    let settings = controls.settings;
    let selected = ai_provider_views(settings).into_iter().find(|provider| {
        Some(provider.id.as_str()) == settings.ai.web_search.provider_id.as_deref()
            && oxideterm_ai::web::official_deepseek_provider(provider)
    });
    let label = selected
        .map(|provider| provider.name)
        .unwrap_or_else(|| controls.i18n.t("settings_view.ai.web_provider_none"));
    let mut rows = controls.separated_settings_rows(vec![
        controls.bool_row(
            "settings_view.ai.web_enabled",
            "",
            settings.ai.web_search.enabled,
            |settings, enabled| settings.ai.web_search.enabled = enabled,
            cx,
        ),
        controls.setting_row(
            "settings_view.ai.web_provider",
            "",
            controls.settings_select_control(
                SettingsSelect::AiWebSearchProvider,
                label,
                false,
                Some(controls.tokens.metrics.settings_select_width),
                cx,
            ),
            cx,
        ),
    ]);
    rows.push(
        controls.settings_callout(
            SettingsCalloutTone::Info,
            Some("lucide/info.svg"),
            div()
                .child(controls.i18n.t("settings_view.ai.web_billing_hint"))
                .into_any_element(),
        ),
    );
    controls.settings_card("settings_view.ai.web_title", "", rows)
}

pub(crate) fn basic_section(
    controls: &SettingsControls<'_>,
    section: SettingsSectionId,
    session_only: bool,
    cx: &App,
) -> AnyElement {
    let enabled = controls.settings.ai.enabled;
    match section {
        SettingsSectionId::AiGeneralSettings => {
            let confirmed = controls.settings.ai.enabled_confirmed;
            let dispatch = controls.dispatch.clone();
            controls.settings_card(
                "settings_view.ai.general",
                "",
                controls.separated_settings_rows(vec![
                    controls.setting_row(
                        "settings_view.ai.enable",
                        "",
                        switch(controls.tokens, "ai-enabled", String::new(), enabled)
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                let request = if !enabled && !confirmed {
                                    SettingsWindowRequest::ConfirmAiEnable
                                } else {
                                    SettingsWindowRequest::Edit(Box::new(move |settings| {
                                        set_ai_enabled(settings, !enabled)
                                    }))
                                };
                                dispatch(request, window, cx);
                            })
                            .into_any_element(),
                        cx,
                    ),
                    controls.bool_row(
                        "settings_view.ai.conversation_outline",
                        "",
                        controls.settings.ai.show_conversation_outline,
                        |settings, enabled| settings.ai.show_conversation_outline = enabled,
                        cx,
                    ),
                    {
                        let customized = controls.settings.ai.font_size.is_some();
                        let effective_size = controls
                            .settings
                            .ai
                            .effective_font_size(controls.settings.appearance.ui_font_size);
                        let reset_dispatch = controls.dispatch.clone();
                        let reset_tooltip = controls.i18n.t("settings_view.ai.font_size_reset");
                        let slider_control = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .when(customized, |row| {
                                row.child(icon_button_with_tooltip(
                                    controls.tokens,
                                    LucideIcon::RotateCcw.path(),
                                    13.0,
                                    rgb(controls.tokens.ui.text_muted),
                                    IconButtonOptions::compact(24.0),
                                    reset_tooltip,
                                    "ai-font-size-reset",
                                    true,
                                    move |_, window, cx| {
                                        reset_dispatch(
                                            SettingsWindowRequest::Edit(Box::new(|settings| {
                                                settings.ai.font_size = None;
                                            })),
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    },
                                ))
                            })
                            .child(render_appearance_slider(
                                controls.tokens,
                                SettingsSlider::AiFontSize,
                                SelectAnchorId::SettingsAiFontSizeSlider,
                                MIN_AI_FONT_SIZE as f32,
                                MAX_AI_FONT_SIZE as f32,
                                effective_size as f32,
                                controls.dispatch.clone(),
                            ))
                            .child(
                                div()
                                    .w(px(48.0))
                                    .text_align(gpui::TextAlign::Right)
                                    .font_features(tabular_nums_features())
                                    .text_size(px(controls.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(controls.tokens.ui.text_muted))
                                    .child(format!("{effective_size}px")),
                            )
                            .into_any_element();
                        controls.setting_row("settings_view.ai.font_size", "", slider_control, cx)
                    },
                ]),
            )
        }
        SettingsSectionId::AiGeneralPrivacy => controls.settings_callout(
            SettingsCalloutTone::Info,
            Some("lucide/shield.svg"),
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(controls.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(controls.tokens.ui.text_heading))
                        .child(controls.i18n.t("settings_view.ai.privacy_notice")),
                )
                .child(controls.i18n.t(if session_only {
                    "settings_view.ai.browser_privacy"
                } else {
                    "settings_view.ai.privacy_text"
                }))
                .into_any_element(),
        ),
        SettingsSectionId::AiToolsWebSearch => super::available(web_search(controls, cx), enabled),
        _ => unreachable!("not an AI general or Web section"),
    }
}
