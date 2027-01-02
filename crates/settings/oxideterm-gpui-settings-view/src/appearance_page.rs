use crate::{components::SettingsControls, surface::nav::render_icon, *};
use gpui::{
    AnyElement, App, ClickEvent, Div, MouseButton, MouseDownEvent, Window, div, prelude::*, px,
    rgb, rgba,
};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
        toolbar_button,
    },
    select::SelectAnchorId,
    switch::switch,
};
use oxideterm_settings::{
    AppIconVariant, AppearanceScheme, CornerStyle, PersistedSettings, UiStyle,
};
use oxideterm_settings_model::{ThemeTarget, custom_theme_display_name, is_custom_theme_id};
use std::rc::Rc;
#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
pub use desktop::*;
mod background;
pub(crate) use background::{APPEARANCE_BACKGROUND_SCOPE_SWITCHER_ID, BackgroundControls};
mod themes_gallery;
pub use themes_gallery::ThemeGalleryFilter;
pub const APPEARANCE_BORDER_RADIUS_MIN: f32 = 0.0;
pub const APPEARANCE_BORDER_RADIUS_MAX: f32 = 16.0;
pub const APPEARANCE_UI_FONT_SIZE_MIN: f32 = 11.0;
pub const APPEARANCE_UI_FONT_SIZE_MAX: f32 = 20.0;

#[derive(Clone)]
pub enum AppearanceAction {
    Mode(Option<AppearanceScheme>),
    Scheme(bool),
    Assign(bool),
    SelectTheme(ThemeTarget, String),
    EditCustomTheme(ThemeTarget, String),
    ThemeGalleryTarget(ThemeTarget),
    ThemeGalleryFilter(ThemeGalleryFilter),
    SyncTerminalToApp,
    Import(ThemeTarget),
    Export(ThemeTarget),
    Edit(ThemeTarget),
    New(ThemeTarget),
    UiStyle(UiStyle),
    Corner(CornerStyle),
    Icon(AppIconVariant),
    SystemTitlebar(bool),
    Titlebar(bool),
    ZenModeKeepTabbar(bool),
    DimInactivePanes(bool),
}

