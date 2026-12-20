//! Browser visibility follows the desktop route table. Only the operations are gated.
use super::*;
use crate::components::SettingsCalloutTone;
use oxideterm_gpui_ui::button::{ButtonOptions, ButtonSize, ButtonVariant, button_with};

pub(super) struct Restriction {
    pub title: &'static str,
    pub reason: &'static str,
}

pub(super) fn restriction(section: SettingsSectionId) -> Option<Restriction> {
    use SettingsSectionId::*;
    let (title, reason) = match section {
        TerminalDisplayCommandMarks => (
            "settings_view.terminal.command_marks",
            "settings_view.web_limits.system",
        ),
        GeneralStartup => (
            "settings_view.general.startup",
            "settings_view.web_limits.desktop",
        ),
        GeneralOfflineMode => (
            "settings_view.general.offline_mode",
            "settings_view.web_limits.desktop",
        ),
        GeneralExternalConnectionUris => (
            "settings_view.general.connection_uri_integration",
            "settings_view.web_limits.desktop",
        ),
        GeneralDataDirectory => (
            "settings_view.general.data_directory",
            "settings_view.web_limits.desktop",
        ),
        GeneralCliCompanion => (
            "settings_view.general.cli_companion",
            "settings_view.web_limits.desktop",
        ),
        PortableRuntime => (
            "settings_view.general.portable_runtime",
            "settings_view.web_limits.desktop",
        ),
        ConnectionsImporters => (
            "settings_view.connections.importers.title",
            "settings_view.web_limits.desktop",
        ),
        TerminalLoggingSession => (
            "settings_view.terminal.session_log_title",
            "settings_view.web_limits.desktop",
        ),
        TerminalLocalShell => (
            "settings_view.local_terminal.shell",
            "settings_view.web_limits.system",
        ),
        TerminalLocalShellProfile => (
            "settings_view.local_terminal.shell_profile",
            "settings_view.web_limits.system",
        ),
        TerminalCommandBarFocusHandoff => (
            "settings_view.terminal.command_bar_focus_handoff",
            "settings_view.web_limits.system",
        ),
        TerminalAwarenessShellIntegration => (
            "settings_view.connections.shell_integration.title",
            "settings_view.web_limits.system",
        ),
        TerminalAwarenessTriggers => (
            "settings_view.terminal.triggers.title",
            "settings_view.web_limits.system",
        ),
        GeneralAppLock => (
            "settings_view.general.app_lock_title",
            "settings_view.web_limits.vault",
        ),
        TerminalLocalPrivilegeCredentials => (
            "settings_view.local_terminal.privilege_credentials",
            "settings_view.web_limits.vault",
        ),
        SshLoginCredentials => (
            "settings_view.ssh_login.title",
            "settings_view.web_limits.vault",
        ),
        PrivilegeCredentials => (
            "settings_view.privilege_credentials.title",
            "settings_view.web_limits.vault",
        ),
        PrivilegeTotp => ("settings_view.totp.title", "settings_view.web_limits.vault"),
        ConnectionsSshKeys => (
            "settings_view.ssh_keys.title",
            "settings_view.web_limits.vault",
        ),
        ConnectionsDefaults => (
            "settings_view.connections.title",
            "settings_view.web_limits.transport",
        ),
        ConnectionsIdleTimeout => (
            "settings_view.connections.idle_timeout.title",
            "settings_view.web_limits.transport",
        ),
        ConnectionsRetention => (
            "sidebar.active_sessions",
            "settings_view.web_limits.transport",
        ),
        ConnectionsReconnect => (
            "settings_view.reconnect.title",
            "settings_view.web_limits.transport",
        ),
        ConnectionsKnownHosts => (
            "settings_view.known_hosts.title",
            "settings_view.web_limits.transport",
        ),
        ConnectionsHostTools => (
            "settings_view.connections.host_tools.title",
            "settings_view.web_limits.transport",
        ),
        TerminalTransferInBand => (
            "settings_view.terminal.in_band_transfer.title",
            "settings_view.web_limits.transport",
        ),
        TerminalTransferXmodem => (
            "settings_view.terminal.xmodem.title",
            "settings_view.web_limits.transport",
        ),
        TerminalTransferKermit => (
            "settings_view.terminal.kermit.title",
            "settings_view.web_limits.transport",
        ),
        NetworkSharedProxy => (
            "settings_view.network.shared_proxy",
            "settings_view.web_limits.browser",
        ),
        NetworkRouting => (
            "settings_view.network.routing",
            "settings_view.web_limits.browser",
        ),
        IdeAgent => (
            "settings_view.ide.agent_title",
            "settings_view.web_limits.agent",
        ),
        IdeAgentPrivacy => (
            "settings_view.ide.agent_transparency_title",
            "settings_view.web_limits.agent",
        ),
        AiToolsToolUse => (
            "settings_view.ai.tool_use",
            "settings_view.web_limits.agent",
        ),
        AiToolsWebSearch => (
            "settings_view.ai.web_title",
            "settings_view.web_limits.agent",
        ),
        AiToolsAgents => (
            "settings_view.ai.conversation_agents",
            "settings_view.web_limits.agent",
        ),
        AiToolsSkills => (
            "settings_view.ai.skills_title",
            "settings_view.web_limits.agent",
        ),
        AiToolsMcpServers => ("settings_view.mcp.title", "settings_view.web_limits.agent"),
        NetworkPublicMcp => (
            "settings_view.network.public_mcp",
            "settings_view.web_limits.agent",
        ),
        DiscoverySources => (
            "settings_view.discovery.title",
            "settings_view.web_limits.agent",
        ),
        ConnectionsGroups => (
            "settings_view.connections.groups.title",
            "settings_view.web_limits.catalog",
        ),
        _ => return None,
    };
    Some(Restriction { title, reason })
}

