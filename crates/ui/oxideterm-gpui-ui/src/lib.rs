#![allow(dead_code)]

pub const WORKSPACE_STATUS_BAR_HEIGHT: f32 = 32.0;

pub mod a11y;
pub mod action_row;
pub mod ai;
pub mod app_prompt;
pub mod badge;
pub mod bounds_probe;
pub mod button;
pub mod checkbox;
pub mod choice_dialog;
pub mod color_picker;
pub mod command;
pub mod command_panel;
pub mod confirm;
pub mod context_menu;
pub mod dialog;
pub mod disclosure_motion;
pub mod dropdown_menu;
pub mod entity_row;
pub mod file_icons;
pub mod font_size_hud;
pub mod form_field;
pub mod icons;
pub mod input;
pub mod label;
pub mod menu;
pub mod modal;
pub mod motion;
pub mod privacy;
pub mod progress;
pub mod radio_group;
pub mod scroll;
pub mod search_bar;
pub mod section;
pub mod segmented_control;
pub mod select;
pub mod separator;
pub mod slider;
pub mod state;
pub mod surface;
pub mod switch;
pub mod table;
pub mod tabs;
pub mod text_input;
pub mod text_selection;
pub mod toast;
pub mod toaster;
pub mod tooltip;
pub mod tree;
pub mod typography;
pub mod virtual_list;

pub use a11y::{
    clickable_button_a11y, menu_a11y, menu_item_a11y, slider_a11y, tab_a11y, text_input_a11y,
};
pub use action_row::{ActionSlotRowAlignment, ActionSlotRowOptions, action_slot_row};
pub use badge::{
    IconBadgeMetrics, StatusPillColors, StatusPillOptions, StatusPillSize, StatusTone, icon_badge,
    icon_badge_metrics_from_tokens, protocol_micro_badge, status_pill, status_pill_colors,
    status_pill_element,
};
pub use bounds_probe::BoundsProbe;
pub use button::{
    ActionChipOptions, ActionChipTextTone, ButtonTone, ContextChipOptions, IconButtonOptions,
    SplitFooterButtonOptions, ToolbarButtonIconPosition, ToolbarButtonOptions, action_chip,
    action_chip_foreground, button, button_focus_visible, context_chip, icon_button,
    split_footer_button, tauri_focus_visible_ring, toolbar_button,
};
pub use checkbox::{CheckboxOptions, CheckboxState, checkbox, checkbox_with, checkbox_with_state};
pub use color_picker::{
    COLOR_PICKER_PRESETS, ColorPickerSwatch, color_picker_swatch, format_rgb24_hex,
};
pub use command_panel::{CommandPanelOptions, command_panel, command_panel_body};
pub use confirm::{
    ConfirmDialogAction, ConfirmDialogVariant, ConfirmDialogView, confirm_dialog,
    confirm_dialog_with_focus, confirm_dialog_with_focus_motion,
};
pub use entity_row::{EntityListRowDensity, EntityListRowOptions, entity_list_row};
pub use form_field::form_field;
pub use menu::{estimate_menu_width, estimate_menu_width_with_shortcuts, estimate_text_width};
pub use modal::{
    in_app_frosted_glass_blur, in_app_frosted_glass_enabled, in_app_frosted_glass_opacity,
    modal_body, modal_container, modal_footer, modal_header, modal_overlay,
    set_in_app_frosted_glass_state,
};
pub use privacy::{
    MASKED_ENDPOINT, MASKED_PLACEHOLDER, TerminalRedactionConfig, find_sensitive_spans,
    looks_like_endpoint_or_host, mask_display_name, mask_endpoint, mask_filename,
    mask_if_privacy_display_name, mask_if_privacy_endpoint, mask_if_privacy_text, mask_path,
    mask_path_segment, mask_text_endpoints, privacy_mask_dashboard_names, privacy_mask_local_files,
    privacy_mask_sftp_files, privacy_mode_enabled, privacy_terminal_redaction,
    redact_sensitive_text, set_privacy_mode, set_privacy_surface_options,
    set_privacy_terminal_redaction,
};
pub use scroll::{Scrollable, ScrollableElement, Scrollbar, ScrollbarAxis};
pub use section::{SectionHeaderOptions, page_header, section_header};
pub use segmented_control::{
    SegmentedControlLayout, SegmentedControlMotion, SegmentedControlOptions,
    estimate_segmented_control_width, segmented_control, segmented_control_item,
    segmented_control_item_content, segmented_control_motion,
};
pub use state::{
    UiStateTone, empty_state, error_state, inline_empty_state, loading_state, state_description,
    state_icon_box, state_notice, state_primary_action, state_shell, state_title,
};
pub use surface::{
    CHROME_SEAM_ALPHA, CONTROL_BORDER_ALPHA, CONTROL_HOVER_BORDER_ALPHA, HAIRLINE_DIVIDER_ALPHA,
    MaterialRole, SurfaceChrome, SurfaceKind, SurfaceOptions, SurfacePadding, chrome_seam_color,
    color_for_background, color_for_background_or_alpha, color_with_alpha,
    color_with_background_scaled_alpha, control_border_color, control_field_fill_color,
    control_hover_border_color, control_soft_fill_color, control_soft_hover_color,
    hairline_divider_color, material_surface, modern_control_shadow, modern_pill_shadow,
    modern_popover_border_color, modern_sheet_shadow, opaque_control_surface, scale_alpha_byte,
    semantic_surface, surface_chrome, surface_padding_px, tab_base_background, tab_canvas_surface,
    tauri_card_shadow, tauri_card_surface, tauri_glass_surface_shadow, theme_card_shadow,
    theme_card_surface, theme_card_surface_shadow, theme_glass_card_background_alpha,
    theme_overlay_shadow, theme_overlay_surface_shadow,
};
pub use switch::{SwitchOptions, switch, switch_with};
pub use table::{
    TauriTableCellOptions, TauriTableCellStyle, TauriTableColors, TauriTableMetrics,
    shaped_text_width, tauri_table_cell, tauri_table_checkbox_cell, tauri_table_header,
    tauri_table_row, tauri_table_sort_header, tauri_table_spacer_cell,
};
pub use tabs::{segmented_tab, segmented_tabs};
pub use text_input::{TextInputView, text_input, text_input_anchor_probe};
pub use tree::{TreeBranchMetrics, tree_child};
pub use typography::{
    MonospaceDatumOptions, MonospaceDatumTone, apply_ui_font, css_font_family_head,
    css_font_family_stack, gpui_font_family_name, middle_truncate_text, monospace_datum,
    monospace_datum_color, tabular_nums_features, tauri_cjk_ui_font_family,
    tauri_ui_font_fallbacks, tauri_ui_font_family,
};
pub mod breadcrumb_scroll;
