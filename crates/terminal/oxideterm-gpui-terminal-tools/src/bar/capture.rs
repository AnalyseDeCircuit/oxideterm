// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{AnyElement, Div, prelude::*, px};
use oxideterm_gpui_terminal::{TerminalSessionLogState, TerminalSessionLogStatus};
use oxideterm_gpui_ui::context_menu::context_menu_event_boundary;
use oxideterm_gpui_ui::dropdown_menu::{
    DropdownMenuItemKind, dropdown_menu_content, dropdown_menu_item, dropdown_menu_separator,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

const TERMINAL_RECORDING_MENU_WIDTH: f32 = 220.0;
// The capture trigger is a 24px button vertically centered inside the 32px command bar
// (4px above the bar bottom), so bottom=32px aligns this menu 4px above the bar top,
// matching TERMINAL_COMMAND_BAR_POPOVER_BOTTOM.
const TERMINAL_RECORDING_MENU_BOTTOM: f32 = 32.0;

#[derive(Clone, Copy)]
pub enum CaptureAction {
    Record,
    SavePending,
    DiscardPending,
    OpenCast,
    StartLog,
    PauseLog,
    ResumeLog,
    StopLog,
    SaveOutput,
    BrowseLogs,
    OpenLog,
    OpenFolder,
}

pub fn capture_menu(
    tokens: &ThemeTokens,
    i18n: &I18n,
    session_log_status: TerminalSessionLogStatus,
    session_log_available: bool,
    recording: bool,
    pending: Option<&str>,
    mut bind: impl FnMut(Div, bool, CaptureAction) -> Div,
) -> AnyElement {
    use CaptureAction::*;
    let save_pending =
        pending.map(|name| format!("{} · {}", i18n.t("terminal.recording.retry_save"), name));
    let start_label = i18n.t("terminal.recording.start");
    let open_label = i18n.t("terminal.recording.open_cast");
    let save_output_label = i18n.t("terminal.session_log.save_output_to_file");
    let browse_logs_label = i18n.t("terminal.session_log.browse_logs");
    let log_labels = match session_log_status.state {
        TerminalSessionLogState::Idle => vec![(i18n.t("terminal.session_log.start"), StartLog)],
        TerminalSessionLogState::Logging => vec![
            (i18n.t("terminal.session_log.pause"), PauseLog),
            (i18n.t("terminal.session_log.stop"), StopLog),
        ],
        TerminalSessionLogState::Paused => vec![
            (i18n.t("terminal.session_log.resume"), ResumeLog),
            (i18n.t("terminal.session_log.stop"), StopLog),
        ],
    };
    let menu_width = oxideterm_gpui_ui::estimate_menu_width(
        tokens,
        TERMINAL_RECORDING_MENU_WIDTH,
        340.0,
        false,
        [
            start_label.as_str(),
            open_label.as_str(),
            save_output_label.as_str(),
            browse_logs_label.as_str(),
        ]
        .into_iter()
        .chain(save_pending.iter().map(String::as_str))
        .chain(log_labels.iter().map(|(label, _)| label.as_str())),
    );
    let menu = context_menu_event_boundary(
        dropdown_menu_content(tokens)
            .absolute()
            .bottom(px(TERMINAL_RECORDING_MENU_BOTTOM))
            .right(px(0.0))
            .w(px(menu_width))
            .occlude(),
    );
    let mut row = |label: String, action: CaptureAction| {
        let disabled = (matches!(action, StartLog) && !session_log_available)
            || (matches!(action, Record) && recording);
        bind(
            dropdown_menu_item(tokens, label, DropdownMenuItemKind::Plain, false, disabled),
            disabled,
            action,
        )
    };
    let mut menu = menu
        .child(row(start_label, Record))
        .child(row(open_label, OpenCast))
        .child(dropdown_menu_separator(tokens));
    if let Some(label) = save_pending {
        menu = menu
            .child(row(label, SavePending))
            .child(row(
                i18n.t("terminal.recording.discard_pending"),
                DiscardPending,
            ))
            .child(dropdown_menu_separator(tokens));
    }
    for (label, action) in log_labels {
        menu = menu.child(row(label, action));
    }
    menu = menu.child(row(save_output_label, SaveOutput));
    menu = menu.child(row(browse_logs_label, BrowseLogs));
    if session_log_status.path.is_some() {
        menu = menu.child(row(i18n.t("terminal.session_log.open_file"), OpenLog));
    }
    let menu = menu.child(row(
        i18n.t("terminal.session_log.open_directory"),
        OpenFolder,
    ));
    oxideterm_gpui_ui::motion::popover_zoom_enter(
        tokens,
        "terminal-capture-menu-motion",
        gpui::div().child(menu),
        -6.0,
        gpui::point(1.0, 0.0),
    )
}