impl Restriction {
    pub(super) fn render(
        &self,
        c: &SettingsControls<'_>,
        section: SettingsSectionId,
        cx: &App,
    ) -> AnyElement {
        use SettingsSectionId::*;
        let mut locked = c.clone();
        // Keep inaccessible actions out of the host dispatch path, including keyboard activation.
        locked.dispatch = Rc::new(|_, _, cx| cx.stop_propagation());
        let card = match section {
            ConnectionsDefaults
            | ConnectionsIdleTimeout
            | ConnectionsRetention
            | ConnectionsHostTools
            | ConnectionsGroups => locked.connection_preference_card(section, cx),
            GeneralOfflineMode | GeneralExternalConnectionUris => {
                locked.general_preference_section(section, false, cx)
            }
            TerminalTransferInBand
            | TerminalTransferXmodem
            | TerminalTransferKermit
            | TerminalDisplayCommandMarks
            | TerminalLoggingSession => super::pages::terminal_card(&locked, section, false, cx),
            IdeAgent | IdeAgentPrivacy => locked.settings_ide_section(section, false, false, cx),
            AiToolsWebSearch => crate::ai::basic::basic_section(&locked, section, false, cx),
            AiToolsAgents => crate::ai::subagents::render(&locked, false, cx),
            _ => return self.disabled_card(c, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(c.settings_callout(
                SettingsCalloutTone::Info,
                Some("lucide/lock.svg"),
                div().child(c.i18n.t(self.reason)).into_any_element(),
            ))
            .child(
                div()
                    .relative()
                    .opacity(0.65)
                    .child(card)
                    .child(div().absolute().inset_0().occlude()),
            )
            .into_any_element()
    }

    pub(super) fn disabled_card(&self, c: &SettingsControls<'_>, cx: &App) -> AnyElement {
        let disabled = button_with(
            c.tokens,
            c.i18n.t("settings_view.web_limits.unavailable"),
            ButtonOptions {
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                disabled: true,
                ..Default::default()
            },
        );
        c.plain_settings_card(vec![c.setting_row(
            self.title,
            self.reason,
            disabled.into_any_element(),
            cx,
        )])
    }
}

pub(super) fn import_card(
    c: &SettingsControls<'_>,
    import: Option<BrowserAction>,
    cx: &App,
) -> AnyElement {
    let Some(import) = import else {
        return Restriction {
            title: "settings_view.connections.ssh_config.title",
            reason: "settings_view.web_limits.transport",
        }
        .disabled_card(c, cx);
    };
    let button = button_with(
        c.tokens,
        c.i18n.t("layout.empty.import_connections"),
        ButtonOptions {
            variant: ButtonVariant::Outline,
            size: ButtonSize::Sm,
            ..Default::default()
        },
    )
    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
        import(w, cx);
        cx.stop_propagation();
    });
    c.settings_card(
        "settings_view.connections.ssh_config.title",
        "settings_view.web_limits.file_import",
        vec![button.into_any_element()],
    )
}