pub struct CoreAppearancePage<'a> {
    pub controls: SettingsControls<'a>,
    pub system_dark: bool,
    pub edit_scheme: Option<bool>,
    pub theme_gallery_target: ThemeTarget,
    pub theme_gallery_filter: ThemeGalleryFilter,
    pub ui_font_custom: bool,
    pub onboarding: bool,
    pub desktop: bool,
    pub dispatch: Rc<dyn Fn(AppearanceAction, &mut App)>,
}
impl<'a> std::ops::Deref for CoreAppearancePage<'a> {
    type Target = SettingsControls<'a>;
    fn deref(&self) -> &Self::Target {
        &self.controls
    }
}
impl CoreAppearancePage<'_> {
    fn press(
        &self,
        action: AppearanceAction,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| dispatch(action.clone(), cx)
    }
    fn click(
        &self,
        action: AppearanceAction,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| dispatch(action.clone(), cx)
    }
    fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        toolbar_button(self.tokens, label, icon, options).on_mouse_down(MouseButton::Left, press)
    }
    fn appearance_slider_control(
        &self,
        id: SettingsSlider,
        anchor: SelectAnchorId,
        min: f32,
        max: f32,
        value: f32,
        _: &App,
    ) -> AnyElement {
        render_appearance_slider(
            self.tokens,
            id,
            anchor,
            min,
            max,
            value,
            self.controls.dispatch.clone(),
        )
    }
    pub(crate) fn appearance_mode_controls(
        &self,
        settings: &PersistedSettings,
        _cx: &App,
    ) -> Vec<AnyElement> {
        use oxideterm_settings::AppearanceScheme;
        let follow = settings.appearance.follow_system_appearance;
        let mode_specs = [
            (
                Some(AppearanceScheme::Light),
                self.i18n.t("settings_view.appearance.mode_light"),
            ),
            (
                Some(AppearanceScheme::Dark),
                self.i18n.t("settings_view.appearance.mode_dark"),
            ),
            (None, self.i18n.t("settings_view.appearance.follow_system")),
        ];
        let active_mode_index = mode_specs.iter().position(|(scheme, _)| match scheme {
            None => follow,
            Some(scheme) => !follow && settings.appearance.manual_scheme == Some(*scheme),
        });
        let mode_width = oxideterm_gpui_ui::tabs::spring_tabs_width(
            &self.tokens,
            210.0,
            340.0,
            mode_specs.iter().map(|(_, label)| label.as_str()),
        );
        let modes = oxideterm_gpui_ui::tabs::spring_tabs_list(
            &self.tokens,
            "appearance-mode-tabs",
            active_mode_index,
            mode_width,
            mode_specs
                .into_iter()
                .enumerate()
                .map(|(index, (scheme, label))| {
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                        &self.tokens,
                        label,
                        active_mode_index == Some(index),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(AppearanceAction::Mode(scheme)),
                    )
                    .into_any_element()
                })
                .collect(),
        );
        let mut rows = vec![self.appearance_row(
            "settings_view.appearance.mode",
            "",
            modes.into_any_element(),
        )];
        if !follow && settings.appearance.manual_scheme.is_none() {
            rows.push(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.appearance.legacy_scheme_hint"))
                    .into_any_element(),
            );
        }
        rows
    }

    pub(crate) fn appearance_mode_and_scheme_controls(
        &self,
        settings: &PersistedSettings,
        cx: &App,
    ) -> Vec<AnyElement> {
        let mut rows = self.appearance_mode_controls(settings, cx);
        rows.push(self.appearance_scheme_control("theme-scheme", false, cx));
        rows
    }

    pub fn appearance_theme_controls_with_hints(
        &self,
        settings: &PersistedSettings,
        show_hints: bool,
        cx: &App,
    ) -> Vec<AnyElement> {
        let _ = show_hints;
        let mut rows = self.appearance_mode_and_scheme_controls(settings, cx);
        rows.extend([
            self.appearance_theme_target_row(settings, ThemeTarget::Application, false, cx),
            self.appearance_theme_target_row(settings, ThemeTarget::Terminal, false, cx),
        ]);
        rows
    }

    pub fn appearance_scheme_control(
        &self,
        id: &'static str,
        _show_hint: bool,
        _cx: &App,
    ) -> AnyElement {
        let selected = self.edit_scheme.unwrap_or(self.system_dark);
        let legacy_unassigned = !self.settings.appearance.follow_system_appearance
            && self.settings.appearance.manual_scheme.is_none();
        let control = div()
            .id(id)
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .when(legacy_unassigned, |row| {
                row.child(self.appearance_action_button(
                    "lucide/check.svg",
                    self.i18n.t("settings_view.appearance.use_current_scheme"),
                    self.press(AppearanceAction::Assign(selected)),
                ))
            })
            .child({
                let scheme_specs = [
                    (false, self.i18n.t("settings_view.appearance.system_light")),
                    (true, self.i18n.t("settings_view.appearance.system_dark")),
                ];
                let active_index = Some(usize::from(selected));
                let width = oxideterm_gpui_ui::tabs::spring_tabs_width(
                    &self.tokens,
                    148.0,
                    240.0,
                    scheme_specs.iter().map(|(_, label)| label.as_str()),
                );
                oxideterm_gpui_ui::tabs::spring_tabs_list(
                    &self.tokens,
                    gpui::SharedString::from(format!("appearance-scheme-tabs-{id}")),
                    active_index,
                    width,
                    scheme_specs
                        .into_iter()
                        .map(|(dark, label)| {
                            oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                                &self.tokens,
                                label,
                                selected == dark,
                            )
                            .id((id, u64::from(dark)))
                            .on_click(self.click(AppearanceAction::Scheme(dark)))
                            .into_any_element()
                        })
                        .collect(),
                )
            });
        self.appearance_row(
            "settings_view.appearance.edit_scheme",
            "",
            control.into_any_element(),
        )
    }

    fn appearance_theme_target_row(
        &self,
        settings: &PersistedSettings,
        target: ThemeTarget,
        _show_hint: bool,
        cx: &App,
    ) -> AnyElement {
        let (title_key, hint_key, select, (id_new, id_edit, id_import, id_export)) = match target {
            ThemeTarget::Application => (
                "settings_view.appearance.application_theme",
                "",
                SettingsSelect::AppearanceTheme,
                (
                    "theme-app-new",
                    "theme-app-edit",
                    "theme-app-import",
                    "theme-app-export",
                ),
            ),
            ThemeTarget::Terminal => (
                "settings_view.appearance.terminal_theme",
                "",
                SettingsSelect::AppearanceTerminalTheme,
                (
                    "theme-term-new",
                    "theme-term-edit",
                    "theme-term-import",
                    "theme-term-export",
                ),
            ),
        };
        let scheme = self.edit_scheme;
        let selected_id = if !self.desktop && scheme.is_none() {
            target.selected_id(settings)
        } else {
            target.scheme_id(settings, scheme.unwrap_or(self.system_dark))
        };
        let select = match (target, scheme) {
            (ThemeTarget::Application, Some(false)) => SettingsSelect::AppearanceThemeLight,
            (ThemeTarget::Application, Some(true)) => SettingsSelect::AppearanceThemeDark,
            (ThemeTarget::Terminal, Some(false)) => SettingsSelect::AppearanceTerminalThemeLight,
            (ThemeTarget::Terminal, Some(true)) => SettingsSelect::AppearanceTerminalThemeDark,
            (_, None) => select,
        };
        let icon_color = rgb(self.tokens.ui.text_secondary);
        let action_size = (self.tokens.metrics.ui_control_height - 6.0).max(24.0);
        let icon_opts = oxideterm_gpui_ui::button::IconButtonOptions {
            hover_background: Some(rgb(self.tokens.ui.bg_hover)),
            ..oxideterm_gpui_ui::button::IconButtonOptions::opaque_toolbar(
                action_size,
                ButtonRadius::Sm,
            )
        };
        let mut control = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .child(self.appearance_select_control(
                select,
                custom_theme_display_name(settings, selected_id),
                self.tokens.metrics.settings_select_width,
                cx,
            ));
        if !self.onboarding {
            // Group theme CRUD/transfer icons inside one soft-fill cluster that
            // matches the adjacent select trigger's height, border, and radius.
            let mut actions = div()
                .flex_none()
                .h(px(self.tokens.metrics.ui_control_height))
                .px(px(2.0))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(oxideterm_gpui_ui::control_border_color(self.tokens))
                .bg(oxideterm_gpui_ui::control_soft_fill_color(self.tokens))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(oxideterm_gpui_ui::button::icon_button_with_tooltip(
                    self.tokens,
                    "lucide/plus.svg",
                    13.0,
                    icon_color,
                    icon_opts,
                    self.i18n.t("settings_view.custom_theme.create"),
                    id_new,
                    true,
                    self.press(AppearanceAction::New(target)),
                ));
            if is_custom_theme_id(selected_id) {
                actions = actions.child(oxideterm_gpui_ui::button::icon_button_with_tooltip(
                    self.tokens,
                    "lucide/pencil.svg",
                    13.0,
                    icon_color,
                    icon_opts,
                    self.i18n.t("settings_view.custom_theme.edit"),
                    id_edit,
                    true,
                    self.press(AppearanceAction::Edit(target)),
                ));
            }
            if self.desktop {
                actions = actions
                    .child(oxideterm_gpui_ui::button::icon_button_with_tooltip(
                        self.tokens,
                        "lucide/upload.svg",
                        13.0,
                        icon_color,
                        icon_opts,
                        self.i18n.t("settings_view.appearance.theme_import"),
                        id_import,
                        true,
                        self.press(AppearanceAction::Import(target)),
                    ))
                    .child(oxideterm_gpui_ui::button::icon_button_with_tooltip(
                        self.tokens,
                        "lucide/download.svg",
                        13.0,
                        icon_color,
                        icon_opts,
                        self.i18n.t("settings_view.appearance.theme_export"),
                        id_export,
                        true,
                        self.press(AppearanceAction::Export(target)),
                    ));
            }
            control = control.child(actions);
        }
        self.appearance_row(title_key, hint_key, control.into_any_element())
    }

    fn appearance_ui_style_control(&self, selected: UiStyle, _cx: &App) -> AnyElement {
        let specs = [
            (
                UiStyle::Classic,
                self.i18n.t("settings_view.appearance.ui_style_classic"),
            ),
            (
                UiStyle::Modern,
                self.i18n.t("settings_view.appearance.ui_style_modern"),
            ),
        ];
        let active_index = specs.iter().position(|(style, _)| *style == selected);
        let width = oxideterm_gpui_ui::tabs::spring_tabs_width(
            &self.tokens,
            136.0,
            220.0,
            specs.iter().map(|(_, label)| label.as_str()),
        );
        oxideterm_gpui_ui::tabs::spring_tabs_list(
            &self.tokens,
            "appearance-ui-style-tabs",
            active_index,
            width,
            specs
                .into_iter()
                .enumerate()
                .map(|(index, (style, label))| {
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                        &self.tokens,
                        label,
                        selected == style,
                    )
                    .id(("appearance-ui-style", index))
                    .on_click(self.click(AppearanceAction::UiStyle(style)))
                    .into_any_element()
                })
                .collect(),
        )
        .into_any_element()
    }

    fn appearance_corner_style_control(
        &self,
        selected: oxideterm_settings::CornerStyle,
        _cx: &App,
    ) -> AnyElement {
        use oxideterm_settings::CornerStyle;
        let specs = [
            (
                CornerStyle::Circular,
                self.i18n.t("settings_view.appearance.corner_circular"),
            ),
            (
                CornerStyle::Continuous,
                self.i18n.t("settings_view.appearance.corner_continuous"),
            ),
        ];
        let active_index = specs.iter().position(|(style, _)| *style == selected);
        let width = oxideterm_gpui_ui::tabs::spring_tabs_width(
            &self.tokens,
            148.0,
            240.0,
            specs.iter().map(|(_, label)| label.as_str()),
        );
        oxideterm_gpui_ui::tabs::spring_tabs_list(
            &self.tokens,
            "appearance-corner-style-tabs",
            active_index,
            width,
            specs
                .into_iter()
                .enumerate()
                .map(|(index, (style, label))| {
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                        &self.tokens,
                        label,
                        selected == style,
                    )
                    .id(("appearance-corner-style", index))
                    .on_click(self.click(AppearanceAction::Corner(style)))
                    .into_any_element()
                })
                .collect(),
        )
        .into_any_element()
    }

    pub fn appearance_layout_card(&self, settings: &PersistedSettings, cx: &App) -> AnyElement {
        let keep_tabbar = settings.appearance.zen_mode_keep_tabbar;
        let dim_inactive_panes = settings.appearance.dim_inactive_panes;
        let ui_font_trimmed = settings.appearance.ui_font_family.trim();
        let ui_font_custom =
            self.ui_font_custom || crate::select_menu::ui_font_is_custom(ui_font_trimmed, cx);
        let ui_font_label = if ui_font_custom {
            self.i18n.t("settings_view.terminal.font_custom")
        } else if ui_font_trimmed.is_empty() {
            self.i18n.t("settings_view.appearance.ui_font_placeholder")
        } else {
            ui_font_trimmed.to_owned()
        };
        let mut rows = vec![
            self.appearance_row(
                "settings_view.appearance.ui_style",
                "",
                self.appearance_ui_style_control(settings.appearance.ui_style, cx),
            ),
            self.appearance_row(
                "settings_view.appearance.density",
                "",
                self.appearance_select_control(
                    SettingsSelect::AppearanceDensity,
                    density_label(settings.appearance.ui_density, &self.i18n),
                    self.tokens.metrics.settings_select_width,
                    cx,
                ),
            ),
            self.appearance_row(
                "settings_view.appearance.corner_style",
                "",
                self.appearance_corner_style_control(settings.appearance.corner_style, cx),
            ),
            self.appearance_row(
                "settings_view.appearance.border_radius",
                "",
                self.appearance_radius_control(settings, cx),
            ),
            self.appearance_row(
                "settings_view.appearance.ui_font",
                "",
                self.appearance_select_control(
                    SettingsSelect::AppearanceUiFont,
                    ui_font_label,
                    self.tokens.metrics.settings_appearance_select_width,
                    cx,
                ),
            ),
        ];
        if ui_font_custom {
            rows.push(self.appearance_row(
                "settings_view.terminal.custom_font_family",
                "",
                self.appearance_text_input_control(
                    SettingsInput::AppearanceUiFont,
                    settings.appearance.ui_font_family.clone(),
                    self.i18n.t("settings_view.appearance.ui_font_placeholder"),
                    self.tokens.metrics.settings_appearance_select_width,
                    cx,
                ),
            ));
        }
        rows.extend([
            self.appearance_row(
                "settings_view.appearance.ui_font_size",
                "",
                self.appearance_slider_value_control(
                    SettingsSlider::AppearanceUiFontSize,
                    SelectAnchorId::SettingsAppearanceUiFontSizeSlider,
                    APPEARANCE_UI_FONT_SIZE_MIN,
                    APPEARANCE_UI_FONT_SIZE_MAX,
                    settings.appearance.ui_font_size as f32,
                    "px",
                    cx,
                ),
            ),
            self.appearance_row(
                "settings_view.appearance.zen_mode_keep_tabbar",
                "",
                switch(self.tokens, "zen-mode-keep-tabbar", "", keep_tabbar)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(AppearanceAction::ZenModeKeepTabbar(!keep_tabbar)),
                    )
                    .into_any_element(),
            ),
            self.appearance_row(
                "settings_view.appearance.dim_inactive_panes",
                "",
                switch(self.tokens, "dim-inactive-panes", "", dim_inactive_panes)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(AppearanceAction::DimInactivePanes(!dim_inactive_panes)),
                    )
                    .into_any_element(),
            ),
        ]);
        let rows = rows
            .into_iter()
            .chain((self.desktop && cfg!(target_os = "linux")).then(|| {
                self.appearance_system_titlebar_row(settings.appearance.use_system_titlebar, cx)
            }))
            .chain(
                (self.desktop
                    && cfg!(target_os = "linux")
                    && !settings.appearance.use_system_titlebar)
                    .then(|| {
                        self.appearance_window_titlebar_row(
                            settings.appearance.show_window_titlebar,
                            cx,
                        )
                    }),
            )
            .collect();
        self.appearance_card(
            self.i18n.t("settings_view.appearance.layout"),
            None,
            self.separated_settings_rows(rows),
        )
    }

    fn appearance_system_titlebar_row(&self, checked: bool, _cx: &App) -> AnyElement {
        self.appearance_row(
            "settings_view.appearance.use_system_titlebar",
            "",
            switch(&self.tokens, "system-titlebar", String::new(), checked)
                .on_mouse_down(
                    MouseButton::Left,
                    self.press(AppearanceAction::SystemTitlebar(checked)),
                )
                .into_any_element(),
        )
    }

    fn appearance_window_titlebar_row(&self, checked: bool, _cx: &App) -> AnyElement {
        self.appearance_row(
            "settings_view.appearance.show_window_titlebar",
            "",
            switch(&self.tokens, "window-titlebar", String::new(), checked)
                .on_mouse_down(
                    MouseButton::Left,
                    self.press(AppearanceAction::Titlebar(checked)),
                )
                .into_any_element(),
        )
    }

    pub fn appearance_select_control(
        &self,
        select_id: SettingsSelect,
        value: String,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        self.settings_select_control(select_id, value, false, Some(width), cx)
    }

    pub fn appearance_text_input_control(
        &self,
        input: SettingsInput,
        value: String,
        placeholder: String,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        self.settings_text_input_control(input, value, placeholder, width, cx)
    }

    pub fn appearance_radius_control(&self, settings: &PersistedSettings, cx: &App) -> AnyElement {
        settings_appearance_radius_control(
            &self.tokens,
            settings.appearance.border_radius,
            self.appearance_slider_control(
                SettingsSlider::AppearanceBorderRadius,
                SelectAnchorId::SettingsAppearanceBorderRadiusSlider,
                APPEARANCE_BORDER_RADIUS_MIN,
                APPEARANCE_BORDER_RADIUS_MAX,
                settings.appearance.border_radius as f32,
                cx,
            ),
        )
    }

    pub fn appearance_card(
        &self,
        title: String,
        actions: Option<AnyElement>,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        self.appearance_card_shell(
            settings_appearance_card_header(&self.tokens, title, None, actions),
            rows,
        )
    }

    pub fn appearance_card_with_icon(
        &self,
        icon: &'static str,
        title: String,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        self.appearance_card_shell(
            settings_appearance_card_header(
                &self.tokens,
                title,
                Some(render_icon(icon, 16.0, rgb(self.tokens.ui.text))),
                None,
            ),
            rows,
        )
    }

    pub fn appearance_card_shell(&self, header: AnyElement, rows: Vec<AnyElement>) -> AnyElement {
        settings_appearance_card_shell(&self.tokens, self.has_background, header, rows)
    }

    pub(crate) fn theme_card(
        &self,
        settings: &PersistedSettings,
        preview: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        if self.onboarding {
            let mut rows = Vec::new();
            if let Some(preview) = preview {
                rows.push(preview);
            }
            let controls = self.appearance_theme_controls_with_hints(settings, false, cx);
            rows.extend(self.separated_settings_rows(controls));
            return self.appearance_card(self.i18n.t("settings_view.appearance.theme"), None, rows);
        }
        self.themes_page(settings, preview, cx)
    }

    pub(crate) fn animation_row(&self, settings: &PersistedSettings, cx: &App) -> AnyElement {
        self.appearance_row(
            "settings_view.appearance.animation",
            "",
            self.appearance_select_control(
                SettingsSelect::AppearanceAnimation,
                animation_label(settings.appearance.animation_speed, &self.i18n),
                self.tokens.metrics.settings_select_width,
                cx,
            ),
        )
    }
    pub(crate) fn effects_card(
        &self,
        rows: Vec<AnyElement>,
        status: Option<AnyElement>,
    ) -> AnyElement {
        let mut rows = self.separated_settings_rows(rows);
        rows.extend(status);
        self.appearance_card(self.i18n.t("settings_view.appearance.effects"), None, rows)
    }

    pub fn appearance_app_icon_card(
        &self,
        settings: &PersistedSettings,
        icon_variants: &'static [AppIconVariant],
        icon_size: f32,
        icon_source: fn(AppIconVariant) -> gpui::ImageSource,
    ) -> AnyElement {
        #[derive(Clone, Copy, Eq, PartialEq)]
        enum AppIconGroup {
            Light,
            Filled,
            Styled,
            Special,
        }

        impl AppIconGroup {
            const ALL: [Self; 4] = [Self::Light, Self::Filled, Self::Styled, Self::Special];

            fn for_variant(variant: AppIconVariant) -> Self {
                match variant {
                    AppIconVariant::Default
                    | AppIconVariant::WhiteBlue
                    | AppIconVariant::WhiteGraphite
                    | AppIconVariant::WhiteGreen
                    | AppIconVariant::WhitePurple
                    | AppIconVariant::WhiteRed => Self::Light,
                    AppIconVariant::FilledOrange
                    | AppIconVariant::FilledBlue
                    | AppIconVariant::FilledGraphite
                    | AppIconVariant::FilledGreen
                    | AppIconVariant::FilledPurple
                    | AppIconVariant::FilledRed => Self::Filled,
                    AppIconVariant::ObsidianOxide
                    | AppIconVariant::StealthMono
                    | AppIconVariant::DarkVerdigris
                    | AppIconVariant::BrushedTitanium
                    | AppIconVariant::CrtPhosphor
                    | AppIconVariant::AmberCrt
                    | AppIconVariant::CyberSynth
                    | AppIconVariant::PixelRetro
                    | AppIconVariant::TerminalWindow => Self::Styled,
                    AppIconVariant::SolarEclipse
                    | AppIconVariant::Keycap
                    | AppIconVariant::DotMatrix
                    | AppIconVariant::NeonTube
                    | AppIconVariant::Aperture
                    | AppIconVariant::PcbVia => Self::Special,
                }
            }

            fn label_key(self) -> &'static str {
                match self {
                    Self::Light => "settings_view.appearance.app_icon_group_light",
                    Self::Filled => "settings_view.appearance.app_icon_group_filled",
                    Self::Styled => "settings_view.appearance.app_icon_group_styled",
                    Self::Special => "settings_view.appearance.app_icon_group_special",
                }
            }
        }

        let selected = settings.appearance.app_icon;
        let mut groups = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(14.0));
        for group in AppIconGroup::ALL {
            let mut group_variants = icon_variants
                .iter()
                .copied()
                .filter(|&variant| AppIconGroup::for_variant(variant) == group)
                .peekable();
            if group_variants.peek().is_none() {
                continue;
            }
            let mut picker = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_start()
                .gap(px(10.0))
                .min_w(px(0.0))
                .flex_wrap();
            for variant in group_variants {
                let is_selected = variant == selected;
                let border_color = if is_selected {
                    rgb(self.tokens.ui.accent)
                } else if self.tokens.is_modern_shell() || self.has_background {
                    oxideterm_gpui_ui::hairline_divider_color(self.tokens, self.has_background)
                } else {
                    rgb(self.tokens.ui.border)
                };
                let tile_bg = if self.has_background {
                    oxideterm_gpui_ui::control_soft_fill_color(self.tokens)
                } else {
                    rgb(self.tokens.ui.bg_sunken)
                };
                let tile_hover_bg = if self.has_background {
                    oxideterm_gpui_ui::control_soft_hover_color(self.tokens)
                } else {
                    rgb(self.tokens.ui.bg_hover)
                };
                let image = gpui::img(icon_source(variant))
                    .size(px(icon_size))
                    .object_fit(gpui::ObjectFit::Contain)
                    .rounded(px(self.tokens.radii.md));
                picker = picker.child(
                    div()
                        .relative()
                        .size(px(58.0))
                        .flex_none()
                        .rounded(px(self.tokens.radii.lg))
                        .border_1()
                        .border_color(border_color)
                        .bg(tile_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |button| button.bg(tile_hover_bg))
                        .child(image)
                        .when(is_selected, |button| {
                            button.child(
                                div()
                                    .absolute()
                                    .right(px(4.0))
                                    .bottom(px(4.0))
                                    .size(px(16.0))
                                    .rounded_full()
                                    .bg(rgb(self.tokens.ui.accent))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(render_icon(
                                        "lucide/check.svg",
                                        11.0,
                                        rgb(self.tokens.ui.bg),
                                    )),
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            self.press(AppearanceAction::Icon(variant)),
                        ),
                );
            }
            groups = groups.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t(group.label_key())),
                    )
                    .child(picker),
            );
        }
        let row = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div().min_w(px(0.0)).flex().flex_col().gap(px(4.0)).child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(self.i18n.t("settings_view.appearance.app_icon_variant")),
                ),
            )
            .child(groups)
            .into_any_element();
        self.appearance_card_with_icon(
            "lucide/app-window.svg",
            self.i18n.t("settings_view.appearance.app_icon"),
            vec![row],
        )
    }

    pub fn appearance_action_button(
        &self,
        icon: &'static str,
        label: String,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        // Appearance header actions are Tauri small outline toolbar buttons.
        // Route activation through the workspace Button boundary so browser
        // disabled/loading/focus-visible behavior can stay centralized.
        self.workspace_toolbar_action_button(
            label,
            Some(render_icon(icon, 14.0, rgb(self.tokens.ui.text))),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                height: Some(self.tokens.metrics.settings_appearance_action_height),
                padding_x: Some(10.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                background: Some(rgba(0x00000000)),
                border: Some(rgb(self.tokens.ui.border)),
                text_color: Some(rgb(self.tokens.ui.text)),
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    pub fn appearance_row(
        &self,
        label_key: &str,
        hint_key: &str,
        control: AnyElement,
    ) -> AnyElement {
        settings_appearance_row(&self.tokens, &self.i18n, label_key, hint_key, control)
    }

    pub fn appearance_slider_value_control(
        &self,
        slider: SettingsSlider,
        anchor_id: SelectAnchorId,
        min: f32,
        max: f32,
        value: f32,
        unit: &'static str,
        cx: &App,
    ) -> AnyElement {
        self.appearance_slider_labeled_control(
            slider,
            anchor_id,
            min,
            max,
            value,
            format!("{}{}", value.round() as i64, unit),
            cx,
        )
    }

    /// Slider whose track position and displayed value use different scales.
    pub fn appearance_slider_labeled_control(
        &self,
        slider: SettingsSlider,
        anchor_id: SelectAnchorId,
        min: f32,
        max: f32,
        value: f32,
        label: String,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .child(self.appearance_slider_control(slider, anchor_id, min, max, value, cx))
            .child(
                div()
                    .w(px(48.0))
                    .text_align(gpui::TextAlign::Right)
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(label),
            )
            .into_any_element()
    }
}
pub use crate::slider::control::{
    render_appearance_slider, window_opacity_from_slider_position, window_opacity_slider_position,
};

#[cfg(all(test, not(target_family = "wasm")))]
mod theme_preview_tests {
    use super::*;
    use crate::theme_picker::appearance_theme_palette;

    #[test]
    fn custom_theme_preview_reads_all_displayed_colors() {
        let mut settings = PersistedSettings::default();
        settings.terminal.theme = "tokyo-night".into();
        settings.custom_themes.insert(
            "custom:preview".into(),
            serde_json::json!({
                "terminalColors": {
                    "background": "#102030", "foreground": "#e0d0c0", "cursor": "#abcdef",
                    "red": "#aa0000", "green": "#00bb00", "yellow": "#cccc00",
                    "blue": "#0000dd", "magenta": "#ee00ee", "cyan": "#00ffff"
                }
            }),
        );
        let palette = appearance_theme_palette(&settings, "custom:preview");
        assert_eq!(
            [
                palette.background,
                palette.foreground,
                palette.cursor,
                palette.red,
                palette.green,
                palette.yellow,
                palette.blue,
                palette.magenta,
                palette.cyan
            ],
            [
                0x102030, 0xe0d0c0, 0xabcdef, 0xaa0000, 0x00bb00, 0xcccc00, 0x0000dd, 0xee00ee,
                0x00ffff
            ],
        );
    }
}
