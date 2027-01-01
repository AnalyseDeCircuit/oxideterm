use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTheme {
    pub background: u32,
    pub foreground: u32,
    pub cursor: u32,
    pub selection_background: &'static str,
    pub black: u32,
    pub red: u32,
    pub green: u32,
    pub yellow: u32,
    pub blue: u32,
    pub magenta: u32,
    pub cyan: u32,
    pub white: u32,
    pub bright_black: u32,
    pub bright_red: u32,
    pub bright_green: u32,
    pub bright_yellow: u32,
    pub bright_blue: u32,
    pub bright_magenta: u32,
    pub bright_cyan: u32,
    pub bright_white: u32,
}

impl TerminalTheme {
    pub fn interpolate(self, target: Self, progress: f32) -> Self {
        let blend = |from, to| mix(to, from, progress.clamp(0.0, 1.0));
        Self {
            background: blend(self.background, target.background),
            foreground: blend(self.foreground, target.foreground),
            cursor: blend(self.cursor, target.cursor),
            selection_background: if progress >= 0.5 {
                target.selection_background
            } else {
                self.selection_background
            },
            black: blend(self.black, target.black),
            red: blend(self.red, target.red),
            green: blend(self.green, target.green),
            yellow: blend(self.yellow, target.yellow),
            blue: blend(self.blue, target.blue),
            magenta: blend(self.magenta, target.magenta),
            cyan: blend(self.cyan, target.cyan),
            white: blend(self.white, target.white),
            bright_black: blend(self.bright_black, target.bright_black),
            bright_red: blend(self.bright_red, target.bright_red),
            bright_green: blend(self.bright_green, target.bright_green),
            bright_yellow: blend(self.bright_yellow, target.bright_yellow),
            bright_blue: blend(self.bright_blue, target.bright_blue),
            bright_magenta: blend(self.bright_magenta, target.bright_magenta),
            bright_cyan: blend(self.bright_cyan, target.bright_cyan),
            bright_white: blend(self.bright_white, target.bright_white),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUiColors {
    pub bg: u32,
    pub bg_panel: u32,
    pub bg_card: u32,
    pub bg_hover: u32,
    pub bg_active: u32,
    pub bg_secondary: u32,
    pub bg_elevated: u32,
    pub bg_sunken: u32,
    pub text: u32,
    pub text_muted: u32,
    pub text_secondary: u32,
    pub text_heading: u32,
    pub border: u32,
    pub border_strong: u32,
    pub divider: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_text: u32,
    pub accent_secondary: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
    pub info: u32,
}

impl AppUiColors {
    pub fn is_light(&self) -> bool {
        color_relative_luminance(self.bg) >= 0.55
    }

    pub fn shell_bg(&self) -> u32 {
        if !self.is_light() {
            // Dark themes keep shell chrome distinct from the terminal/workspace canvas
            // via their panel surface, avoiding near-black-on-black collapse.
            return if self.bg_panel != self.bg {
                self.bg_panel
            } else {
                self.bg_sunken
            };
        }
        // Light themes step peripheral bars and sidebars slightly below the
        // primary canvas so workspace chrome frames content without heavy borders.
        if color_relative_luminance(self.bg_panel) < color_relative_luminance(self.bg) {
            self.bg_panel
        } else {
            self.bg_sunken
        }
    }

    pub fn shell_active_bg(&self) -> u32 {
        let shell_bg = self.shell_bg();
        if color_relative_luminance(self.bg_elevated) > color_relative_luminance(shell_bg) {
            self.bg_elevated
        } else if self.bg != shell_bg {
            self.bg
        } else {
            self.bg_hover
        }
    }

    pub fn shell_active_tab_bg(&self) -> u32 {
        self.bg
    }

    pub fn interpolate(self, target: Self, progress: f32) -> Self {
        let blend = |from, to| mix(to, from, progress.clamp(0.0, 1.0));
        Self {
            bg: blend(self.bg, target.bg),
            bg_panel: blend(self.bg_panel, target.bg_panel),
            bg_card: blend(self.bg_card, target.bg_card),
            bg_hover: blend(self.bg_hover, target.bg_hover),
            bg_active: blend(self.bg_active, target.bg_active),
            bg_secondary: blend(self.bg_secondary, target.bg_secondary),
            bg_elevated: blend(self.bg_elevated, target.bg_elevated),
            bg_sunken: blend(self.bg_sunken, target.bg_sunken),
            text: blend(self.text, target.text),
            text_muted: blend(self.text_muted, target.text_muted),
            text_secondary: blend(self.text_secondary, target.text_secondary),
            text_heading: blend(self.text_heading, target.text_heading),
            border: blend(self.border, target.border),
            border_strong: blend(self.border_strong, target.border_strong),
            divider: blend(self.divider, target.divider),
            accent: blend(self.accent, target.accent),
            accent_hover: blend(self.accent_hover, target.accent_hover),
            accent_text: blend(self.accent_text, target.accent_text),
            accent_secondary: blend(self.accent_secondary, target.accent_secondary),
            success: blend(self.success, target.success),
            warning: blend(self.warning, target.warning),
            error: blend(self.error, target.error),
            info: blend(self.info, target.info),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BuiltInTheme {
    pub id: &'static str,
    pub terminal: TerminalTheme,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiMetrics {
    pub font_family: &'static str,
    pub traffic_light_x: f32,
    pub traffic_light_y: f32,
    pub traffic_light_diameter: f32,
    pub traffic_light_gap: f32,
    pub titlebar_height: f32,
    pub titlebar_label_font_size: f32,
    pub window_min_width: f32,
    pub window_min_height: f32,
    pub tabbar_height: f32,
    pub tabbar_leading_offset: f32,
    pub tab_min_width: f32,
    pub tab_max_width: f32,
    pub tab_padding_x: f32,
    pub tab_gap: f32,
    pub tab_title_width_ratio: f32,
    pub tab_font_size: f32,
    pub tab_icon_size: f32,
    pub tab_close_button_size: f32,
    pub tab_close_icon_size: f32,
    pub tab_active_accent_height: f32,
    pub new_tab_button_width: f32,
    pub new_tab_button_height: f32,
    pub activity_bar_width: f32,
    pub activity_icon_size: f32,
    pub activity_icon_glyph_size: f32,
    pub activity_icon_gap: f32,
    pub sidebar_default_width: f32,
    pub sidebar_min_width: f32,
    pub sidebar_max_width: f32,
    pub sidebar_header_height: f32,
    pub sidebar_resize_handle_width: f32,
    pub sidebar_action_size: f32,
    pub sidebar_action_icon_size: f32,
    pub sidebar_collapse_icon_size: f32,
    pub sidebar_title_font_size: f32,
    pub divider_width: f32,
    pub divider_height: f32,
    pub split_handle_size: f32,
    pub min_pane_width: f32,
    pub min_pane_height: f32,
    pub min_main_width: f32,
    pub searchbar_height: f32,
    pub search_input_height: f32,
    pub searchbar_font_size: f32,
    pub empty_sidebar_top_padding: f32,
    pub empty_sidebar_height: f32,
    pub empty_sidebar_icon_size: f32,
    pub empty_sidebar_title_font_size: f32,
    pub empty_sidebar_subtitle_font_size: f32,
    pub empty_sidebar_padding_x: f32,
    pub empty_workspace_padding_x: f32,
    pub empty_workspace_padding_y: f32,
    pub welcome_wordmark_font_size: f32,
    pub titlebar_label_extra_offset: f32,
    pub modal_width: f32,
    pub modal_max_viewport_height_ratio: f32,
    pub modal_header_padding_x: f32,
    pub modal_header_padding_y: f32,
    pub modal_body_padding: f32,
    pub modal_body_gap: f32,
    pub modal_section_gap: f32,
    pub modal_field_gap: f32,
    pub modal_footer_height: f32,
    pub modal_footer_padding_x: f32,
    pub form_input_height: f32,
    pub form_input_padding_x: f32,
    pub form_button_height: f32,
    pub form_button_padding_x: f32,
    pub auth_tab_height: f32,
    pub auth_tab_padding: f32,
    pub form_port_width: f32,
    pub form_host_port_gap: f32,
    pub form_label_font_size: f32,
    pub form_text_font_size: f32,
    pub modal_title_font_size: f32,
    pub modal_description_font_size: f32,
    pub form_checkbox_size: f32,
    pub form_checkbox_glyph_size: f32,
    pub form_caret_width: f32,
    pub form_caret_height: f32,
    pub form_selection_padding_x: f32,
    pub ui_text_2xs: f32,
    pub ui_text_xs: f32,
    pub ui_text_sm: f32,
    pub ui_text_base: f32,
    pub ui_text_2xl: f32,
    pub ui_button_sm_height: f32,
    pub ui_button_default_height: f32,
    pub ui_button_lg_height: f32,
    pub ui_button_icon_size: f32,
    pub ui_button_sm_padding_x: f32,
    pub ui_button_default_padding_x: f32,
    pub ui_button_lg_padding_x: f32,
    pub ui_control_height: f32,
    pub ui_control_padding_x: f32,
    pub ui_checkbox_size: f32,
    pub ui_checkbox_icon_size: f32,
    pub ui_radio_size: f32,
    pub ui_radio_dot_size: f32,
    pub ui_tabs_list_height: f32,
    pub ui_tabs_list_padding: f32,
    pub ui_tabs_trigger_padding_x: f32,
    pub ui_tabs_trigger_padding_y: f32,
    pub ui_menu_min_width: f32,
    pub ui_menu_padding: f32,
    pub ui_menu_item_padding_x: f32,
    pub ui_menu_item_padding_y: f32,
    pub ui_menu_inset_padding_left: f32,
    pub ui_menu_indicator_size: f32,
    pub ui_menu_icon_size: f32,
    pub ui_select_max_height: f32,
    pub ui_select_min_width: f32,
    pub ui_select_check_size: f32,
    pub ui_select_shadow_alpha: f32,
    pub ui_progress_height: f32,
    pub ui_slider_track_height: f32,
    pub ui_slider_thumb_size: f32,
    pub ui_tooltip_padding_x: f32,
    pub ui_tooltip_padding_y: f32,
    pub ui_tooltip_shortcut_font_size: f32,
    pub ui_toast_width: f32,
    pub ui_toast_padding: f32,
    pub ui_toast_close_size: f32,
    pub ui_command_input_height: f32,
    pub ui_command_list_max_height: f32,
    pub ui_font_hud_padding_x: f32,
    pub ui_font_hud_padding_y: f32,
    pub settings_content_padding: f32,
    pub settings_content_max_width: f32,
    pub settings_content_wide_max_width: f32,
    pub settings_nav_width: f32,
    pub settings_row_gap: f32,
    pub settings_page_gap: f32,
    pub settings_card_padding: f32,
    pub settings_card_gap: f32,
    pub settings_select_width: f32,
    pub settings_select_narrow_width: f32,
    pub settings_select_wide_width: f32,
    pub settings_text_input_wide_width: f32,
    pub settings_select_popup_gap: f32,
    pub settings_theme_select_popup_max_height: f32,
    pub settings_number_input_width: f32,
    pub settings_font_size_input_width: f32,
    pub settings_slider_width: f32,
    pub settings_font_preview_padding: f32,
    pub settings_font_preview_margin_top: f32,
    pub settings_font_preview_label_margin_bottom: f32,
    pub settings_theme_preview_padding: f32,
    pub settings_theme_preview_dot_size: f32,
    pub settings_theme_preview_dot_gap: f32,
    pub settings_theme_preview_line_height: f32,
    pub settings_appearance_action_height: f32,
    pub settings_appearance_select_width: f32,
    pub settings_appearance_fit_select_width: f32,
    pub settings_background_thumb_height: f32,
    pub settings_background_tab_icon_size: f32,
    pub settings_background_badge_padding_x: f32,
    pub settings_background_badge_padding_y: f32,
    pub window_vibrancy_tint_alpha: f32,
    pub panel_vibrancy_alpha: f32,
    pub sidebar_vibrancy_alpha: f32,
    pub terminal_vibrancy_alpha: f32,
    pub markdown_body_font_family: &'static str,
    pub markdown_code_font_family: &'static str,
    pub markdown_body_font_size: f32,
    pub markdown_heading_h1_scale: f32,
    pub markdown_heading_h2_scale: f32,
    pub markdown_heading_h3_scale: f32,
    pub markdown_heading_h4_scale: f32,
    pub markdown_heading_h5_scale: f32,
    pub markdown_heading_h6_scale: f32,
    pub markdown_code_font_scale: f32,
    pub markdown_code_label_font_scale: f32,
    pub markdown_footnote_font_scale: f32,
    pub markdown_block_gap: f32,
    pub markdown_list_indent: f32,
    pub markdown_code_block_padding: f32,
    pub markdown_max_image_width: f32,
    pub markdown_blockquote_border_width: f32,
}

impl UiMetrics {
    pub const fn tauri_default() -> Self {
        Self {
            font_family: ".SystemUIFont",
            traffic_light_x: 14.0,
            traffic_light_y: 8.0,
            traffic_light_diameter: 14.0,
            traffic_light_gap: 10.0,
            titlebar_height: 30.0,
            titlebar_label_font_size: 13.0,
            // Tauri declares the main window minimum size as 800x600.
            window_min_width: 800.0,
            window_min_height: 600.0,
            tabbar_height: 34.0,
            tabbar_leading_offset: 0.0,
            tab_min_width: 120.0,
            tab_max_width: 240.0,
            tab_padding_x: 9.0,
            tab_gap: 6.0,
            tab_title_width_ratio: 0.62,
            tab_font_size: 13.0,
            tab_icon_size: 13.0,
            tab_close_button_size: 16.0,
            tab_close_icon_size: 12.0,
            tab_active_accent_height: 2.0,
            new_tab_button_width: 34.0,
            new_tab_button_height: 34.0,
            activity_bar_width: 42.0,
            activity_icon_size: 30.0,
            activity_icon_glyph_size: 18.0,
            activity_icon_gap: 4.0,
            sidebar_default_width: 300.0,
            sidebar_min_width: 200.0,
            sidebar_max_width: 600.0,
            sidebar_header_height: 34.0,
            sidebar_resize_handle_width: 4.0,
            sidebar_action_size: 24.0,
            sidebar_action_icon_size: 12.0,
            sidebar_collapse_icon_size: 16.0,
            sidebar_title_font_size: 12.0,
            divider_width: 16.0,
            divider_height: 1.0,
            split_handle_size: 5.0,
            min_pane_width: 80.0,
            min_pane_height: 60.0,
            min_main_width: 240.0,
            searchbar_height: 34.0,
            search_input_height: 24.0,
            searchbar_font_size: 12.0,
            empty_sidebar_top_padding: 66.0,
            empty_sidebar_height: 128.0,
            empty_sidebar_icon_size: 32.0,
            empty_sidebar_title_font_size: 14.0,
            empty_sidebar_subtitle_font_size: 12.0,
            empty_sidebar_padding_x: 16.0,
            empty_workspace_padding_x: 16.0,
            empty_workspace_padding_y: 8.0,
            welcome_wordmark_font_size: 28.0,
            titlebar_label_extra_offset: 18.0,
            modal_width: 512.0,
            modal_max_viewport_height_ratio: 0.9,
            modal_header_padding_x: 16.0,
            modal_header_padding_y: 12.0,
            modal_body_padding: 16.0,
            modal_body_gap: 24.0,
            modal_section_gap: 16.0,
            modal_field_gap: 8.0,
            modal_footer_height: 52.0,
            modal_footer_padding_x: 16.0,
            form_input_height: 32.0,
            form_input_padding_x: 12.0,
            form_button_height: 32.0,
            form_button_padding_x: 16.0,
            auth_tab_height: 32.0,
            auth_tab_padding: 4.0,
            form_port_width: 108.0,
            form_host_port_gap: 16.0,
            form_label_font_size: 13.0,
            form_text_font_size: 13.0,
            modal_title_font_size: 14.0,
            modal_description_font_size: 14.0,
            form_checkbox_size: 16.0,
            form_checkbox_glyph_size: 12.0,
            form_caret_width: 1.0,
            form_caret_height: 20.0,
            form_selection_padding_x: 2.0,
            ui_text_2xs: 11.0,
            ui_text_xs: 12.0,
            ui_text_sm: 14.0,
            ui_text_base: 16.0,
            ui_text_2xl: 24.0,
            ui_button_sm_height: 28.0,
            ui_button_default_height: 32.0,
            ui_button_lg_height: 40.0,
            ui_button_icon_size: 32.0,
            ui_button_sm_padding_x: 12.0,
            ui_button_default_padding_x: 16.0,
            ui_button_lg_padding_x: 32.0,
            ui_control_height: 32.0,
            ui_control_padding_x: 10.0,
            ui_checkbox_size: 16.0,
            ui_checkbox_icon_size: 12.0,
            ui_radio_size: 16.0,
            ui_radio_dot_size: 10.0,
            ui_tabs_list_height: 32.0,
            ui_tabs_list_padding: 4.0,
            ui_tabs_trigger_padding_x: 12.0,
            ui_tabs_trigger_padding_y: 6.0,
            ui_menu_min_width: 128.0,
            ui_menu_padding: 4.0,
            ui_menu_item_padding_x: 8.0,
            ui_menu_item_padding_y: 6.0,
            ui_menu_inset_padding_left: 32.0,
            ui_menu_indicator_size: 14.0,
            ui_menu_icon_size: 16.0,
            ui_select_max_height: 384.0,
            ui_select_min_width: 128.0,
            ui_select_check_size: 14.0,
            ui_select_shadow_alpha: 0.20,
            ui_progress_height: 8.0,
            ui_slider_track_height: 6.0,
            ui_slider_thumb_size: 16.0,
            ui_tooltip_padding_x: 8.0,
            ui_tooltip_padding_y: 4.0,
            ui_tooltip_shortcut_font_size: 10.0,
            ui_toast_width: 420.0,
            ui_toast_padding: 16.0,
            ui_toast_close_size: 16.0,
            ui_command_input_height: 40.0,
            ui_command_list_max_height: 400.0,
            ui_font_hud_padding_x: 20.0,
            ui_font_hud_padding_y: 12.0,
            settings_content_padding: 32.0,
            settings_content_max_width: 1280.0,
            settings_content_wide_max_width: 1280.0,
            // Wide enough for longer European category names (e.g. German/Italian) without truncation.
            settings_nav_width: 228.0,
            settings_row_gap: 16.0,
            settings_page_gap: 20.0,
            settings_card_padding: 16.0,
            settings_card_gap: 12.0,
            settings_select_width: 220.0,
            settings_select_narrow_width: 160.0,
            settings_select_wide_width: 240.0,
            settings_text_input_wide_width: 320.0,
            settings_select_popup_gap: 4.0,
            settings_theme_select_popup_max_height: 300.0,
            settings_number_input_width: 88.0,
            settings_font_size_input_width: 64.0,
            settings_slider_width: 160.0,
            settings_font_preview_padding: 16.0,
            settings_font_preview_margin_top: 4.0,
            settings_font_preview_label_margin_bottom: 8.0,
            settings_theme_preview_padding: 12.0,
            settings_theme_preview_dot_size: 12.0,
            settings_theme_preview_dot_gap: 8.0,
            settings_theme_preview_line_height: 18.0,
            settings_appearance_action_height: 28.0,
            settings_appearance_select_width: 220.0,
            settings_appearance_fit_select_width: 220.0,
            settings_background_thumb_height: 96.0,
            settings_background_tab_icon_size: 16.0,
            settings_background_badge_padding_x: 6.0,
            settings_background_badge_padding_y: 2.0,
            window_vibrancy_tint_alpha: 0.82,
            panel_vibrancy_alpha: 0.90,
            sidebar_vibrancy_alpha: 0.78,
            terminal_vibrancy_alpha: 0.92,
            markdown_body_font_family: ".SystemUIFont",
            markdown_code_font_family: "JetBrainsMono NF",
            markdown_body_font_size: 14.0,
            markdown_heading_h1_scale: 2.0,
            markdown_heading_h2_scale: 1.5,
            markdown_heading_h3_scale: 1.25,
            markdown_heading_h4_scale: 1.0,
            markdown_heading_h5_scale: 0.875,
            markdown_heading_h6_scale: 0.85,
            markdown_code_font_scale: 0.9,
            markdown_code_label_font_scale: 0.85,
            markdown_footnote_font_scale: 0.9,
            markdown_block_gap: 16.0,
            markdown_list_indent: 20.0,
            markdown_code_block_padding: 12.0,
            markdown_max_image_width: 400.0,
            markdown_blockquote_border_width: 3.0,
        }
    }

    pub fn titlebar_label_x(self) -> f32 {
        self.traffic_light_x
            + self.traffic_light_diameter * 3.0
            + self.traffic_light_gap * 2.0
            + self.titlebar_label_extra_offset
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiRadii {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub active_indicator: f32,
}

impl UiRadii {
    pub const fn tauri_default() -> Self {
        Self {
            xs: 2.0,
            sm: 4.0,
            md: 6.0,
            lg: 10.0,
            active_indicator: 2.0,
        }
    }

    /// Scales a Modern-shell corner radius calibrated for the default `6px`
    /// `border_radius` setting (where `apply_shell_style(Modern)` sets
    /// `radii.md = 8px`) proportionally across `0..=16px`, yielding true sharp
    /// corners at `0px` and capping cleanly at `max_px`.
    pub fn modern_scaled(&self, default_px: f32, max_px: f32) -> f32 {
        if self.md <= 0.0 {
            return 0.0;
        }
        ((self.md / 8.0) * default_px).min(max_px)
    }

    /// Concentric inner radius for a child inset by `padding_px` inside an
    /// outer Modern surface with `outer_radius`.
    pub fn modern_concentric(outer_radius: f32, padding_px: f32) -> f32 {
        (outer_radius - padding_px).max(0.0)
    }

    /// Sidebar rows, rail pills, and compact controls (8px at default 6px).
    pub fn modern_row(&self) -> f32 {
        self.modern_scaled(8.0, 14.0)
    }

    /// Context menus and dropdown surfaces (14px at default 6px).
    pub fn modern_menu(&self) -> f32 {
        self.modern_scaled(14.0, 20.0)
    }

    /// Multi-line toast cards (16px at default 6px).
    pub fn modern_toast(&self) -> f32 {
        self.modern_scaled(16.0, 22.0)
    }

    /// Single-line pill toast cards (20px at default 6px).
    pub fn modern_toast_pill(&self) -> f32 {
        self.modern_scaled(20.0, 26.0)
    }

    /// Command palette surfaces (20px at default 6px).
    pub fn modern_palette(&self) -> f32 {
        self.modern_scaled(20.0, 26.0)
    }

    /// Standard modal and form sheets (22px at default 6px).
    pub fn modern_modal(&self) -> f32 {
        self.modern_scaled(22.0, 28.0)
    }

    /// Compact confirmation alerts (26px at default 6px).
    pub fn modern_confirm(&self) -> f32 {
        self.modern_scaled(26.0, 32.0)
    }

    /// Concentric capsule radius for a button of `height_px`: reaches a full
    /// capsule (`height / 2`) at default `6px` and scales smoothly to `0px`.
    pub fn modern_capsule(&self, height_px: f32) -> f32 {
        let half = (height_px * 0.5).max(0.0);
        self.modern_scaled(half, half)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiSpacing {
    pub one: f32,
    pub two: f32,
    pub three: f32,
    pub icon_gap: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UiDensityProfile {
    Compact,
    Comfortable,
    Spacious,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UiMotionProfile {
    Off,
    Reduced,
    Normal,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiMotion {
    pub enabled: bool,
    pub spatial_enabled: bool,
    pub short_duration_ms: u64,
    pub normal_duration_ms: u64,
    pub long_duration_ms: u64,
}

impl UiMotion {
    pub const fn normal() -> Self {
        Self {
            enabled: true,
            spatial_enabled: true,
            short_duration_ms: 95,
            normal_duration_ms: 160,
            long_duration_ms: 230,
        }
    }

    pub const fn from_profile(profile: UiMotionProfile) -> Self {
        match profile {
            UiMotionProfile::Off => Self {
                enabled: false,
                spatial_enabled: false,
                short_duration_ms: 0,
                normal_duration_ms: 0,
                long_duration_ms: 0,
            },
            UiMotionProfile::Reduced => Self {
                enabled: true,
                spatial_enabled: false,
                short_duration_ms: 80,
                normal_duration_ms: 125,
                long_duration_ms: 170,
            },
            UiMotionProfile::Normal => Self::normal(),
            UiMotionProfile::Fast => Self {
                enabled: true,
                spatial_enabled: true,
                short_duration_ms: 70,
                normal_duration_ms: 115,
                long_duration_ms: 165,
            },
        }
    }

    pub fn scaled_duration_ms(self, baseline_ms: u64) -> u64 {
        if !self.enabled {
            return 0;
        }

        // Existing animations declare their normal-speed duration. Scaling
        // against the normal long duration preserves their relative cadence.
        baseline_ms.saturating_mul(self.long_duration_ms) / Self::normal().long_duration_ms
    }
}

impl UiSpacing {
    pub const fn tauri_default() -> Self {
        Self {
            one: 4.0,
            two: 8.0,
            three: 12.0,
            icon_gap: 8.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UiShellStyle {
    #[default]
    Classic,
    Modern,
}

impl UiShellStyle {
    pub fn is_modern(self) -> bool {
        self == Self::Modern
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeTokens {
    pub terminal: TerminalTheme,
    pub ui: AppUiColors,
    pub metrics: UiMetrics,
    pub radii: UiRadii,
    pub spacing: UiSpacing,
    pub density: UiDensityProfile,
    pub motion: UiMotion,
    pub shell_style: UiShellStyle,
}

impl ThemeTokens {
    pub fn from_builtin(theme: BuiltInTheme) -> Self {
        let mut ui = apply_builtin_ui_overrides(
            if theme.id == "default" {
                "neutral"
            } else {
                theme.id
            },
            derive_ui_colors_from_terminal(theme.terminal),
        );
        if color_contrast_ratio(ui.accent_text, ui.accent) < 4.5 {
            // Built-in themes must provide readable text on accent-filled
            // controls even when their source palette did not define one.
            ui.accent_text = highest_contrast_across(
                [ui.accent],
                [
                    ui.bg,
                    ui.text,
                    theme.terminal.bright_white,
                    theme.terminal.black,
                    0xffffff,
                    0x000000,
                ],
            );
        }
        if color_contrast_ratio(ui.text, ui.bg).min(color_contrast_ratio(ui.text, ui.bg_panel))
            < 4.5
        {
            // Prefer colors already present in the terminal palette before
            // falling back to absolute black or white.
            ui.text = highest_contrast_across(
                [ui.bg, ui.bg_panel],
                [
                    ui.text,
                    ui.text_heading,
                    theme.terminal.bright_white,
                    theme.terminal.black,
                ],
            );
        }
        let surfaces = [ui.bg, ui.bg_panel, ui.bg_card, ui.bg_elevated];
        // Keep muted and secondary copy legible on every panel, card, and floating
        // overlay across all built-in themes without drifting off the palette's hue.
        ui.text_muted = ensure_minimum_contrast_toward(ui.text_muted, &surfaces, ui.text, 3.2);
        ui.text_secondary =
            ensure_minimum_contrast_toward(ui.text_secondary, &surfaces, ui.text, 4.0);
        ui.success = ensure_minimum_contrast(ui.success, ui.bg, 3.0);
        ui.warning = ensure_minimum_contrast(ui.warning, ui.bg, 3.0);
        ui.error = ensure_minimum_contrast(ui.error, ui.bg, 3.0);
        ui.info = ensure_minimum_contrast(ui.info, ui.bg, 3.0);
        let mut tokens = Self {
            terminal: theme.terminal,
            ui,
            metrics: UiMetrics::tauri_default(),
            radii: UiRadii::tauri_default(),
            spacing: UiSpacing::tauri_default(),
            density: UiDensityProfile::Comfortable,
            motion: UiMotion::normal(),
            shell_style: UiShellStyle::Classic,
        };
        tokens.refresh_palette_metrics();
        tokens
    }

    pub fn is_modern_shell(&self) -> bool {
        self.shell_style.is_modern()
    }

    /// Scales a Modern-calibrated corner radius regardless of whether the
    /// current window is in Classic (`radii.md == 6px` at default) or Modern
    /// (`radii.md == 8px` at default), avoiding radius jumps during live previews.
    pub fn modern_scaled_radius(&self, default_px: f32, max_px: f32) -> f32 {
        if self.radii.md <= 0.0 {
            return 0.0;
        }
        let baseline = if self.is_modern_shell() { 8.0 } else { 6.0 };
        ((self.radii.md / baseline) * default_px).min(max_px)
    }

    pub fn apply_shell_style(&mut self, style: UiShellStyle) {
        self.shell_style = style;
        if style.is_modern() {
            // Keep the original tab bar height (34px) when unifying the top
            // titlebar and floating-pill tab bar into one row, and center
            // macOS traffic lights vertically within it.
            let unified_height = self.metrics.tabbar_height;
            self.metrics.titlebar_height = unified_height;
            self.metrics.traffic_light_y =
                ((unified_height - self.metrics.traffic_light_diameter) / 2.0).round();
            // Scale Modern control radii proportionally from the user's
            // `border_radius` (`0..=16px`, calibrated to 4 / 6 / 8 / 12 at default
            // 6px) so every slider position responds smoothly and 0px stays sharp.
            let scale = (self.radii.md / 6.0).max(0.0);
            self.radii.xs = (scale * 4.0).min(10.0);
            self.radii.sm = (scale * 6.0).min(12.0);
            self.radii.md = (scale * 8.0).min(16.0);
            self.radii.lg = (scale * 12.0).min(20.0);
            // Carve an unmistakable surface step between the matte outer chrome
            // (`bg_panel` / `shell_bg`) and the elevated rounded workspace sheet
            // (`bg` / `bg_card`) across all light and dark palettes.
            // Note: `mix(target, base, ratio)` blends `ratio` of `target` over `base`.
            if self.ui.is_light() {
                self.ui.bg_panel = mix(0x181c24, self.ui.bg_panel, 0.045);
                if color_relative_luminance(self.ui.bg_sunken)
                    >= color_relative_luminance(self.ui.bg_panel)
                {
                    self.ui.bg_sunken = mix(0x181c24, self.ui.bg_panel, 0.03);
                }
            } else {
                let outer = mix(0x000000, self.ui.bg_sunken, 0.30);
                let lifted_bg = if self.ui.bg_card != self.ui.bg {
                    mix(self.ui.bg_card, self.ui.bg, 0.45)
                } else {
                    mix(0xffffff, self.ui.bg, 0.04)
                };
                self.ui.bg_panel = outer;
                self.ui.bg = lifted_bg;
                if color_relative_luminance(self.ui.bg_card) <= color_relative_luminance(self.ui.bg)
                {
                    self.ui.bg_card = mix(0xffffff, self.ui.bg, 0.04);
                }
                if color_relative_luminance(self.ui.bg_elevated)
                    <= color_relative_luminance(self.ui.bg_card)
                {
                    self.ui.bg_elevated = mix(0xffffff, self.ui.bg_card, 0.04);
                }
            }
            let surfaces = [
                self.ui.bg,
                self.ui.bg_panel,
                self.ui.bg_card,
                self.ui.bg_elevated,
            ];
            self.ui.text_muted =
                ensure_minimum_contrast_toward(self.ui.text_muted, &surfaces, self.ui.text, 3.2);
            self.ui.text_secondary = ensure_minimum_contrast_toward(
                self.ui.text_secondary,
                &surfaces,
                self.ui.text,
                4.0,
            );
        }
    }

    /// Recompute image-background tint strength after a built-in or custom
    /// palette changes. Light themes retain the Paper Oxide baseline, while
    /// dark palettes need more tint to keep text and surfaces separated from
    /// arbitrary image luminance.
    pub fn refresh_palette_metrics(&mut self) {
        let background_luminance = color_relative_luminance(self.ui.bg);
        let (window, panel, sidebar) = if background_luminance < 0.18 {
            (0.80, 0.84, 0.72)
        } else if background_luminance < 0.55 {
            (0.76, 0.82, 0.70)
        } else {
            // Light surfaces over dark wallpapers turn muddy mid-gray below ~0.75;
            // keep a milky frosted base and brighter elevated cards by default.
            (0.82, 0.90, 0.78)
        };
        self.metrics.window_vibrancy_tint_alpha = window;
        self.metrics.panel_vibrancy_alpha = panel;
        self.metrics.sidebar_vibrancy_alpha = sidebar;
        let terminal_luminance = color_relative_luminance(self.terminal.background);
        self.metrics.terminal_vibrancy_alpha = if terminal_luminance < 0.18 {
            0.94
        } else if terminal_luminance < 0.55 {
            0.93
        } else {
            0.92
        };
    }

    /// Override the base panel/surface opacity used over background media while
    /// preserving a proportional elevation step for cards and nested panels
    /// that tapers cleanly to 0 at full transparency.
    pub fn apply_surface_opacity(&mut self, opacity: f32) {
        let base = opacity.clamp(0.0, 1.0);
        self.metrics.sidebar_vibrancy_alpha = base;
        self.metrics.panel_vibrancy_alpha = (base + base * (1.0 - base) * 0.525).clamp(0.0, 1.0);
    }

    pub fn apply_density(&mut self, density: UiDensityProfile) {
        let scale = match density {
            UiDensityProfile::Compact => 0.82,
            UiDensityProfile::Comfortable => 1.0,
            UiDensityProfile::Spacious => 1.18,
        };
        self.density = density;
        self.spacing = UiSpacing {
            one: scaled_metric(UiSpacing::tauri_default().one, scale),
            two: scaled_metric(UiSpacing::tauri_default().two, scale),
            three: scaled_metric(UiSpacing::tauri_default().three, scale),
            icon_gap: scaled_metric(UiSpacing::tauri_default().icon_gap, scale),
        };
        apply_density_to_metrics(&mut self.metrics, scale);
    }

    pub fn apply_ui_font_scale(&mut self, scale: f32) {
        // Font scaling is independent from density so users can enlarge text
        // without also changing control hitboxes or the application's spacing.
        for value in [
            &mut self.metrics.titlebar_label_font_size,
            &mut self.metrics.tab_font_size,
            &mut self.metrics.sidebar_title_font_size,
            &mut self.metrics.searchbar_font_size,
            &mut self.metrics.empty_sidebar_title_font_size,
            &mut self.metrics.empty_sidebar_subtitle_font_size,
            &mut self.metrics.welcome_wordmark_font_size,
            &mut self.metrics.form_label_font_size,
            &mut self.metrics.form_text_font_size,
            &mut self.metrics.modal_title_font_size,
            &mut self.metrics.modal_description_font_size,
            &mut self.metrics.ui_text_2xs,
            &mut self.metrics.ui_text_xs,
            &mut self.metrics.ui_text_sm,
            &mut self.metrics.ui_text_base,
            &mut self.metrics.ui_text_2xl,
            &mut self.metrics.ui_tooltip_shortcut_font_size,
            &mut self.metrics.markdown_body_font_size,
        ] {
            *value = scaled_metric(*value, scale);
        }
    }

    pub fn apply_motion(&mut self, profile: UiMotionProfile) {
        self.motion = UiMotion::from_profile(profile);
    }
}

fn scaled_metric(value: f32, scale: f32) -> f32 {
    (value * scale * 2.0).round() / 2.0
}

fn apply_density_to_metrics(metrics: &mut UiMetrics, scale: f32) {
    // Density changes spatial rhythm and control hitboxes while preserving the
    // user's font sizes, window bounds, and terminal geometry preferences.
    for value in [
        &mut metrics.tabbar_height,
        &mut metrics.tab_padding_x,
        &mut metrics.tab_gap,
        &mut metrics.new_tab_button_width,
        &mut metrics.new_tab_button_height,
        &mut metrics.activity_icon_size,
        &mut metrics.activity_icon_gap,
        &mut metrics.sidebar_header_height,
        &mut metrics.sidebar_action_size,
        &mut metrics.searchbar_height,
        &mut metrics.search_input_height,
        &mut metrics.modal_header_padding_x,
        &mut metrics.modal_header_padding_y,
        &mut metrics.modal_body_padding,
        &mut metrics.modal_body_gap,
        &mut metrics.modal_section_gap,
        &mut metrics.modal_field_gap,
        &mut metrics.modal_footer_height,
        &mut metrics.modal_footer_padding_x,
        &mut metrics.form_input_height,
        &mut metrics.form_input_padding_x,
        &mut metrics.form_button_height,
        &mut metrics.form_button_padding_x,
        &mut metrics.auth_tab_height,
        &mut metrics.auth_tab_padding,
        &mut metrics.ui_button_sm_height,
        &mut metrics.ui_button_default_height,
        &mut metrics.ui_button_lg_height,
        &mut metrics.ui_button_sm_padding_x,
        &mut metrics.ui_button_default_padding_x,
        &mut metrics.ui_button_lg_padding_x,
        &mut metrics.ui_control_height,
        &mut metrics.ui_control_padding_x,
        &mut metrics.ui_tabs_list_height,
        &mut metrics.ui_tabs_list_padding,
        &mut metrics.ui_tabs_trigger_padding_x,
        &mut metrics.ui_tabs_trigger_padding_y,
        &mut metrics.ui_menu_padding,
        &mut metrics.ui_menu_item_padding_x,
        &mut metrics.ui_menu_item_padding_y,
        &mut metrics.ui_tooltip_padding_x,
        &mut metrics.ui_tooltip_padding_y,
        &mut metrics.ui_toast_padding,
        &mut metrics.ui_command_input_height,
        &mut metrics.ui_command_list_max_height,
        &mut metrics.settings_content_padding,
        &mut metrics.settings_row_gap,
        &mut metrics.settings_page_gap,
        &mut metrics.settings_card_padding,
        &mut metrics.settings_card_gap,
    ] {
        *value = scaled_metric(*value, scale);
    }
}

pub fn theme_by_id(id: &str) -> BuiltInTheme {
    BUILT_IN_THEMES
        .iter()
        .copied()
        .find(|theme| theme.id == id)
        .unwrap_or(DEFAULT_THEME)
}

pub fn default_tokens() -> ThemeTokens {
    ThemeTokens::from_builtin(DEFAULT_THEME)
}

pub fn derive_ui_colors_from_terminal(theme: TerminalTheme) -> AppUiColors {
    let is_light = color_relative_luminance(theme.background) >= 0.55;
    let accent = theme.cursor;
    if is_light {
        // Recess outer chrome (`bg_panel`) below the canvas while lifting cards
        // and floating popovers toward pure white; pure-white terminals stay
        // framed by the recessed shell and card shadows.
        AppUiColors {
            bg: theme.background,
            bg_panel: shift(theme.background, -10),
            bg_card: shift(theme.background, 8),
            bg_hover: shift(theme.background, -14),
            bg_active: shift(theme.background, -22),
            bg_secondary: shift(theme.background, -6),
            bg_elevated: shift(theme.background, 12),
            bg_sunken: shift(theme.background, -14),
            text: theme.foreground,
            text_muted: ensure_minimum_contrast(theme.bright_black, theme.background, 4.5),
            text_secondary: mix(theme.foreground, theme.bright_black, 0.5),
            text_heading: shift(theme.foreground, -10),
            border: shift(theme.background, -28),
            border_strong: mix(accent, theme.foreground, 0.45),
            divider: shift(theme.background, -18),
            accent,
            accent_hover: shift(accent, -18),
            accent_text: highest_contrast_across([accent], [0x111111, 0xffffff]),
            accent_secondary: theme.bright_black,
            success: theme.green,
            warning: theme.yellow,
            error: theme.red,
            info: theme.blue,
        }
    } else {
        // Recess outer shell chrome (`bg_panel`) slightly below the canvas when
        // headroom exists so custom dark themes share the flagship 4-step depth
        // ladder (`bg_panel < bg < bg_card < bg_elevated`), falling back to a
        // gentle upward step only for pitch-black backgrounds.
        let recessed_panel = shift(theme.background, -6);
        let bg_panel = if recessed_panel != theme.background {
            recessed_panel
        } else {
            shift(theme.background, 7)
        };
        let bg_card = shift(theme.background, 12);
        let bg_elevated = shift(theme.background, 20);
        let surfaces = [theme.background, bg_panel, bg_card, bg_elevated];
        AppUiColors {
            bg: theme.background,
            bg_panel,
            bg_card,
            bg_hover: shift(theme.background, 26),
            bg_active: shift(theme.background, 32),
            bg_secondary: shift(theme.background, 6),
            bg_elevated,
            bg_sunken: shift(theme.background, -10),
            text: theme.foreground,
            text_muted: ensure_minimum_contrast_toward(
                theme.bright_black,
                &surfaces,
                theme.foreground,
                3.2,
            ),
            text_secondary: ensure_minimum_contrast_toward(
                mix(theme.foreground, theme.bright_black, 0.55),
                &surfaces,
                theme.foreground,
                4.0,
            ),
            text_heading: shift(theme.foreground, 10),
            border: mix(theme.background, theme.foreground, 0.14),
            border_strong: mix(accent, theme.foreground, 0.45),
            divider: mix(theme.background, theme.foreground, 0.08),
            accent,
            accent_hover: shift(accent, -16),
            accent_text: highest_contrast_across([accent], [0x111111, 0xffffff]),
            accent_secondary: theme.bright_black,
            success: theme.green,
            warning: theme.yellow,
            error: theme.red,
            info: theme.blue,
        }
    }
}

fn shift(hex: u32, amount: i32) -> u32 {
    let r = clamp_channel(((hex >> 16) & 0xff) as i32 + amount);
    let g = clamp_channel(((hex >> 8) & 0xff) as i32 + amount);
    let b = clamp_channel((hex & 0xff) as i32 + amount);
    (r << 16) | (g << 8) | b
}

fn mix(c1: u32, c2: u32, ratio: f32) -> u32 {
    let inverse = 1.0 - ratio;
    let r =
        (((c1 >> 16) & 0xff) as f32 * ratio + ((c2 >> 16) & 0xff) as f32 * inverse).round() as u32;
    let g =
        (((c1 >> 8) & 0xff) as f32 * ratio + ((c2 >> 8) & 0xff) as f32 * inverse).round() as u32;
    let b = ((c1 & 0xff) as f32 * ratio + (c2 & 0xff) as f32 * inverse).round() as u32;
    (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

fn color_relative_luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((color >> shift) & 0xff_u32) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn color_contrast_ratio(foreground: u32, background: u32) -> f32 {
    let foreground = color_relative_luminance(foreground);
    let background = color_relative_luminance(background);
    let (lighter, darker) = if foreground >= background {
        (foreground, background)
    } else {
        (background, foreground)
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn highest_contrast_across<const B: usize, const C: usize>(
    backgrounds: [u32; B],
    candidates: [u32; C],
) -> u32 {
    candidates
        .into_iter()
        .max_by(|left, right| {
            let left_ratio = backgrounds
                .iter()
                .map(|background| color_contrast_ratio(*left, *background))
                .fold(f32::INFINITY, f32::min);
            let right_ratio = backgrounds
                .iter()
                .map(|background| color_contrast_ratio(*right, *background))
                .fold(f32::INFINITY, f32::min);
            left_ratio.total_cmp(&right_ratio)
        })
        .unwrap_or(0xffffff)
}

fn ensure_minimum_contrast(color: u32, background: u32, minimum: f32) -> u32 {
    if color_contrast_ratio(color, background) >= minimum {
        return color;
    }
    let target = highest_contrast_across([background], [0x000000, 0xffffff]);
    for step in 1..=20 {
        let adjusted = mix(target, color, step as f32 / 20.0);
        if color_contrast_ratio(adjusted, background) >= minimum {
            return adjusted;
        }
    }
    target
}

fn ensure_minimum_contrast_toward(
    color: u32,
    backgrounds: &[u32],
    preferred_target: u32,
    minimum: f32,
) -> u32 {
    let min_ratio = |candidate: u32| {
        backgrounds
            .iter()
            .map(|background| color_contrast_ratio(candidate, *background))
            .fold(f32::INFINITY, f32::min)
    };
    if min_ratio(color) >= minimum {
        return color;
    }
    // Blend toward the palette's own text color first so muted copy preserves
    // the theme's hue before falling back to pure black/white.
    for step in 1..=24 {
        let adjusted = mix(preferred_target, color, step as f32 / 24.0);
        if min_ratio(adjusted) >= minimum {
            return adjusted;
        }
    }
    let fallback = backgrounds
        .iter()
        .copied()
        .next()
        .map(|bg| highest_contrast_across([bg], [0x000000, 0xffffff]))
        .unwrap_or(0xffffff);
    for step in 1..=24 {
        let adjusted = mix(fallback, preferred_target, step as f32 / 24.0);
        if min_ratio(adjusted) >= minimum {
            return adjusted;
        }
    }
    fallback
}

fn clamp_channel(value: i32) -> u32 {
    value.clamp(0, 255) as u32
}

include!("generated.rs");
include!("generated_ui.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_font_scale_changes_type_without_changing_spatial_metrics() {
        let mut enlarged = default_tokens();
        let default = default_tokens();
        enlarged.apply_ui_font_scale(18.0 / 14.0);

        assert_eq!(enlarged.metrics.ui_text_sm, 18.0);
        assert!(enlarged.metrics.ui_text_xs > default.metrics.ui_text_xs);
        assert_eq!(
            enlarged.metrics.ui_control_height,
            default.metrics.ui_control_height
        );
        assert_eq!(enlarged.spacing, default.spacing);
    }

    #[test]
    fn every_builtin_theme_preserves_colors_across_density_profiles() {
        for theme in BUILT_IN_THEMES {
            let comfortable = ThemeTokens::from_builtin(*theme);
            let mut compact = comfortable;
            compact.apply_density(UiDensityProfile::Compact);
            let mut spacious = comfortable;
            spacious.apply_density(UiDensityProfile::Spacious);

            assert_eq!(compact.ui, comfortable.ui, "{} compact colors", theme.id);
            assert_eq!(spacious.ui, comfortable.ui, "{} spacious colors", theme.id);
            assert!(
                compact.spacing.two < comfortable.spacing.two,
                "{} spacing",
                theme.id
            );
            assert_eq!(
                compact.metrics.ui_text_sm, comfortable.metrics.ui_text_sm,
                "{} font size",
                theme.id
            );
            assert!(
                compact.metrics.ui_control_height < comfortable.metrics.ui_control_height,
                "{} compact controls",
                theme.id
            );
            assert!(
                spacious.metrics.ui_control_height > comfortable.metrics.ui_control_height,
                "{} spacious controls",
                theme.id
            );
        }
    }

    #[test]
    fn every_builtin_theme_meets_core_text_and_status_contrast() {
        for theme in BUILT_IN_THEMES {
            let ui = ThemeTokens::from_builtin(*theme).ui;
            for (label, foreground, background, minimum) in [
                ("text/background", ui.text, ui.bg, 4.5),
                ("text/panel", ui.text, ui.bg_panel, 4.5),
                ("accent text/accent", ui.accent_text, ui.accent, 4.5),
                ("success/background", ui.success, ui.bg, 3.0),
                ("warning/background", ui.warning, ui.bg, 3.0),
                ("error/background", ui.error, ui.bg, 3.0),
                ("info/background", ui.info, ui.bg, 3.0),
            ] {
                let ratio = color_contrast_ratio(foreground, background);
                assert!(
                    ratio >= minimum,
                    "{} {label} contrast {ratio:.2} is below {minimum:.1}",
                    theme.id
                );
            }
            for (label, background) in [
                ("background", ui.bg),
                ("panel", ui.bg_panel),
                ("card", ui.bg_card),
                ("elevated", ui.bg_elevated),
            ] {
                let ratio = color_contrast_ratio(ui.text_muted, background);
                assert!(
                    ratio >= 3.2,
                    "{} muted/{label} contrast {ratio:.2} is below 3.2",
                    theme.id
                );
            }
            if color_relative_luminance(ui.bg) < 0.55 {
                let card_luma = color_relative_luminance(ui.bg_card);
                let elevated_luma = color_relative_luminance(ui.bg_elevated);
                assert!(
                    elevated_luma > card_luma + 0.002,
                    "{} dark elevated surface ({:#08x}, {elevated_luma:.4}) must rise above card ({:#08x}, {card_luma:.4})",
                    theme.id,
                    ui.bg_elevated,
                    ui.bg_card
                );
            }
            if [
                "oxide",
                "verdigris",
                "silver-oxide",
                "cuprite",
                "chromium-oxide",
                "paper-oxide",
                "code-light",
                "solarized-light",
                "github-light",
                "catppuccin-latte",
                "one-light",
                "tokyo-night-day",
                "gruvbox-light",
                "rose-pine-dawn",
                "nord-light",
                "kanagawa-lotus",
                "porcelain",
                "alabaster",
                "celadon",
                "wisteria",
                "sandstone",
                "shrine-vermilion",
                "nether-cherry",
                "moon-bamboo",
                "scarlet-mist",
                "starlight-forest",
                "subterranean-rose",
                "lotus-night",
                "retro-future",
                "celestial-deck",
                "old-tavern",
                "autumn-shrine",
                "sunflower-garden",
                "cloud-pagoda",
                "lunar-sea",
                "jade-mausoleum",
                "four-seasons",
                "rainbow-cavern",
                "brocade-capital",
                "inverted-castle",
                "obsidian-beast",
                "spring-rice",
                "baka",
                "missing-banquet",
                "weather-rhapsody",
                "unthinkable-iron",
                "mask-masquerade",
                "urban-limbo",
                "antinomy-bloom",
                "sunken-oil",
                "magnetite",
                "cobalt",
                "ochre",
                "azurite",
                "malachite",
                "hematite",
                "bismuth",
            ]
            .contains(&theme.id)
            {
                for (label, foreground, background, minimum) in [
                    ("text/card", ui.text, ui.bg_card, 4.5),
                    ("heading/background", ui.text_heading, ui.bg, 4.5),
                    ("heading/card", ui.text_heading, ui.bg_card, 4.5),
                    ("accent/background", ui.accent, ui.bg, 3.0),
                ] {
                    let ratio = color_contrast_ratio(foreground, background);
                    assert!(
                        ratio >= minimum,
                        "{} {label} contrast {ratio:.2} is below {minimum:.1}",
                        theme.id
                    );
                }
            }

            let mut modern_tokens = ThemeTokens::from_builtin(*theme);
            let base_light = modern_tokens.ui.is_light();
            modern_tokens.apply_shell_style(UiShellStyle::Modern);
            let modern_ui = modern_tokens.ui;
            let modern_bg_luma = color_relative_luminance(modern_ui.bg);
            let modern_panel_luma = color_relative_luminance(modern_ui.bg_panel);
            if base_light {
                assert!(
                    modern_panel_luma >= 0.55 && modern_panel_luma < modern_bg_luma,
                    "{} modern light bg_panel ({:#08x}, {modern_panel_luma:.4}) must stay light and sit below bg ({:#08x}, {modern_bg_luma:.4})",
                    theme.id,
                    modern_ui.bg_panel,
                    modern_ui.bg
                );
            } else {
                let modern_card_luma = color_relative_luminance(modern_ui.bg_card);
                let modern_elevated_luma = color_relative_luminance(modern_ui.bg_elevated);
                assert!(
                    modern_panel_luma < modern_bg_luma
                        && modern_card_luma < 0.55
                        && modern_elevated_luma < 0.55,
                    "{} modern dark surfaces must preserve dark polarity and outer<sheet step (panel={:#08x}, bg={:#08x}, card={:#08x}, elevated={:#08x})",
                    theme.id,
                    modern_ui.bg_panel,
                    modern_ui.bg,
                    modern_ui.bg_card,
                    modern_ui.bg_elevated
                );
            }
        }
    }

    #[test]
    fn motion_profiles_provide_explicit_reduced_and_disabled_timings() {
        let mut tokens = default_tokens();
        tokens.apply_motion(UiMotionProfile::Reduced);
        assert!(tokens.motion.enabled);
        assert!(!tokens.motion.spatial_enabled);
        assert!(tokens.motion.normal_duration_ms < UiMotion::normal().normal_duration_ms);

        tokens.apply_motion(UiMotionProfile::Off);
        assert!(!tokens.motion.enabled);
        assert!(!tokens.motion.spatial_enabled);
        assert_eq!(tokens.motion.long_duration_ms, 0);
        assert_eq!(tokens.motion.scaled_duration_ms(840), 0);

        tokens.apply_motion(UiMotionProfile::Fast);
        assert!(tokens.motion.spatial_enabled);
        assert!(tokens.motion.scaled_duration_ms(840) < 840);
    }

    #[test]
    fn light_terminal_derivation_preserves_distinct_surface_and_border_steps() {
        let mut terminal = DEFAULT_THEME.terminal;
        terminal.background = 0xffffff;
        terminal.foreground = 0x1f2328;
        terminal.cursor = 0x0969da;
        terminal.bright_black = 0x8c959f;

        let derived = derive_ui_colors_from_terminal(terminal);
        assert_ne!(derived.bg, derived.bg_sunken);
        assert_ne!(derived.bg, derived.bg_panel);
        assert_ne!(derived.bg_panel, derived.bg_hover);
        assert_ne!(derived.bg_hover, derived.bg_active);
        assert_ne!(derived.bg, derived.border);
        assert!(color_contrast_ratio(derived.text_muted, derived.bg) >= 4.5);
        assert!(color_contrast_ratio(derived.accent_text, derived.accent) >= 4.5);

        let mut tokens = default_tokens();
        let base_2xs = tokens.metrics.ui_text_2xs;
        tokens.apply_ui_font_scale(18.0 / 14.0);
        assert!(tokens.metrics.ui_text_2xs > base_2xs);

        let dark = theme_by_id("default").terminal;
        let light = theme_by_id("solarized-light").terminal;
        let mid = dark.interpolate(light, 0.5);
        assert_ne!(mid.background, dark.background);
        assert_ne!(mid.background, light.background);
        assert_ne!(mid.red, dark.red);
        assert_ne!(mid.red, light.red);
        assert_eq!(dark.interpolate(light, 1.0).background, light.background);
    }
}
