//! Shared order, spacing and controls; each host supplies its gallery and supported edits.
use super::*;
use gpui::relative;
use oxideterm_settings::{
    BackgroundScope, MAX_TERMINAL_BACKGROUND_OPACITY, MIN_TERMINAL_BACKGROUND_OPACITY,
};
const SETTINGS_PERCENT_SCALE: f64 = 100.0;
pub(crate) const APPEARANCE_BACKGROUND_SCOPE_SWITCHER_ID: &str =
    "appearance-background-scope-switcher";

const BACKGROUND_SCOPE_OPTIONS: [(BackgroundScope, &str); 2] = [
    (
        BackgroundScope::Content,
        "settings_view.terminal.bg_scope_content",
    ),
    (
        BackgroundScope::Window,
        "settings_view.terminal.bg_scope_window",
    ),
];

fn background_scope_index(scope: BackgroundScope) -> usize {
    BACKGROUND_SCOPE_OPTIONS
        .iter()
        .position(|(option, _)| *option == scope)
        .unwrap_or(0)
}

pub(crate) struct BackgroundControls {
    pub preview: Option<AnyElement>,
    pub gallery: AnyElement,
    pub error: Option<AnyElement>,
    pub has_background: bool,
    pub has_image: bool,
    pub image_controls: Vec<AnyElement>,
    pub scope: Option<AnyElement>,
    pub tabs: Option<AnyElement>,
}

