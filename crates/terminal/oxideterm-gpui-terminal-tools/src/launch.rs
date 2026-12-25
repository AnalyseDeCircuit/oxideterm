// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_connections::{
    ConnectionTerminalBellPolicy, ConnectionTerminalEmulationMode, ConnectionTerminalOptions,
    ConnectionTerminalSessionLogPolicy, normalize_terminal_type,
};
use oxideterm_gpui_terminal::{
    SharedTerminalCommandHistory, TerminalBellPolicy, TerminalSemanticSchemeSource,
    TerminalSessionLogContext, TerminalUiPreferenceOverrides, TerminalUiPreferences,
    terminal_highlight_rules,
};
use oxideterm_session_adapter::{
    terminal_backspace_sequence_from_connection, terminal_delete_sequence_from_connection,
    terminal_encoding_from_connection,
};
use oxideterm_workspace::TabKind;

pub fn terminal_preference_overrides(
    options: ConnectionTerminalOptions,
    terminal_settings: &oxideterm_settings::TerminalSettings,
) -> TerminalUiPreferenceOverrides {
    let semantic_scheme_id = options.semantic_scheme.clone();
    let semantic_scheme = options.semantic_scheme.as_deref().and_then(|id| match id {
        "balanced" => Some(TerminalSemanticSchemeSource::new(
            oxideterm_settings::TerminalSemanticScheme::Balanced,
            None,
        )),
        "conservative" => Some(TerminalSemanticSchemeSource::new(
            oxideterm_settings::TerminalSemanticScheme::Conservative,
            None,
        )),
        custom_id => terminal_settings
            .custom_semantic_schemes
            .iter()
            .find(|scheme| scheme.id == custom_id)
            .map(|scheme| {
                TerminalSemanticSchemeSource::new(
                    oxideterm_settings::TerminalSemanticScheme::Balanced,
                    Some(scheme),
                )
            }),
    });
    let highlight_rule_set = options
        .highlight_rule_set
        .as_deref()
        .and_then(|id| terminal_settings.highlight_rule_set(id));
    let highlight_rule_set_id = highlight_rule_set.map(|rule_set| rule_set.id.clone());
    let highlight_rules =
        highlight_rule_set.map(|rule_set| terminal_highlight_rules(&rule_set.rules));
    TerminalUiPreferenceOverrides {
        terminal_encoding: options.encoding.map(terminal_encoding_from_connection),
        emulation_mode: options.emulation_mode.map(|mode| match mode {
            ConnectionTerminalEmulationMode::Xterm => {
                oxideterm_terminal::TerminalEmulationMode::Xterm
            }
            ConnectionTerminalEmulationMode::Vt320 => {
                oxideterm_terminal::TerminalEmulationMode::Vt320
            }
            ConnectionTerminalEmulationMode::Vt220 => {
                oxideterm_terminal::TerminalEmulationMode::Vt220
            }
            ConnectionTerminalEmulationMode::Vt100 => {
                oxideterm_terminal::TerminalEmulationMode::Vt100
            }
            ConnectionTerminalEmulationMode::Vt52 => {
                oxideterm_terminal::TerminalEmulationMode::Vt52
            }
        }),
        term_type: normalize_terminal_type(options.term_type.as_deref()),
        backspace_sequence: options
            .backspace_sequence
            .map(terminal_backspace_sequence_from_connection),
        delete_sequence: options
            .delete_sequence
            .map(terminal_delete_sequence_from_connection),
        semantic_scheme,
        semantic_scheme_id,
        highlight_rules,
        highlight_rule_set_id,
        semantic_shell: None,
        local_shell_id: None,
        session_log_available: match options.session_log_policy {
            ConnectionTerminalSessionLogPolicy::Disabled => Some(false),
            ConnectionTerminalSessionLogPolicy::Automatic
            | ConnectionTerminalSessionLogPolicy::Manual => Some(true),
            ConnectionTerminalSessionLogPolicy::Inherit => None,
        },
        session_log_automatic: match options.session_log_policy {
            ConnectionTerminalSessionLogPolicy::Disabled => Some(false),
            ConnectionTerminalSessionLogPolicy::Automatic => Some(true),
            ConnectionTerminalSessionLogPolicy::Manual => Some(false),
            ConnectionTerminalSessionLogPolicy::Inherit => None,
        },
        session_log_context: None,
        bell_policy: Some(match options.bell_policy {
            ConnectionTerminalBellPolicy::Inherit => TerminalBellPolicy::Inherit,
            ConnectionTerminalBellPolicy::Silent => TerminalBellPolicy::Silent,
            ConnectionTerminalBellPolicy::TabHighlight => TerminalBellPolicy::TabHighlight,
            ConnectionTerminalBellPolicy::SoftFlash => TerminalBellPolicy::SoftFlash,
            ConnectionTerminalBellPolicy::EdgeGlow => TerminalBellPolicy::EdgeGlow,
            ConnectionTerminalBellPolicy::CursorPulse => TerminalBellPolicy::CursorPulse,
            ConnectionTerminalBellPolicy::HeaderStrip => TerminalBellPolicy::HeaderStrip,
        }),
    }
}

#[derive(Clone, Copy)]
pub enum StandaloneTransport<'a> {
    Telnet(&'a str),
    Container(&'a str),
    Serial(&'a str),
    Ble(&'a str),
    Mosh,
    Et,
}
impl StandaloneTransport<'_> {
    pub fn tab_kind(self) -> TabKind {
        match self {
            Self::Mosh => TabKind::MoshTerminal,
            Self::Et => TabKind::EtTerminal,
            _ => TabKind::LocalTerminal,
        }
    }
    pub fn marks_manual_session(self) -> bool {
        matches!(self, Self::Container(_) | Self::Serial(_) | Self::Ble(_))
    }
    pub fn configure(
        self,
        title: &str,
        options: ConnectionTerminalOptions,
        settings: &oxideterm_settings::TerminalSettings,
        mut preferences: TerminalUiPreferences,
    ) -> (TerminalUiPreferences, TerminalUiPreferenceOverrides) {
        let (protocol, host) = match self {
            Self::Telnet(h) => ("telnet", h),
            Self::Container(h) => ("container-exec", h),
            Self::Serial(h) => ("serial", h),
            Self::Ble(h) => ("ble", h),
            Self::Mosh => ("mosh", ""),
            Self::Et => ("et", ""),
        };
        let mut overrides = terminal_preference_overrides(options, settings);
        overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.to_owned(),
            host: host.to_owned(),
            username: String::new(),
            protocol: protocol.to_owned(),
        });
        // Device and container panes use local visuals, never local shell history.
        if matches!(self.tab_kind(), TabKind::LocalTerminal) {
            preferences.command_history = SharedTerminalCommandHistory::default();
        }
        overrides.apply_to(&mut preferences);
        (preferences, overrides)
    }
}
