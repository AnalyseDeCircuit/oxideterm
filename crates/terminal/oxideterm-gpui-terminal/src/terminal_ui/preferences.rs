// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_i18n::I18n;
use oxideterm_settings::{
    CursorStyle as SettingsCursorStyle, PersistedSettings,
    TerminalBellStyle as SettingsTerminalBellStyle,
};
fn terminal_cjk_font_family_preference(family: &str) -> Option<String> {
    let family = family.trim();
    if family.is_empty() {
        None
    } else {
        Some(family.to_string())
    }
}

pub struct TerminalWindowPreferences {
    pub render_policy: EffectiveRenderPolicy,
    pub background: Option<TerminalBackgroundPreferences>,
    pub transparent_background: bool,
    pub workbench_canvas_tint: bool,
    pub theme: TerminalUiTheme,
    pub terminal_encoding: TerminalEncoding,
    pub notice_sink: Arc<dyn Fn(TerminalNotice) + Send + Sync>,
    pub session_log_directory: std::path::PathBuf,
    pub clear_screen_shortcut: Option<String>,
    pub selection_shortcut: String,
    pub select_all_shortcut: Option<String>,
    pub copy_all_shortcut: Option<String>,
}

impl TerminalUiLabels {
    fn shared(i18n: &I18n) -> Arc<Self> {
        // Keep shortcut text and per-connection state outside this locale-only cache.
        // A weak slot releases the translated strings with the last pane.
        thread_local! {
            static LABELS: std::cell::RefCell<Option<(oxideterm_i18n::Locale, std::sync::Weak<TerminalUiLabels>)>> = const { std::cell::RefCell::new(None) };
        }
        LABELS.with_borrow_mut(|slot| {
            if let Some((locale, labels)) = slot
                && *locale == i18n.locale()
                && let Some(labels) = labels.upgrade()
            {
                return labels;
            }
            let labels = Arc::new(Self {
                i18n: i18n.clone(),
                transport_input_full: i18n.t("terminal.transport_input_full"),
                performance_overlay_labels: TerminalPerformanceOverlayLabels {
                    tier_boost: i18n.t("terminal.performance_overlay.tier_boost"),
                    tier_normal: i18n.t("terminal.performance_overlay.tier_normal"),
                    tier_idle: i18n.t("terminal.performance_overlay.tier_idle"),
                    backend_local: i18n.t("terminal.performance_overlay.backend_local"),
                    backend_ssh: i18n.t("terminal.performance_overlay.backend_ssh"),
                    backend_telnet: i18n.t("terminal.performance_overlay.backend_telnet"),
                    backend_mosh: i18n.t("terminal.performance_overlay.backend_mosh"),
                    backend_et: i18n.t("terminal.performance_overlay.backend_et"),
                    backend_serial: i18n.t("terminal.performance_overlay.backend_serial"),
                    backend_ble: i18n.t("terminal.performance_overlay.backend_ble"),
                    backend_container: i18n.t("terminal.performance_overlay.backend_container"),
                    backend_sftp_console: i18n
                        .t("terminal.performance_overlay.backend_sftp_console"),
                    expand: i18n.t("terminal.performance_overlay.expand"),
                    collapse: i18n.t("terminal.performance_overlay.collapse"),
                    copy: i18n.t("terminal.performance_overlay.copy"),
                    copied: i18n.t("terminal.performance_overlay.copied"),
                    section_render: i18n.t("terminal.performance_overlay.section_render"),
                    section_input: i18n.t("terminal.performance_overlay.section_input"),
                    section_io: i18n.t("terminal.performance_overlay.section_io"),
                    section_activity: i18n.t("terminal.performance_overlay.section_activity"),
                    frame: i18n.t("terminal.performance_overlay.frame"),
                    snapshot: i18n.t("terminal.performance_overlay.snapshot"),
                    layout: i18n.t("terminal.performance_overlay.layout"),
                    paint: i18n.t("terminal.performance_overlay.paint"),
                    cache_hit: i18n.t("terminal.performance_overlay.cache_hit"),
                    scrollback: i18n.t("terminal.performance_overlay.scrollback"),
                    memory: i18n.t("terminal.performance_overlay.memory"),
                    writes_per_sec: i18n.t("terminal.performance_overlay.writes_per_sec"),
                    pending: i18n.t("terminal.performance_overlay.pending"),
                    drained: i18n.t("terminal.performance_overlay.drained"),
                    max_chunk: i18n.t("terminal.performance_overlay.max_chunk"),
                    drain: i18n.t("terminal.performance_overlay.drain"),
                    drain_p95: i18n.t("terminal.performance_overlay.drain_p95"),
                    processing: i18n.t("terminal.performance_overlay.processing"),
                    lock_wait: i18n.t("terminal.performance_overlay.lock_wait"),
                    scroll_snapshot: i18n.t("terminal.performance_overlay.scroll_snapshot"),
                    search: i18n.t("terminal.performance_overlay.search"),
                    image_prepare: i18n.t("terminal.performance_overlay.image_prepare"),
                    lines_unit: i18n.t("terminal.performance_overlay.lines_unit"),
                },
                paste_labels: TerminalPasteLabels {
                    edit_title: i18n.t("terminal.paste.edit_title"),
                    strip_fence: i18n.t("terminal.paste.strip_fence"),
                    send_by_line: i18n.t("terminal.paste.send_by_line"),
                    stop_sending: i18n.t("terminal.paste.stop_sending"),
                    interrupted: i18n.t("terminal.paste.interrupted"),
                    undo: i18n.t("terminal.paste.undo"),
                    redo: i18n.t("terminal.paste.redo"),
                    editor_menu: oxideterm_gpui_editor::EditorContextMenuLabels {
                        copy: i18n.t("menu.copy"),
                        cut: i18n.t("fileManager.cut"),
                        paste: i18n.t("menu.paste"),
                        select_all: i18n.t("fileManager.selectAll"),
                    },
                    cancel: i18n.t("terminal.paste.cancel"),
                    paste: i18n.t("terminal.paste.paste"),
                },
                kitty_file_transmission_labels: TerminalKittyFileTransmissionLabels {
                    title: i18n.t("terminal.kitty_file_transmission.title"),
                    description: i18n.t("terminal.kitty_file_transmission.description"),
                    cancel: i18n.t("terminal.kitty_file_transmission.cancel"),
                    allow: i18n.t("terminal.kitty_file_transmission.allow"),
                    allowed_title: i18n.t("terminal.kitty_file_transmission.allowed_title"),
                    allowed_description: i18n
                        .t("terminal.kitty_file_transmission.allowed_description"),
                    failed_title: i18n.t("terminal.kitty_file_transmission.failed_title"),
                    failed_description: i18n
                        .t("terminal.kitty_file_transmission.failed_description"),
                },
                modem_labels: TerminalModemLabels {
                    binary_transfer: i18n.t("terminal.modem.binary_transfer"),
                    xmodem_upload: i18n.t("terminal.modem.xmodem_upload"),
                    xmodem_receive: i18n.t("terminal.modem.xmodem_receive"),
                    ymodem_upload: i18n.t("terminal.modem.ymodem_upload"),
                    ymodem_receive: i18n.t("terminal.modem.ymodem_receive"),
                    zmodem_upload: i18n.t("terminal.modem.zmodem_upload"),
                    zmodem_receive: i18n.t("terminal.modem.zmodem_receive"),
                    kermit_upload: i18n.t("terminal.modem.kermit_upload"),
                    kermit_receive: i18n.t("terminal.modem.kermit_receive"),
                    timeout: i18n.t("terminal.modem.timeout"),
                    protocol_error: i18n.t("terminal.modem.protocol_error"),
                    file_error: i18n.t("terminal.modem.file_error"),
                    file_too_large: i18n.t("terminal.modem.file_too_large"),
                    buffer_overflow: i18n.t("terminal.modem.buffer_overflow"),
                    remote_skipped: i18n.t("terminal.modem.remote_skipped"),
                    worker_stopped: i18n.t("terminal.modem.worker_stopped"),
                },
                serial_control_labels: TerminalSerialControlLabels {
                    serial: i18n.t("terminal.serial_control.serial"),
                    ble: i18n.t("modals.new_connection.transport_ble"),
                    connected: i18n.t("terminal.serial_control.connected"),
                    connecting: i18n.t("common.status_connecting"),
                    disconnected: i18n.t("terminal.serial_control.disconnected"),
                    closed: i18n.t("terminal.serial_control.closed"),
                    port_available: i18n.t("terminal.serial_control.port_available"),
                    port_missing: i18n.t("terminal.serial_control.port_missing"),
                    port_unknown: i18n.t("terminal.serial_control.port_unknown"),
                    refresh: i18n.t("terminal.serial_control.refresh"),
                    send_break: i18n.t("terminal.serial_control.send_break"),
                    dtr: i18n.t("terminal.serial_control.dtr"),
                    rts: i18n.t("terminal.serial_control.rts"),
                    on: i18n.t("terminal.serial_control.on"),
                    off: i18n.t("terminal.serial_control.off"),
                    flow_none: i18n.t("terminal.serial_control.flow_none"),
                    flow_software: i18n.t("terminal.serial_control.flow_software"),
                    flow_hardware: i18n.t("terminal.serial_control.flow_hardware"),
                    send_mode: i18n.t("terminal.serial_control.send_mode"),
                    display_mode: i18n.t("terminal.serial_control.display_mode"),
                    line_ending: i18n.t("terminal.serial_control.line_ending"),
                    output_line_ending: i18n.t("terminal.serial_control.output_line_ending"),
                    local_echo: i18n.t("terminal.serial_control.local_echo"),
                    text_mode: i18n.t("terminal.serial_control.text_mode"),
                    hex_mode: i18n.t("terminal.serial_control.hex_mode"),
                    mixed_mode: i18n.t("terminal.serial_control.mixed_mode"),
                    line_ending_lf: i18n.t("terminal.serial_control.line_ending_lf"),
                    line_ending_crlf: i18n.t("terminal.serial_control.line_ending_crlf"),
                    line_ending_cr: i18n.t("terminal.serial_control.line_ending_cr"),
                    line_ending_none: i18n.t("terminal.serial_control.line_ending_none"),
                    encoding: i18n.t("terminal.command_selection.encoding_submenu"),
                },
                tmux_labels: TerminalTmuxLabels {
                    tmux: i18n.t("terminal.tmux.tmux"),
                    initializing: i18n.t("terminal.tmux.initializing"),
                    previous_window: i18n.t("terminal.tmux.previous_window"),
                    next_window: i18n.t("terminal.tmux.next_window"),
                    new_session: i18n.t("terminal.tmux.new_session"),
                    close_session: i18n.t("terminal.tmux.close_session"),
                    new_window: i18n.t("terminal.tmux.new_window"),
                    split_horizontal: i18n.t("terminal.tmux.split_horizontal"),
                    split_vertical: i18n.t("terminal.tmux.split_vertical"),
                    close_pane: i18n.t("terminal.tmux.close_pane"),
                    close_window: i18n.t("terminal.tmux.close_window"),
                    detach: i18n.t("terminal.tmux.detach"),
                    resize_left: i18n.t("terminal.tmux.resize_left"),
                    resize_right: i18n.t("terminal.tmux.resize_right"),
                    resize_up: i18n.t("terminal.tmux.resize_up"),
                    resize_down: i18n.t("terminal.tmux.resize_down"),
                    cancel_mode: i18n.t("terminal.tmux.cancel_mode"),
                    command_failed: i18n.t("terminal.tmux.command_failed"),
                    rename_session: i18n.t("terminal.tmux.rename_session"),
                    rename_window: i18n.t("terminal.tmux.rename_window"),
                    command: i18n.t("terminal.tmux.command"),
                    command_prompt: i18n.t("terminal.tmux.command_prompt"),
                    command_placeholder: i18n.t("terminal.tmux.command_placeholder"),
                    name_placeholder: i18n.t("terminal.tmux.name_placeholder"),
                    confirm: i18n.t("terminal.tmux.confirm"),
                    cancel: i18n.t("terminal.tmux.cancel"),
                },
                session_log_labels: TerminalSessionLogLabels {
                    start_failed: i18n.t("terminal.session_log.start_failed"),
                    write_failed: i18n.t("terminal.session_log.write_failed"),
                },
                trzsz_labels: TerminalTrzszLabels {
                    select_upload_directory_title: i18n
                        .t("terminal.trzsz.select_upload_directory_title"),
                    select_upload_directory_description: i18n
                        .t("terminal.trzsz.select_upload_directory_description"),
                    select_upload_files_title: i18n.t("terminal.trzsz.select_upload_files_title"),
                    select_upload_files_description: i18n
                        .t("terminal.trzsz.select_upload_files_description"),
                    select_download_directory_title: i18n
                        .t("terminal.trzsz.select_download_directory_title"),
                    select_download_directory_description: i18n
                        .t("terminal.trzsz.select_download_directory_description"),
                    cancelled_title: i18n.t("terminal.trzsz.cancelled_title"),
                    cancelled_description: i18n.t("terminal.trzsz.cancelled_description"),
                    completed_title: i18n.t("terminal.trzsz.completed_title"),
                    completed_description: i18n.t("terminal.trzsz.completed_description"),
                    failed_title: i18n.t("terminal.trzsz.failed_title"),
                    failed_description: i18n.t("terminal.trzsz.failed_description"),
                    connection_lost_title: i18n.t("terminal.trzsz.connection_lost_title"),
                    connection_lost_description: i18n
                        .t("terminal.trzsz.connection_lost_description"),
                    partial_cleanup_title: i18n.t("terminal.trzsz.partial_cleanup_title"),
                    partial_cleanup_description: i18n
                        .t("terminal.trzsz.partial_cleanup_description"),
                    version_mismatch_title: i18n.t("terminal.trzsz.version_mismatch_title"),
                    version_mismatch_description: i18n
                        .t("terminal.trzsz.version_mismatch_description"),
                    path_invalid_title: i18n.t("terminal.trzsz.path_invalid_title"),
                    path_invalid_description: i18n.t("terminal.trzsz.path_invalid_description"),
                    symlink_not_supported_title: i18n
                        .t("terminal.trzsz.symlink_not_supported_title"),
                    symlink_not_supported_description: i18n
                        .t("terminal.trzsz.symlink_not_supported_description"),
                    conflict_detected_title: i18n.t("terminal.trzsz.conflict_detected_title"),
                    conflict_detected_description: i18n
                        .t("terminal.trzsz.conflict_detected_description"),
                    directory_not_allowed_title: i18n
                        .t("terminal.trzsz.directory_not_allowed_title"),
                    directory_not_allowed_description: i18n
                        .t("terminal.trzsz.directory_not_allowed_description"),
                    max_file_count_title: i18n.t("terminal.trzsz.max_file_count_title"),
                    max_file_count_description: i18n.t("terminal.trzsz.max_file_count_description"),
                    max_total_bytes_title: i18n.t("terminal.trzsz.max_total_bytes_title"),
                    max_total_bytes_description: i18n
                        .t("terminal.trzsz.max_total_bytes_description"),
                    disabled_title: i18n.t("terminal.trzsz.disabled_title"),
                    disabled_description: i18n.t("terminal.trzsz.disabled_description"),
                },
                drop_fallback_labels: TerminalDropFallbackLabels {
                    confirm_title: i18n.t("terminal.drop_fallback.confirm_title"),
                    confirm_description: i18n.t("terminal.drop_fallback.confirm_description"),
                    confirm_action: i18n.t("terminal.drop_fallback.confirm_action"),
                    cancel: i18n.t("terminal.drop_fallback.cancel"),
                    directory_unsupported: i18n.t("terminal.drop_fallback.directory_unsupported"),
                    single_file_only: i18n.t("terminal.drop_fallback.single_file_only"),
                    terminal_busy: i18n.t("terminal.drop_fallback.terminal_busy"),
                    trzsz_disabled: i18n.t("terminal.drop_fallback.trzsz_disabled"),
                    handshake_timeout: i18n.t("terminal.drop_fallback.handshake_timeout"),
                    write_failed: i18n.t("terminal.drop_fallback.write_failed"),
                },
            });
            *slot = Some((i18n.locale(), Arc::downgrade(&labels)));
            labels
        })
    }
}

