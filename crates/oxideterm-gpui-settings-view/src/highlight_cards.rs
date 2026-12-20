//! Highlight cards use the same rows even when scheme editing is unavailable.
use crate::{
    SettingsSelect,
    components::{SettingsControls, SettingsWindowRequest, settings_mono_font_family},
    highlight::*,
};
use gpui::{AnyElement, App, Div, MouseButton, Window, div, prelude::*, px, rgb};
use oxideterm_gpui_ui::switch::switch;
use oxideterm_settings::{HighlightRule, HighlightRuleRenderMode, PersistedSettings};
use oxideterm_settings_model::parse_color_hex;

pub(crate) struct RuleActions {
    pub buttons: Div,
    pub open: Box<dyn Fn(&mut Window, &mut App)>,
}

impl SettingsControls<'_> {
    pub(crate) fn highlight_toggle<F: Fn(&mut PersistedSettings) + Clone + 'static>(
        &self,
        edit: F,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + use<F> {
        let dispatch = self.dispatch.clone();
        move |_, window, cx| {
            dispatch(
                SettingsWindowRequest::Edit(Box::new(edit.clone())),
                window,
                cx,
            );
            cx.stop_propagation();
        }
    }

    pub(crate) fn highlight_selection_card(
        &self,
        settings: &PersistedSettings,
        cx: &App,
    ) -> AnyElement {
        self.settings_card(
            "terminal.highlight_override.selection_matches",
            "",
            vec![self.bool_row(
                "terminal.highlight_override.selection_matches",
                "terminal.highlight_override.selection_matches_default_hint",
                settings.terminal.selection_highlighting,
                |settings, enabled| settings.terminal.selection_highlighting = enabled,
                cx,
            )],
        )
    }
    pub(crate) fn semantic_card(&self, extra: Vec<AnyElement>, cx: &App) -> AnyElement {
        let settings = self.settings;
        let active_custom_scheme = settings.terminal.active_custom_semantic_scheme();
        let semantic_scheme_label = active_custom_scheme.map_or_else(
            || terminal_semantic_scheme_label(settings.terminal.semantic_scheme, &self.i18n),
            |scheme| scheme.name.clone(),
        );
        let semantic_toggle = div()
            .flex_none()
            .child(
                switch(
                    &self.tokens,
                    "semantic-coloring",
                    String::new(),
                    settings.terminal.semantic_coloring,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.highlight_toggle(move |settings| {
                        settings.terminal.semantic_coloring = !settings.terminal.semantic_coloring;
                    }),
                ),
            )
            .into_any_element();

        let mut semantic_rows = vec![self.select_setting_row(
            "settings_view.terminal.highlight_rules.semantic_scheme",
            "settings_view.terminal.highlight_rules.semantic_scheme_hint",
            SettingsSelect::TerminalSemanticScheme,
            semantic_scheme_label,
            self.tokens.metrics.settings_select_width,
            cx,
        )];
        semantic_rows.extend(extra);
        self.settings_card_with_header(
            "settings_view.terminal.highlight_rules.semantic_coloring",
            "settings_view.terminal.highlight_rules.semantic_coloring_hint",
            None,
            Some(semantic_toggle),
            semantic_rows,
        )
    }

    pub(crate) fn rules_card(
        &self,
        header: Option<AnyElement>,
        mut rules_rows: Vec<AnyElement>,
        actions: impl Fn(usize) -> Option<RuleActions>,
        preview: Option<AnyElement>,
    ) -> AnyElement {
        let rules = self.settings.terminal.effective_highlight_rules();

        if rules.is_empty() {
            rules_rows.push(
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(28.0))
                    .text_align(gpui::TextAlign::Center)
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.terminal.highlight_rules.empty"))
                    .into_any_element(),
            );
        } else {
            let summary_rows = rules
                .iter()
                .enumerate()
                .map(|(index, rule)| self.highlight_rule_summary_row(index, rule, actions(index)))
                .collect::<Vec<_>>();
            rules_rows.push(
                div()
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgb(self.tokens.ui.border))
                    .bg(self.settings_panel_background(self.tokens.ui.bg_panel))
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex()
                    .flex_col()
                    .children(self.separated_settings_rows(summary_rows))
                    .into_any_element(),
            );
        }
        if let Some(preview) = preview {
            rules_rows.push(self.card_separator());
            rules_rows.push(preview);
        }
        self.settings_card_with_header(
            "settings_view.terminal.highlight_rules.title",
            "settings_view.terminal.highlight_rules.description",
            None,
            header,
            rules_rows,
        )
    }

    fn highlight_color_swatch(&self, hex: Option<&str>) -> Option<AnyElement> {
        let color = hex.and_then(parse_color_hex)?;
        Some(
            div()
                .w(px(10.0))
                .h(px(10.0))
                .rounded_full()
                .border_1()
                .border_color(rgb(self.tokens.ui.border))
                .bg(rgb(color))
                .into_any_element(),
        )
    }

    fn highlight_rule_summary_row(
        &self,
        index: usize,
        rule: &HighlightRule,
        actions: Option<RuleActions>,
    ) -> AnyElement {
        let (open, buttons) = actions.map(|a| (a.open, a.buttons)).unzip();
        let title = if rule.label.trim().is_empty() {
            self.i18n
                .t("settings_view.terminal.highlight_rules.untitled_rule")
        } else {
            rule.label.clone()
        };
        let mode_label = highlight_render_mode_label(rule.render_mode, &self.i18n);
        let validation_error = highlight_rule_validation_error(rule);
        let fg_swatch = self.highlight_color_swatch(rule.foreground.as_deref());
        let bg_swatch = if rule.render_mode == HighlightRuleRenderMode::Background
            && !rule.preserve_background
        {
            self.highlight_color_swatch(rule.background.as_deref())
        } else {
            None
        };

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(
                switch(
                    &self.tokens,
                    ("highlight-summary-enabled", index),
                    String::new(),
                    rule.enabled,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.highlight_toggle(move |settings| {
                        if let Some(rule) = settings
                            .terminal
                            .effective_highlight_rules_mut()
                            .get_mut(index)
                        {
                            rule.enabled = !rule.enabled;
                        }
                    }),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .when(open.is_some(), |row| row.cursor_pointer())
                    .rounded(px(self.tokens.radii.sm))
                    .px(px(6.0))
                    .py(px(4.0))
                    .when_some(open, |row, open| {
                        row.hover(|style| style.bg(rgb(self.tokens.ui.bg_hover)))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                open(w, cx);
                                cx.stop_propagation();
                            })
                    })
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .when_some(fg_swatch, |row, swatch| row.child(swatch))
                            .when_some(bg_swatch, |row, swatch| row.child(swatch))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(title),
                            )
                            .child(self.text_badge(mode_label, self.tokens.ui.text_muted))
                            .when(rule.is_regex, |row| {
                                row.child(self.text_badge(
                                    self.i18n.t("settings_view.terminal.highlight_rules.regex"),
                                    self.tokens.ui.text_muted,
                                ))
                            })
                            .when_some(validation_error, |row, _| {
                                row.child(
                                    self.text_badge(
                                        self.i18n.t(
                                            "settings_view.terminal.highlight_rules.invalid_rule",
                                        ),
                                        self.tokens.ui.warning,
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(settings_mono_font_family(self.settings))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(summarize_highlight_pattern(&rule.pattern)),
                    ),
            )
            .children(buttons)
            .into_any_element()
    }
}