impl CoreAppearancePage<'_> {
    pub(crate) fn background_rows(
        &self,
        settings: &PersistedSettings,
        controls: BackgroundControls,
        toggle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Vec<AnyElement> {
        let BackgroundControls {
            preview,
            gallery,
            error,
            has_background,
            has_image,
            image_controls,
            scope,
            tabs,
        } = controls;
        let terminal = &settings.terminal;
        let mut rows = Vec::new();
        if self.desktop {
            rows.push(self.appearance_scheme_control("background-scheme", false, cx));
        }
        if let Some(preview) = preview {
            rows.push(preview);
        }
        if has_background {
            let enabled = terminal.background_enabled;
            rows.push(
                self.appearance_row(
                    "settings_view.terminal.bg_enabled",
                    "",
                    switch(&self.tokens, "background-enabled", String::new(), enabled)
                        .on_mouse_down(MouseButton::Left, toggle)
                        .into_any_element(),
                ),
            );
        }
        rows.push(gallery);
        rows.extend(error);
        // High-frequency visual controls stay directly visible beneath the
        // gallery; low-frequency fit/alignment/decode limits tuck into a
        // collapsed subsection below.
        if has_background {
            let mut primary_rows = Vec::new();
            if has_image {
                primary_rows.push(self.appearance_row(
                    "settings_view.terminal.bg_opacity",
                    "",
                    self.appearance_slider_value_control(
                        SettingsSlider::AppearanceBackgroundOpacity,
                        SelectAnchorId::SettingsAppearanceBackgroundOpacitySlider,
                        (MIN_TERMINAL_BACKGROUND_OPACITY * SETTINGS_PERCENT_SCALE) as f32,
                        (MAX_TERMINAL_BACKGROUND_OPACITY * SETTINGS_PERCENT_SCALE) as f32,
                        (terminal.background_opacity * SETTINGS_PERCENT_SCALE).round() as f32,
                        "%",
                        cx,
                    ),
                ));
            }
            primary_rows.extend(image_controls);
            if let Some(scope) = scope {
                primary_rows.push(self.appearance_row(
                    "settings_view.terminal.bg_scope",
                    "",
                    scope,
                ));
            }
            primary_rows.extend(tabs);
            rows.push(self.card_separator());
            rows.extend(self.separated_settings_rows(primary_rows));
        }
        rows
    }

    pub(crate) fn background_card(&self, rows: Vec<AnyElement>) -> AnyElement {
        self.appearance_card_with_icon(
            "lucide/image.svg",
            self.i18n.t("settings_view.terminal.bg_title"),
            rows,
        )
    }
    pub(crate) fn background_scope_control<
        F: Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    >(
        &self,
        selected: BackgroundScope,
        motion: &oxideterm_gpui_ui::motion::UserSegmentedControlMotionState,
        change: impl Fn(BackgroundScope, usize, usize) -> F,
    ) -> AnyElement {
        let active_index = background_scope_index(selected);
        let control_id = APPEARANCE_BACKGROUND_SCOPE_SWITCHER_ID;
        let previous_index = motion
            .previous_index_for(control_id, active_index)
            .unwrap_or(active_index);
        let transitioning = motion.is_active_for(control_id, active_index);
        let item_width = 1.0 / BACKGROUND_SCOPE_OPTIONS.len() as f32;
        let active_left = active_index as f32 * item_width;
        let previous_left = previous_index as f32 * item_width;
        let indicator = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(item_width))
            .rounded(px(self.tokens.radii.sm))
            .bg(rgba((self.tokens.ui.accent << 8) | 0x24));
        let indicator = oxideterm_gpui_ui::segmented_control::selection_indicator(
            &self.tokens,
            control_id,
            indicator,
            previous_left,
            active_left,
            transitioning,
        );
        let mut options = div()
            .relative()
            .grid()
            .grid_cols(BACKGROUND_SCOPE_OPTIONS.len() as u16)
            .child(indicator);
        for (target_index, (scope, label_key)) in
            BACKGROUND_SCOPE_OPTIONS.iter().copied().enumerate()
        {
            let active = scope == selected;
            options = options.child(
                div()
                    .relative()
                    .h(px(28.0))
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(self.tokens.radii.sm))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(if active {
                        self.tokens.ui.accent
                    } else {
                        self.tokens.ui.text_muted
                    }))
                    .cursor_pointer()
                    .hover({
                        let hover = self.tokens.ui.bg_hover;
                        move |segment| segment.bg(rgb(hover))
                    })
                    .child(self.i18n.t(label_key))
                    .on_mouse_down(MouseButton::Left, change(scope, active_index, target_index)),
            );
        }
        // The grid keeps both localized labels at equal intrinsic widths while
        // the existing shell remains unchanged around the moving selection.
        div()
            .flex()
            .items_center()
            .p(px(2.0))
            .rounded(px(self.tokens.radii.sm))
            .border_1()
            .border_color(rgb(self.tokens.ui.border))
            .bg(rgb(self.tokens.ui.bg_sunken))
            .child(options)
            .into_any_element()
    }

    pub(crate) fn background_tabs(
        &self,
        settings: &PersistedSettings,
        supports: fn(&str) -> bool,
        bind: impl Fn(Div, &'static str, &'static str) -> AnyElement,
    ) -> AnyElement {
        let mut pills = Vec::new();
        for (key, label_key, icon) in background_tab_options() {
            if !supports(key) {
                continue;
            }
            let enabled = settings
                .terminal
                .background_enabled_tabs
                .iter()
                .any(|tab| tab == key);
            pills.push(bind(
                self.background_tab_pill(
                    label_key,
                    crate::appearance::background_tab_icon(*icon),
                    enabled,
                ),
                *key,
                *label_key,
            ));
        }

        settings_background_tabs_section(
            &self.tokens,
            self.i18n.t("settings_view.terminal.bg_tabs"),
            self.i18n.t("settings_view.terminal.bg_tabs_hint"),
            pills,
        )
    }

    fn background_tab_pill(&self, label_key: &str, icon: &'static str, enabled: bool) -> Div {
        let color = if enabled {
            self.tokens.ui.accent
        } else {
            self.tokens.ui.text_muted
        };
        settings_background_tab_pill(
            &self.tokens,
            self.i18n.t(label_key),
            render_icon(
                icon,
                self.tokens.metrics.settings_background_tab_icon_size,
                rgb(color),
            ),
            enabled,
        )
    }
}