impl TerminalUiPreferences {
    pub fn trzsz_policy_from_settings(
        settings: &PersistedSettings,
    ) -> Option<oxideterm_terminal::TrzszTransferPolicy> {
        let in_band_transfer = &settings.terminal.in_band_transfer;

        (in_band_transfer.enabled && in_band_transfer.provider == "trzsz").then(|| {
            oxideterm_terminal::TrzszTransferPolicy {
                allow_directory: in_band_transfer.allow_directory,
                max_chunk_bytes: in_band_transfer.max_chunk_bytes.max(1) as usize,
                max_file_count: in_band_transfer.max_file_count.max(1) as usize,
                max_total_bytes: in_band_transfer.max_total_bytes.max(1) as u64,
            }
        })
    }

    pub fn from_settings(
        settings: &PersistedSettings,
        i18n: &I18n,
        window: TerminalWindowPreferences,
    ) -> Self {
        let TerminalWindowPreferences {
            render_policy,
            background,
            transparent_background,
            workbench_canvas_tint,
            theme,
            terminal_encoding,
            notice_sink,
            session_log_directory,
            clear_screen_shortcut,
            selection_shortcut,
            select_all_shortcut,
            copy_all_shortcut,
        } = window;
        let terminal = &settings.terminal;
        let trzsz_policy = Self::trzsz_policy_from_settings(settings);
        let session_log_settings = &terminal.session_log;
        TerminalUiPreferences {
            labels: TerminalUiLabels::shared(i18n),
            processing_failed_message: i18n.t("terminal.processing_failed"),
            function_key_prompt: [
                i18n.t("terminal.function_key_confirm"),
                i18n.t("common.cancel"),
                i18n.t("terminal.function_key_send"),
            ],
            reconnect_label: i18n.t("sessions.actions.reconnect"),
            reconnect_hint: i18n.t("terminal.reconnect_hint"),
            archive_link_hint: i18n.t("terminal.archive.open_hint"),
            archive_link_modifier_hint: i18n.t("terminal.archive.open_modifier_hint"),
            reconnecting_label: i18n.t("connections.monitor.reconnecting"),
            font_family: terminal
                .font_family
                .terminal_family_name(&terminal.custom_font_family),
            cjk_font_family: terminal_cjk_font_family_preference(&terminal.cjk_font_family),
            font_ligatures: terminal.font_ligatures,
            font_size: terminal.font_size as f32,
            font_weight: terminal.font_weight as f32,
            character_spacing: terminal.character_spacing as f32,
            line_height: terminal.line_height as f32,
            padding_horizontal: terminal.padding_horizontal as f32,
            padding_vertical: terminal.padding_vertical as f32,
            cursor_shape: match terminal.cursor_style {
                SettingsCursorStyle::Block => TerminalCursorShape::Block,
                SettingsCursorStyle::Underline => TerminalCursorShape::Underline,
                SettingsCursorStyle::Bar => TerminalCursorShape::Bar,
            },
            cursor_blink: terminal.cursor_blink,
            cursor_trail: terminal.cursor_trail.clone(),
            scrollback_lines: terminal.scrollback.clamp(
                oxideterm_settings::TERMINAL_SCROLLBACK_MIN,
                oxideterm_settings::TERMINAL_SCROLLBACK_MAX,
            ) as usize,
            smooth_scroll: terminal.smooth_scroll,
            optical_bloom: terminal.optical_bloom,
            crt_effect: terminal.crt_effect,
            bell_style: match terminal.bell_style {
                SettingsTerminalBellStyle::Off => TerminalBellStyle::Off,
                SettingsTerminalBellStyle::SoftFlash => TerminalBellStyle::SoftFlash,
                SettingsTerminalBellStyle::EdgeGlow => TerminalBellStyle::EdgeGlow,
                SettingsTerminalBellStyle::CursorPulse => TerminalBellStyle::CursorPulse,
                SettingsTerminalBellStyle::HeaderStrip => TerminalBellStyle::HeaderStrip,
            },
            bell_policy: TerminalBellPolicy::Inherit,
            paste_protection: terminal.paste_protection,
            smart_copy: terminal.smart_copy,
            osc52_clipboard: terminal.osc52_clipboard,
            osc52_clipboard_read: terminal.osc52_clipboard_read,
            osc_png_read: terminal.osc_png_read,
            osc_png_write: terminal.osc_png_write,
            local_resume: terminal.local_resume,
            copy_on_select: terminal.copy_on_select,
            middle_click_paste: terminal.middle_click_paste,
            right_click_action: terminal.right_click_action(),
            open_links_with_modifier: terminal.open_links_with_modifier,
            detect_file_paths_as_links: terminal.detect_file_paths_as_links,
            timestamp_hover: terminal.timestamp_hover,
            timestamp_precision: terminal.timestamp_precision,
            semantic_coloring: terminal.semantic_coloring,
            selection_highlighting: terminal.selection_highlighting,
            semantic_scheme: TerminalSemanticSchemeSource::new(
                terminal.semantic_scheme,
                terminal.active_custom_semantic_scheme(),
            ),
            semantic_shell: SemanticShellDialect::Auto,
            application_mouse_first: terminal.application_mouse_first,
            selection_requires_shift: terminal.selection_requires_shift,
            free_type_mode: terminal.free_type_mode,
            autosuggest_enabled: terminal.autosuggest.enabled,
            ssh_client_side_history_fallback: terminal.autosuggest.ssh_client_side_history_fallback,
            backspace_sequence: terminal.backspace_sequence,
            delete_sequence: terminal.delete_sequence,
            bidi_enabled: terminal.unicode.bidi_enabled,
            unicode_width_policy: match terminal.unicode.width_mode {
                oxideterm_settings::TerminalUnicodeWidthMode::Auto => {
                    oxideterm_terminal::UnicodeWidthPolicy::Auto
                }
                oxideterm_settings::TerminalUnicodeWidthMode::Codepoint => {
                    oxideterm_terminal::UnicodeWidthPolicy::Codepoint
                }
                oxideterm_settings::TerminalUnicodeWidthMode::Grapheme => {
                    oxideterm_terminal::UnicodeWidthPolicy::Grapheme
                }
            },
            current_directory_awareness_enabled: terminal.command_bar.current_directory_awareness,
            command_bar_enabled: terminal.command_bar.enabled,
            command_marks_enabled: terminal.command_marks.enabled,
            command_folding_enabled: terminal.command_marks.folding_enabled,
            command_marks_user_input_observed: terminal.command_marks.user_input_observed,
            auto_detect_command_boundaries: terminal.command_marks.auto_detect_command_boundaries,
            command_marks_show_hover_actions: terminal.command_marks.show_hover_actions,
            command_marks_show_outline: terminal.command_marks.show_command_outline,
            command_history: SharedTerminalCommandHistory::default(),
            terminal_encoding,
            emulation_mode: oxideterm_terminal::TerminalEmulationMode::Auto,
            term_type: None,
            show_performance_overlay: terminal.show_fps_overlay,
            render_policy,
            background,
            transparent_background,
            workbench_canvas_tint,
            autosuggest_labels: TerminalAutosuggestLabels {
                selection_shortcut: Some(selection_shortcut),
                history_source: i18n.t("terminal.command_bar.source_history"),
                quick_command_source: i18n.t("terminal.command_bar.source_quick_command"),
                navigation_hint: i18n.t("terminal.autosuggest.navigation_hint"),
                dismiss_hint: i18n.t("terminal.autosuggest.dismiss_hint"),
            },
            command_selection_labels: TerminalCommandSelectionLabels {
                actions: i18n.t("terminal.command_selection.actions"),
                open_link: i18n.t("terminal.command_selection.open_link"),
                copy: i18n.t("terminal.command_selection.copy"),
                copy_redacted: i18n.t("terminal.command_selection.copy_redacted"),
                select_all: i18n.t("settings_view.keybindings.actions.terminal.selectAll"),
                select_all_shortcut,
                copy_all: i18n.t("settings_view.keybindings.actions.terminal.copyAll"),
                copy_all_shortcut,
                copy_title: i18n.t("terminal.command_selection.copy_title"),
                copied: i18n.t("terminal.command_selection.copied"),
                no_output: i18n.t("terminal.command_selection.no_output"),
                copy_failed: i18n.t("terminal.command_selection.copy_failed"),
                copy_command: i18n.t("terminal.command_selection.copy_command"),
                copy_command_and_output: i18n
                    .t("terminal.command_selection.copy_command_and_output"),
                copy_options: i18n.t("terminal.command_selection.copy_options"),
                shell_ide: i18n.t("terminal.shell_ide.convert"),
                shell_ide_preparing: i18n.t("terminal.shell_ide.preparing"),
                send_to_ai: i18n.t("terminal.command_selection.send_to_ai"),
                fill_command_bar: i18n.t("terminal.command_selection.fill_command_bar"),
                insert_selection_into_command: i18n
                    .t("terminal.command_selection.insert_selection_into_command"),
                replace_command_with_selection: i18n
                    .t("terminal.command_selection.replace_command_with_selection"),
                find: i18n.t("terminal.command_selection.find"),
                manage_triggers: i18n.t("terminal.command_selection.manage_triggers"),
                select_command: i18n.t("terminal.command_selection.select_command"),
                collapse_output: i18n.t("terminal.command_selection.collapse_output"),
                expand_output: i18n.t("terminal.command_selection.expand_output"),
                folded_exit_code: i18n.t("terminal.command_selection.folded_exit_code"),
                previous_command: i18n.t("terminal.command_selection.previous_command"),
                next_command: i18n.t("terminal.command_selection.next_command"),
                clear_screen: i18n.t("terminal.command_selection.clear_screen"),
                clear_screen_shortcut,
                long_line_view: i18n.t("terminal.long_line_view.menu"),
                toggle_command_bar: i18n.t("terminal.command_selection.toggle_command_bar"),
                save_output_to_file: i18n.t("terminal.session_log.save_output_to_file"),
                copy_edit_submenu: i18n.t("terminal.command_selection.copy_edit_submenu"),
                commands_submenu: i18n.t("terminal.command_selection.commands_submenu"),
                session_view_submenu: i18n.t("terminal.command_selection.session_view_submenu"),
                encoding_hint_detected: i18n.t("terminal.encoding_hint.detected"),
                encoding_hint_dismiss: i18n.t("window_controls.close"),
            },
            control_bar_expand_label: i18n.t("terminal.control_bar.show_controls"),
            control_bar_collapse_label: i18n.t("terminal.control_bar.hide_controls"),
            session_log_options: Some(TerminalSessionLogOptions {
                directory: session_log_directory,
                directory_template: session_log_settings.directory_template.clone(),
                include_control_sequences: session_log_settings.include_control_sequences,
                retention_days: session_log_settings.retention_days.max(0) as u64,
                allow_retention_cleanup: session_log_settings.directory_cleanup_safe,
                // Zero is the explicit unlimited setting; positive values keep a byte boundary.
                max_file_bytes: u64::try_from(session_log_settings.max_file_size_mib)
                    .ok()
                    .filter(|size_mib| *size_mib > 0)
                    .map(|size_mib| size_mib.saturating_mul(1024 * 1024)),
                size_limit_policy: session_log_settings.size_limit_policy,
                file_name_template: session_log_settings.file_name_template.clone(),
                content_template: session_log_settings.content_template.clone(),
                file_mode: session_log_settings.file_mode,
                context: TerminalSessionLogContext::default(),
            }),
            session_log_automatic: session_log_settings.automatic,
            notice_sink: Some(notice_sink),
            highlight_rules: terminal_highlight_rules(terminal.effective_highlight_rules()),
            trzsz_policy,
            xmodem_block_size: terminal.xmodem_block_size,
            kermit: terminal.kermit.clone(),
            theme,
        }
    }
}
