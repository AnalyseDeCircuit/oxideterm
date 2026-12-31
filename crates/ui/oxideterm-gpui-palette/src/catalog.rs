// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_connections::{ConnectionStore, SshConfigHost};
use oxideterm_gpui_connections::{
    icons::SessionIcon,
    session_manager::{SessionManagerDisplayItem, saved_session_manager_items},
};
use oxideterm_gpui_shell::palette::{
    PaletteResults, Source, catalog as palette_catalog,
    model::{PaletteIconAppearance, resolve_command_palette_selected_index},
};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_i18n::I18n;
use oxideterm_ssh_launch::{format_user_host_port_target, parse_explicit_user_host_port_target};
use oxideterm_workspace::{Tab, TabKind, parse_command_palette_query};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
fn parse_palette_hex_color(raw: Option<&str>) -> Option<u32> {
    let trimmed = raw?.trim().strip_prefix('#')?;
    if trimmed.len() == 6 {
        u32::from_str_radix(trimmed, 16).ok()
    } else {
        None
    }
}

fn connection_icon_for_palette(
    item: &SessionManagerDisplayItem,
    fallback: LucideIcon,
) -> (LucideIcon, Option<PaletteIconAppearance>) {
    let (icon, artwork_path, artwork_dark_tint, artwork_aspect) = match item.icon() {
        SessionIcon::Lucide(lucide) => (lucide, None, None, None),
        SessionIcon::Distro(distro) => (
            fallback,
            Some(distro.path),
            distro.dark_tint,
            distro.viewbox_aspect,
        ),
    };
    let color = parse_palette_hex_color(item.icon_color());
    let background = parse_palette_hex_color(item.icon_background_color());
    let appearance = (artwork_path.is_some() || color.is_some() || background.is_some()).then_some(
        PaletteIconAppearance {
            artwork_path,
            artwork_dark_tint,
            artwork_aspect,
            color,
            background,
        },
    );
    (icon, appearance)
}

fn revision(input: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    input.hash(&mut h);
    h.finish()
}
fn quick_command_category_lucide_icon(
    icon: oxideterm_quick_commands::QuickCommandIcon,
) -> LucideIcon {
    match icon {
        oxideterm_quick_commands::QuickCommandIcon::Terminal => LucideIcon::Terminal,
        oxideterm_quick_commands::QuickCommandIcon::Server => LucideIcon::Server,
        oxideterm_quick_commands::QuickCommandIcon::Folder => LucideIcon::Folder,
        oxideterm_quick_commands::QuickCommandIcon::Docker => LucideIcon::Server,
        oxideterm_quick_commands::QuickCommandIcon::Zap => LucideIcon::Zap,
    }
}

type CommandSpec = palette_catalog::CommandSpec<PaletteAction>;
pub struct Catalog<'a> {
    pub i18n: &'a I18n,
    pub tabs: &'a [Tab],
    pub active_tab_id: Option<TabId>,
    pub sftp_console_enabled: bool,
    pub auto_load_hosts: bool,
    pub sftp_disabled: bool,
    pub kermit_available: bool,
    pub quick_commands: &'a oxideterm_gpui_quick_commands::QuickCommandsState,
    pub target: Option<oxideterm_quick_commands::QuickCommandTargetContext>,
    pub shortcut: &'a dyn Fn(&str) -> Option<String>,
    pub plugin_shortcut: &'a dyn Fn(
        &oxideterm_plugin_registry::NativePluginRuntimeKeybindingContribution,
    ) -> Option<String>,
}
impl Catalog<'_> {
    #[allow(clippy::too_many_arguments)]
    pub fn rank(
        &self,
        model: &CommandPaletteEntity,
        settings: &std::sync::Arc<oxideterm_settings::PersistedSettings>,
        store: &ConnectionStore,
        tunnels: Option<std::sync::Arc<oxideterm_forwarding::SavedForwardStore>>,
        discovery: &[std::sync::Arc<oxideterm_discovery::CatalogEntry>],
        discovery_revision: u64,
        registry: &std::sync::Arc<oxideterm_plugin_registry::NativePluginRegistry>,
        tab_revision: impl FnOnce() -> u64,
    ) -> Rc<PaletteResults<PaletteAction>> {
        let (mode, query) = parse_command_palette_query(model.query());
        let mut directory = model.provider.directory.borrow_mut();
        let locale = self.i18n.locale();
        let privacy = oxideterm_gpui_ui::privacy_mode_enabled();
        if Source::Commands.includes(mode) {
            let bindings_revision = model.provider.bindings.get(settings, || {
                let mut h = DefaultHasher::new();
                for pair in &settings.keybindings.overrides {
                    pair.hash(&mut h);
                }
                h.finish()
            });
            let key = revision((
                locale,
                bindings_revision,
                self.sftp_console_enabled,
                self.kermit_available,
                self.sftp_disabled,
            ));
            directory.update(Source::Commands, key, true, || {
                self.command_palette_command_items()
            });
            directory.update(Source::Help, key, true, || {
                self.command_palette_help_items()
            });
            let plugins = registry.contributions();
            let plugin_revision = model.provider.plugins.get(registry, || {
                let mut h = DefaultHasher::new();
                for c in &plugins.api_commands {
                    (&c.plugin_id, &c.plugin_name, &c.command).hash(&mut h);
                }
                for c in &plugins.runtime_commands {
                    (
                        &c.plugin_id,
                        &c.plugin_name,
                        &c.registration_id,
                        &c.command,
                        &c.label,
                        &c.shortcut,
                    )
                        .hash(&mut h);
                }
                for c in &plugins.runtime_keybindings {
                    (
                        &c.plugin_id,
                        &c.plugin_name,
                        &c.registration_id,
                        &c.command,
                        &c.label,
                        &c.keybinding,
                        &c.normalized_keybinding,
                    )
                        .hash(&mut h);
                }
                for c in &plugins.terminal_shortcuts {
                    (
                        &c.plugin_id,
                        &c.plugin_name,
                        &c.definition.command,
                        &c.definition.key,
                    )
                        .hash(&mut h);
                }
                h.finish()
            });
            directory.update(
                Source::Plugins,
                revision((key, plugin_revision)),
                true,
                || self.command_palette_plugin_items(plugins),
            );
        }
        if Source::Quick.includes(mode) {
            let key = revision((
                locale,
                self.quick_commands.palette_revision(self.target.as_ref()),
                self.target.is_none()
                    && mode == oxideterm_workspace::CommandPaletteMode::QuickCommands,
            ));
            directory.update(Source::Quick, key, true, || {
                self.command_palette_quick_command_items(mode)
            });
        }
        if Source::Sessions.includes(mode) {
            let key = revision((self.active_tab_id, locale, privacy, tab_revision()));
            directory.update(Source::Sessions, key, true, || {
                self.command_palette_session_items()
            });
        }
        if Source::Saved.includes(mode) {
            let search = !query.is_empty();
            let key = revision((
                store.catalog_revision(),
                tunnels.as_ref().map(|t| t.revision()),
                privacy,
            ));
            directory.update(Source::Saved, key, search, || {
                Self::command_palette_connection_items(
                    store,
                    tunnels.map(|t| t.load_saved_tunnels()).unwrap_or_default(),
                    search,
                )
            });
            let key = revision((
                locale,
                privacy,
                self.auto_load_hosts,
                model.provider.hosts_revision,
            ));
            directory.update(Source::Aliases, key, search, || {
                ssh_config_rows(
                    self.i18n,
                    self.auto_load_hosts,
                    &model.ssh_config_hosts(),
                    search,
                )
            });
            directory.update(
                Source::Discovery,
                revision((privacy, discovery_revision)),
                search,
                || Self::command_palette_discovery_items(discovery, search),
            );
        }
        directory.rank(
            mode,
            &query,
            model.query_revision(),
            &settings.command_palette_mru,
            || self.quick_connect_item(&query),
        )
    }

    fn quick_connect_item(&self, query: &str) -> Option<PaletteItem> {
        if query.is_empty() || query.contains(char::is_whitespace) {
            return None;
        }
        if let Some(profile) = RemoteDesktopConnectionProfile::parse_quick_connect(query) {
            let target = profile.quick_connect_target();
            return Some(PaletteItem {
                id: format!("quick_remote_desktop:{target}"),
                label: self.quick_connect_label(&target),
                section: PaletteSection::QuickConnect,
                icon: LucideIcon::Monitor,
                icon_appearance: None,
                detail: None,
                shortcut: None,
                count: None,
                active: false,
                value: format!("quick_remote_desktop {target}"),
                action: PaletteAction::OpenRemoteDesktopConnection(profile),
                disabled: false,
            });
        }
        if let Some((username, host, port)) = parse_explicit_user_host_port_target(query) {
            let target = format_user_host_port_target(&username, &host, port);
            return Some(PaletteItem {
                id: "quick_connect".to_string(),
                label: self.quick_connect_label(&target),
                section: PaletteSection::QuickConnect,
                icon: LucideIcon::Zap,
                icon_appearance: None,
                detail: None,
                shortcut: None,
                count: None,
                active: false,
                value: format!("quick_connect {target}"),
                action: PaletteAction::QuickConnectHost {
                    username,
                    host,
                    port,
                },
                disabled: false,
            });
        }
        None
    }

    fn command_palette_command_items(&self) -> Vec<PaletteItem> {
        let sftp_console_enabled = self.sftp_console_enabled;
        let kermit_available = self.kermit_available;
        command_palette_specs()
            .into_iter()
            .filter(|spec| match spec.action {
                PaletteAction::OpenSftpConsole => sftp_console_enabled,
                PaletteAction::KermitUpload | PaletteAction::KermitReceive => kermit_available,
                _ => true,
            })
            .map(|spec| self.command_palette_spec_item(spec, PaletteSection::Commands))
            .collect()
    }

    fn command_palette_quick_command_items(
        &self,
        mode: oxideterm_workspace::CommandPaletteMode,
    ) -> Vec<PaletteItem> {
        let target = &self.target;
        // Only surface disabled quick commands when the user explicitly enters `!` mode
        // outside a terminal tab so global search on non-terminal views stays clean.
        if target.is_none() && mode != oxideterm_workspace::CommandPaletteMode::QuickCommands {
            return Vec::new();
        }
        let store = self.quick_commands;
        let categories_by_id = store
            .categories
            .iter()
            .map(|category| {
                (
                    category.id.as_str(),
                    (category.name.as_str(), category.icon),
                )
            })
            .collect::<HashMap<_, _>>();
        let text_only_badge = self.i18n.t("terminal.quick_commands.text_only_badge");
        let matcher = oxideterm_quick_commands::QuickCommandMatcher::new(target.as_ref());
        store
            .commands
            .iter()
            .filter(|command| target.is_none() || matcher.allows(command))
            .map(|command| {
                let (category_name, icon) = categories_by_id
                    .get(command.category.as_str())
                    .copied()
                    .map(|(name, icon)| (name, quick_command_category_lucide_icon(icon)))
                    .unwrap_or(("", LucideIcon::Terminal));
                let detail = command
                    .command
                    .replace("\r\n", " ")
                    .replace(['\r', '\n'], " ");
                let value = format!(
                    "{} {} {} {}",
                    command.name,
                    category_name,
                    command.description.as_deref().unwrap_or_default(),
                    detail
                );
                PaletteItem {
                    id: format!("quick_command:{}", command.id),
                    label: command.name.clone(),
                    section: PaletteSection::QuickCommands,
                    icon,
                    icon_appearance: None,
                    detail: Some(detail),
                    shortcut: None,
                    count: (!command.send_enter).then(|| text_only_badge.clone()),
                    active: false,
                    value,
                    action: PaletteAction::RunQuickCommand(command.id.clone()),
                    disabled: target.is_none(),
                }
            })
            .collect()
    }

    fn command_palette_help_items(&self) -> Vec<PaletteItem> {
        help_palette_specs()
            .into_iter()
            .map(|spec| self.command_palette_spec_item(spec, PaletteSection::Help))
            .collect()
    }

    fn command_palette_spec_item(&self, spec: CommandSpec, section: PaletteSection) -> PaletteItem {
        let label = self.i18n.t(spec.label_key);
        let shortcut = spec.shortcut_action.and_then(self.shortcut);
        PaletteItem {
            id: spec.id.to_string(),
            label: label.clone(),
            section,
            icon: spec.icon,
            icon_appearance: None,
            detail: None,
            shortcut,
            count: None,
            active: false,
            value: format!("{} {}", label, spec.id),
            disabled: matches!(
                spec.action,
                PaletteAction::OpenSftp | PaletteAction::OpenSftpConsole
            ) && self.sftp_disabled,
            action: spec.action,
        }
    }

    fn command_palette_session_items(&self) -> Vec<PaletteItem> {
        let active_tab_id = self.active_tab_id;
        self.tabs
            .iter()
            .map(|tab| {
                let detail = match tab.kind {
                    TabKind::Workspace => self.i18n.t("tabbar.workspace"),
                    TabKind::LocalTerminal => self.i18n.t("layout.empty.new_local_terminal"),
                    TabKind::SshTerminal => self.i18n.t("command_palette.session_ssh_terminal"),
                    TabKind::MoshTerminal => self.i18n.t("terminal.typeMosh"),
                    TabKind::EtTerminal => self.i18n.t("terminal.typeEt"),
                    TabKind::Settings => self.i18n.t("settings_view.title"),
                    TabKind::Onboarding => self.i18n.t("onboarding.welcome"),
                    TabKind::SessionManager => self.i18n.t("sidebar.panels.saved_connections"),
                    TabKind::Runtime => self.i18n.t("sidebar.panels.runtime"),
                    TabKind::ConnectionPool => self.i18n.t("sidebar.panels.runtime_overview"),
                    TabKind::Topology => self.i18n.t("topology.title"),
                    TabKind::NotificationCenter => self.i18n.t("sidebar.panels.notifications"),
                    TabKind::PluginManager => self.i18n.t("plugin.manager_title"),
                    TabKind::Plugin { .. } => self.i18n.t("sidebar.panels.plugins"),
                    TabKind::CloudSync => self.i18n.t("plugin.cloud_sync.panel_title"),
                    TabKind::Knowledge => self.i18n.t("sidebar.panels.knowledge"),
                    TabKind::Sqlite => self.i18n.t("sqlite.tab_title"),
                    TabKind::RemoteDesktop => {
                        self.i18n.t("settings_view.terminal.bg_tab_remote_desktop")
                    }
                    TabKind::Forwards => self.i18n.t("sidebar.panels.forwarding"),
                    TabKind::Sftp => self.i18n.t("sidebar.panels.sftp"),
                    TabKind::Ide => self.i18n.t("settings_view.tabs.ide"),
                    TabKind::FileManager => self.i18n.t("settings_view.help.category_file_manager"),
                    TabKind::Graphics => self.i18n.t("settings_view.tabs.graphics"),
                };
                PaletteItem {
                    id: format!("session:{}", tab.id.0),
                    label: if oxideterm_gpui_ui::privacy_mode_enabled() {
                        oxideterm_gpui_ui::mask_text_endpoints(&tab.title)
                    } else {
                        tab.title.clone()
                    },
                    section: PaletteSection::Sessions,
                    icon: tab_kind_icon(&tab.kind),
                    icon_appearance: None,
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: active_tab_id == Some(tab.id),
                    value: tab.title.clone(),
                    action: PaletteAction::ActivateTab(tab.id),
                    disabled: false,
                }
            })
            .collect()
    }

    fn command_palette_connection_items(
        store: &ConnectionStore,
        tunnels: Vec<oxideterm_forwarding::PersistedForward>,
        search: bool,
    ) -> Vec<PaletteItem> {
        saved_session_manager_items(store, tunnels)
            .into_iter()
            .filter_map(|item| {
                let (prefix, icon, type_badge): (&str, LucideIcon, String) = match &item {
                    SessionManagerDisplayItem::Connection(_) => {
                        ("conn", LucideIcon::Server, "SSH".to_owned())
                    }
                    SessionManagerDisplayItem::LocalTerminal(_) => {
                        ("local-profile", LucideIcon::Terminal, "Local".to_owned())
                    }
                    SessionManagerDisplayItem::Tunnel(_) => {
                        ("tunnel", LucideIcon::Network, "Tunnel".to_owned())
                    }
                    SessionManagerDisplayItem::Plugin(_) => {
                        ("plugin-profile", LucideIcon::Puzzle, "Plugin".to_owned())
                    }
                    SessionManagerDisplayItem::Serial(_) => {
                        ("serial-profile", LucideIcon::Radio, "Serial".to_owned())
                    }
                    SessionManagerDisplayItem::Container(_) => (
                        "container-profile",
                        LucideIcon::Docker,
                        "Container".to_owned(),
                    ),
                    SessionManagerDisplayItem::Sqlite(_) => {
                        ("sqlite-profile", LucideIcon::Database, "SQLite".to_owned())
                    }
                    SessionManagerDisplayItem::Ble(_) => {
                        ("ble-profile", LucideIcon::Bluetooth, "BLE".to_owned())
                    }
                    SessionManagerDisplayItem::Telnet(_) => {
                        ("telnet-profile", LucideIcon::Terminal, "Telnet".to_owned())
                    }
                    SessionManagerDisplayItem::Ftp(_) => (
                        "ftp-profile",
                        LucideIcon::FolderSync,
                        item.protocol_badge()?,
                    ),
                    SessionManagerDisplayItem::Mosh(_) => {
                        ("mosh-profile", LucideIcon::Wifi, "Mosh".to_owned())
                    }
                    SessionManagerDisplayItem::Et(_) => {
                        ("et-profile", LucideIcon::Wifi, "ET".to_owned())
                    }
                    SessionManagerDisplayItem::StandaloneSftp(_) => {
                        ("sftp-profile", LucideIcon::FolderSync, "SFTP".to_owned())
                    }
                    SessionManagerDisplayItem::RemoteDesktop(profile) => (
                        "remote-desktop-profile",
                        LucideIcon::Monitor,
                        profile.protocol.provider_id().to_uppercase(),
                    ),
                    SessionManagerDisplayItem::SshConfig(_) => (
                        "ssh-config",
                        LucideIcon::FileTerminal,
                        "SSH Config".to_owned(),
                    ),
                    SessionManagerDisplayItem::Discovery(_) => return None,
                };
                let privacy_mode = oxideterm_gpui_ui::privacy_mode_enabled();
                let (mut label, mut detail, action) = match &item {
                    SessionManagerDisplayItem::Connection(conn) => {
                        let label = command_palette_connection_label(
                            &conn.name,
                            &conn.username,
                            &conn.host,
                        );
                        let mut detail = command_palette_connection_detail(
                            &conn.name,
                            &conn.username,
                            &conn.host,
                            conn.port,
                        );
                        if privacy_mode {
                            detail = oxideterm_gpui_ui::mask_endpoint(&detail);
                        }
                        for tag in &conn.tags {
                            if !tag.is_empty() {
                                detail.push(' ');
                                detail.push_str(tag);
                            }
                        }
                        (
                            if privacy_mode {
                                oxideterm_gpui_ui::mask_display_name(&label, Some(&conn.host))
                            } else {
                                label
                            },
                            detail,
                            PaletteAction::OpenSavedConnection(conn.id.clone()),
                        )
                    }
                    SessionManagerDisplayItem::LocalTerminal(profile) => (
                        profile.name.clone(),
                        {
                            let raw = format!(
                                "{} {}",
                                profile.shell_id.as_deref().unwrap_or_default(),
                                profile.cwd.as_deref().unwrap_or_default()
                            )
                            .trim()
                            .to_string();
                            if privacy_mode && profile.cwd.is_some() {
                                oxideterm_gpui_ui::mask_endpoint(&raw)
                            } else {
                                raw
                            }
                        },
                        PaletteAction::OpenSavedLocalTerminal(profile.id.clone()),
                    ),
                    _ => {
                        let raw_subtitle = item.subtitle();
                        let subtitle = if privacy_mode {
                            oxideterm_gpui_ui::mask_endpoint(&raw_subtitle)
                        } else {
                            raw_subtitle
                        };
                        let detail = subtitle;
                        let label = if item.name().trim().is_empty() {
                            detail.clone()
                        } else if privacy_mode {
                            oxideterm_gpui_ui::mask_display_name(item.name(), None)
                        } else {
                            item.name().to_string()
                        };
                        (
                            label,
                            detail,
                            PaletteAction::OpenSavedProfile(item.open_target()),
                        )
                    }
                };
                if privacy_mode {
                    label = oxideterm_gpui_ui::mask_text_endpoints(&label);
                }
                if let Some(group) = item.group().filter(|group| !group.is_empty()) {
                    if !detail.is_empty() {
                        detail.push(' ');
                    }
                    detail.push_str(group);
                }
                let (icon, icon_appearance) = connection_icon_for_palette(&item, icon);
                Some(PaletteItem {
                    id: format!("{prefix}:{}", item.id()),
                    label,
                    section: PaletteSection::Connections,
                    icon,
                    icon_appearance,
                    detail: Some(if privacy_mode {
                        oxideterm_gpui_ui::mask_text_endpoints(&detail)
                    } else {
                        detail
                    }),
                    shortcut: None,
                    count: Some(type_badge),
                    active: false,
                    value: if search {
                        item.search_text()
                    } else {
                        String::new()
                    },
                    action,
                    disabled: false,
                })
            })
            .collect()
    }

    fn command_palette_discovery_items(
        entries: &[std::sync::Arc<oxideterm_discovery::CatalogEntry>],
        search: bool,
    ) -> Vec<PaletteItem> {
        entries
            .iter()
            .map(|entry| {
                let detail = entry.display_detail();
                let mut value = String::new();
                if search {
                    value = format!("{} {}", entry.label, detail);
                    oxideterm_connections::append_pinyin_search_channels(
                        &mut value,
                        [entry.label.as_str(), detail.as_str()],
                    );
                }
                let privacy = oxideterm_gpui_ui::privacy_mode_enabled();
                let detail = if privacy {
                    oxideterm_gpui_ui::mask_endpoint(&detail)
                } else {
                    detail
                };
                PaletteItem {
                    id: entry.row_id.clone(),
                    label: if privacy {
                        oxideterm_gpui_ui::mask_display_name(&entry.label, None)
                    } else {
                        entry.label.clone()
                    },
                    section: PaletteSection::Discovery,
                    icon: LucideIcon::FileTerminal,
                    icon_appearance: None,
                    value,
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: false,
                    action: PaletteAction::OpenSavedProfile(SessionManagerOpenTarget::Discovery(
                        entry.key(),
                    )),
                    disabled: false,
                }
            })
            .collect()
    }

    fn command_palette_plugin_items(
        &self,
        contributions: &oxideterm_plugin_registry::NativePluginContributionStore,
    ) -> Vec<PaletteItem> {
        let mut items = Vec::new();
        items.extend(contributions.api_commands.iter().map(|command| {
            // Phase 2 mirrors Tauri command registry visibility without
            // executing handlers before the native runtime bridge exists.
            PaletteItem {
                id: format!("plugin-command:{}:{}", command.plugin_id, command.command),
                label: format!("{}: {}", command.plugin_name, command.command),
                section: PaletteSection::Plugins,
                icon: LucideIcon::Puzzle,
                icon_appearance: None,
                detail: Some(self.i18n.t("plugin.command_runtime_pending")),
                shortcut: None,
                count: None,
                active: false,
                value: format!(
                    "{} {} {}",
                    command.plugin_name, command.plugin_id, command.command
                ),
                action: PaletteAction::PluginCommandPending,
                disabled: true,
            }
        }));
        items.extend(contributions.runtime_commands.iter().map(|command| {
            // Tauri registerCommand installs a command palette entry backed by
            // a plugin handler. Native dispatches the same command id through
            // the process runtime RPC boundary instead of running JS handlers.
            PaletteItem {
                id: format!(
                    "plugin-runtime-command:{}:{}",
                    command.plugin_id, command.registration_id
                ),
                label: format!("{}: {}", command.plugin_name, command.label),
                section: PaletteSection::Plugins,
                icon: LucideIcon::Puzzle,
                icon_appearance: None,
                detail: Some(self.i18n.t("plugin.command_detail")),
                shortcut: command.shortcut.clone(),
                count: None,
                active: false,
                value: format!(
                    "{} {} {} {}",
                    command.plugin_name, command.plugin_id, command.command, command.label
                ),
                action: PaletteAction::RuntimePluginCommand {
                    plugin_id: command.plugin_id.clone(),
                    command: command.command.clone(),
                },
                disabled: false,
            }
        }));
        items.extend(contributions.runtime_keybindings.iter().map(|keybinding| {
            // Tauri registerKeybinding stores a key combo plus handler. Native
            // keeps the keybinding as host-owned metadata and dispatches the
            // associated command through the same runtime RPC path as commands.
            PaletteItem {
                id: format!(
                    "plugin-runtime-keybinding:{}:{}",
                    keybinding.plugin_id, keybinding.registration_id
                ),
                label: format!("{}: {}", keybinding.plugin_name, keybinding.label),
                section: PaletteSection::Plugins,
                icon: LucideIcon::Keyboard,
                icon_appearance: None,
                detail: Some(self.i18n.t("plugin.keybinding_detail")),
                shortcut: (self.plugin_shortcut)(keybinding),
                count: None,
                active: false,
                value: format!(
                    "{} {} {} {}",
                    keybinding.plugin_name,
                    keybinding.plugin_id,
                    keybinding.command,
                    keybinding.keybinding
                ),
                action: PaletteAction::RuntimePluginCommand {
                    plugin_id: keybinding.plugin_id.clone(),
                    command: keybinding.command.clone(),
                },
                disabled: false,
            }
        }));
        items.extend(
            contributions
                .terminal_shortcuts
                .iter()
                .map(|shortcut| PaletteItem {
                    id: format!(
                        "plugin-shortcut:{}:{}",
                        shortcut.plugin_id, shortcut.definition.command
                    ),
                    label: format!("{}: {}", shortcut.plugin_name, shortcut.definition.command),
                    section: PaletteSection::Plugins,
                    icon: LucideIcon::Keyboard,
                    icon_appearance: None,
                    detail: Some(self.i18n.t("plugin.terminal_shortcut_pending")),
                    shortcut: Some(shortcut.definition.key.clone()),
                    count: None,
                    active: false,
                    value: format!(
                        "{} {} {} {}",
                        shortcut.plugin_name,
                        shortcut.plugin_id,
                        shortcut.definition.command,
                        shortcut.definition.key
                    ),
                    action: PaletteAction::PluginCommandPending,
                    disabled: true,
                }),
        );
        items
    }

    fn quick_connect_label(&self, target: &str) -> String {
        let display = if oxideterm_gpui_ui::privacy_mode_enabled() {
            oxideterm_gpui_ui::mask_endpoint(target)
        } else {
            target.to_owned()
        };
        format!(
            "{}: {display}",
            self.i18n.t("command_palette.quick_connect")
        )
    }
}
pub fn ssh_config_items(
    i18n: &I18n,
    auto_load: bool,
    ssh_config_hosts: &[SshConfigHost],
) -> Vec<PaletteItem> {
    ssh_config_rows(i18n, auto_load, ssh_config_hosts, true)
}
fn ssh_config_rows(
    i18n: &I18n,
    auto_load: bool,
    ssh_config_hosts: &[SshConfigHost],
    search: bool,
) -> Vec<PaletteItem> {
    if !auto_load {
        return Vec::new();
    }
    ssh_config_hosts
        .iter()
        .filter(|host| !host.already_imported)
        .map(|host| {
            let alias = host.alias.clone();
            let hostname = host.hostname.as_deref().unwrap_or(&host.alias);
            let user = host.user.as_deref().unwrap_or_default();
            let port = host.port.unwrap_or(22);
            let detail = if user.is_empty() {
                format!("{hostname}:{port}")
            } else {
                format!("{user}@{hostname}:{port}")
            };
            let detail = format!("{} {detail}", i18n.t("command_palette.ssh_config_source"));
            let mut value = String::new();
            if search {
                value = format!("{alias} {detail}");
                oxideterm_connections::append_pinyin_search_channels(&mut value, [alias.as_str()]);
            }
            let privacy = oxideterm_gpui_ui::privacy_mode_enabled();
            let detail = if privacy {
                format!(
                    "{} {}",
                    i18n.t("command_palette.ssh_config_source"),
                    oxideterm_gpui_ui::mask_endpoint(hostname)
                )
            } else {
                detail
            };
            PaletteItem {
                id: format!("ssh-config:{alias}"),
                label: if privacy {
                    oxideterm_gpui_ui::mask_display_name(&alias, Some(hostname))
                } else {
                    alias.clone()
                },
                section: PaletteSection::Connections,
                icon: LucideIcon::FileTerminal,
                icon_appearance: None,
                detail: Some(detail),
                shortcut: None,
                count: Some("SSH Config".to_owned()),
                active: false,
                value,
                action: PaletteAction::QuickConnectAlias(alias),
                disabled: false,
            }
        })
        .collect()
}

pub fn preview_selected(ranked_items: &[RankedItem], selected: Option<usize>) -> bool {
    let selected_index = resolve_command_palette_selected_index(ranked_items, selected);
    let selected_connection = selected_index
        .and_then(|index| ranked_items.get(index))
        .filter(|ranked| {
            if ranked.item.section == PaletteSection::Discovery {
                return true;
            }
            matches!(
                ranked.item.action,
                PaletteAction::OpenSavedConnection(_)
                    | PaletteAction::OpenSavedProfile(_)
                    | PaletteAction::RunQuickCommand(_)
            ) && (ranked.item.label.chars().count() > 40
                || ranked
                    .item
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.chars().count() > 56))
        })
        .map(|ranked| &ranked.item);
    selected_connection.is_some()
}
fn command_palette_connection_label(name: &str, username: &str, host: &str) -> String {
    if name.is_empty() {
        format!("{username}@{host}")
    } else {
        name.to_string()
    }
}

fn command_palette_connection_detail(name: &str, username: &str, host: &str, port: u16) -> String {
    if name.is_empty() {
        format!(":{port}")
    } else {
        format!("{username}@{host}:{port}")
    }
}

fn tab_kind_icon(kind: &TabKind) -> LucideIcon {
    match kind {
        TabKind::Workspace => LucideIcon::AppWindow,
        TabKind::LocalTerminal
        | TabKind::SshTerminal
        | TabKind::MoshTerminal
        | TabKind::EtTerminal => LucideIcon::Terminal,
        TabKind::FileManager => LucideIcon::FolderOpen,
        TabKind::Graphics => LucideIcon::AppWindow,
        TabKind::Runtime => LucideIcon::Gauge,
        TabKind::ConnectionPool => LucideIcon::Gauge,
        TabKind::Topology => LucideIcon::Network,
        TabKind::NotificationCenter => LucideIcon::Bell,
        TabKind::Forwards => LucideIcon::ArrowLeftRight,
        TabKind::Sftp => LucideIcon::HardDrive,
        TabKind::Ide => LucideIcon::Code2,
        TabKind::PluginManager => LucideIcon::Puzzle,
        TabKind::Plugin { .. } => LucideIcon::Puzzle,
        TabKind::CloudSync => LucideIcon::Cloud,
        TabKind::Knowledge => LucideIcon::BookOpen,
        TabKind::Sqlite => LucideIcon::Database,
        TabKind::RemoteDesktop => LucideIcon::Monitor,
        TabKind::Settings => LucideIcon::Settings,
        TabKind::Onboarding => LucideIcon::Sparkles,
        TabKind::SessionManager => LucideIcon::LayoutList,
    }
}

fn desktop_command(command: palette_catalog::Command) -> Option<PaletteAction> {
    use palette_catalog::Command as C;
    Some(match command {
        C::NewTerminal => PaletteAction::Keybinding("app.newTerminal"),
        C::DuplicateTerminal => PaletteAction::Keybinding("terminal.duplicate"),
        C::NewConnection => PaletteAction::Keybinding("app.newConnection"),
        C::OpenConnectionManager => PaletteAction::OpenSessionManager,
        C::Settings => PaletteAction::Keybinding("app.settings"),
        C::ToggleNavigationRail => PaletteAction::ToggleRail(oxideterm_gpui_shell::RailSide::Left),
        C::ToggleToolsRail => PaletteAction::ToggleRail(oxideterm_gpui_shell::RailSide::Right),
        C::ToggleSidebar => PaletteAction::Keybinding("app.toggleSidebar"),
        C::SplitHorizontal => PaletteAction::Keybinding("split.horizontal"),
        C::SplitVertical => PaletteAction::Keybinding("split.vertical"),
        C::ZenMode => PaletteAction::Keybinding("app.zenMode"),
        C::PrivacyMode => PaletteAction::Keybinding("app.privacyMode"),
        C::ToggleAiSidebar => PaletteAction::Keybinding("palette.aiSidebar"),
        C::TogglePanel => PaletteAction::Keybinding("palette.eventLog"),
        C::OpenTelnetTerminal => PaletteAction::OpenTelnetTerminal,
        C::OpenSerialTerminal => PaletteAction::OpenSerialTerminal,
        C::DeployPublicKey => PaletteAction::DeployPublicKey,
        C::OpenRdpPreview => PaletteAction::OpenRemoteDesktopPreview(RemoteDesktopProtocol::Rdp),
        C::OpenVncPreview => PaletteAction::OpenRemoteDesktopPreview(RemoteDesktopProtocol::Vnc),
        C::ManageTerminalTriggers => PaletteAction::ManageTerminalTriggers,
        C::CloseTab => PaletteAction::CloseTab,
        C::BroadcastToggle => PaletteAction::Keybinding("palette.broadcast"),
        C::NextTab => PaletteAction::Keybinding("app.nextTab"),
        C::PrevTab => PaletteAction::Keybinding("app.prevTab"),
        C::CloseOtherTabs => PaletteAction::CloseOtherTabs,
        C::CloseAllTabs => PaletteAction::CloseAllTabs,
        C::GoBack => PaletteAction::Keybinding("app.navBack"),
        C::GoForward => PaletteAction::Keybinding("app.navForward"),
        C::ThemeNext => PaletteAction::ThemeNext(true),
        C::ThemePrev => PaletteAction::ThemeNext(false),
        C::FontIncrease => PaletteAction::Keybinding("app.fontIncrease"),
        C::FontDecrease => PaletteAction::Keybinding("app.fontDecrease"),
        C::FontReset => PaletteAction::Keybinding("app.fontReset"),
        C::CursorBlock => PaletteAction::CursorStyle(SettingsCursorStyle::Block),
        C::CursorBar => PaletteAction::CursorStyle(SettingsCursorStyle::Bar),
        C::CursorUnderline => PaletteAction::CursorStyle(SettingsCursorStyle::Underline),
        C::SidebarSessions => PaletteAction::Sidebar(SidebarSection::Sessions),
        C::SidebarSaved => PaletteAction::OpenSavedConnections,
        C::SidebarSftp => PaletteAction::OpenSftp,
        C::OpenSftpConsole => PaletteAction::OpenSftpConsole,
        C::SidebarForwards => PaletteAction::Sidebar(SidebarSection::Forwards),
        C::SidebarAi => PaletteAction::Keybinding("palette.aiSidebar"),
        C::OpenRuntime => PaletteAction::OpenRuntime(ConnectionRuntimeSection::Overview),
        C::DisconnectAll => PaletteAction::DisconnectAll,
        C::ReconnectAll => PaletteAction::ReconnectAll,
        C::CancelReconnect => PaletteAction::CancelReconnect,
        C::HealthCheck => PaletteAction::HealthCheck,
        C::ShellLauncher => PaletteAction::Keybinding("app.shellLauncher"),
        C::DetachTerminal => PaletteAction::DetachTerminal,
        C::CleanupDead => PaletteAction::CleanupDead,
        C::ToggleTerminalPerformance => PaletteAction::ToggleTerminalPerformance,
        C::ToggleLongLineView => PaletteAction::ToggleTerminalLongLineView,
        C::KermitUpload => PaletteAction::KermitUpload,
        C::KermitReceive => PaletteAction::KermitReceive,
        C::ToggleFreeTypeMode => PaletteAction::Keybinding("terminal.toggleFreeTypeMode"),
        C::ClosePane => PaletteAction::Keybinding("split.closePane"),
        C::FocusNextPane => PaletteAction::Keybinding("split.navRight"),
        C::ResetPanes => PaletteAction::ResetPanes,
        C::OpenPluginManager => PaletteAction::OpenPluginManager,
        C::OpenCloudSync => PaletteAction::OpenCloudSync,
        C::OpenSqliteWorkbench => PaletteAction::OpenSqliteWorkbench,
        C::CreateSqliteDatabase => PaletteAction::CreateSqliteDatabase,
        C::OpenTopology => PaletteAction::OpenTopology,
        C::ResetSettings => PaletteAction::ResetSettings,
        C::ReloadWindow => PaletteAction::ReloadWindow,
        C::ShowShortcuts => PaletteAction::Keybinding("app.showShortcuts"),
        C::ShowWelcome => PaletteAction::ShowWelcome,
        C::ShowUiStylePrompt => PaletteAction::ShowUiStylePrompt,
        C::PrivacyCurtain => PaletteAction::TogglePrivacyCurtain,
        C::ScreenCaptureProtection if cfg!(any(target_os = "macos", target_os = "windows")) => {
            PaletteAction::ToggleScreenCaptureProtection
        }
        C::ToggleTerminalCommandBar => PaletteAction::ToggleTerminalCommandBar,
        _ => return None,
    })
}
fn command_palette_specs() -> Vec<CommandSpec> {
    palette_catalog::commands(desktop_command)
}
fn help_palette_specs() -> Vec<CommandSpec> {
    palette_catalog::help(desktop_command)
}

#[cfg(test)]
mod panel_layout_tests {
    use super::*;
    use super::{PaletteItem, RankedItem};
    use oxideterm_gpui_shell::palette::model::*;
    #[test]
    fn all_saved_connection_types_are_searchable_with_distinct_open_targets() {
        use oxideterm_connections::*;
        use oxideterm_forwarding::{ForwardRule, ForwardType, PersistedForward, SshTunnelProfile};
        use serde_json::json;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let now = chrono::Utc::now();
        let mut data = json!({
            "connections": [{"host":"ssh.example","username":"operator","auth":{"type":"agent"},"created_at":now}],
            "local_terminal_profiles": [{"shell_id":"zsh","cwd":"/work","created_at":now,"updated_at":now}],
            "serial_profiles": [SerialProfile::new("", "/dev/ttyUSB0")],
            "ble_profiles": [BleProfile::new("", "0000180f-0000-1000-8000-00805f9b34fb")],
            "telnet_profiles": [TelnetProfile::new("", "telnet.example", 23)],
            "mosh_profiles": [MoshProfile::new("", "mosh.example", 22, "operator", SavedAuth::Agent)],
            "standalone_sftp_profiles": [StandaloneSftpProfile::new("", "sftp.example", 22, "operator", SavedAuth::Agent)],
            "ftp_profiles": [FtpProfile::new("".into(), "ftp.example".into(), "operator".into(), FtpSecurity::Plain)],
            "plugin_profiles": [{"plugin_id":"test.provider","type_id":"device","config":{},"credential_refs":{},"created_at":now,"updated_at":now}],
            "remote_desktop_profiles": [
                RemoteDesktopProfile::new("", RemoteDesktopProtocol::Rdp, "rdp.example", 3389),
                RemoteDesktopProfile::new("", RemoteDesktopProtocol::Vnc, "vnc.example", 5900)
            ]
        });
        // Reused IDs across profile stores must not collide in search or recent items.
        for profiles in data.as_object_mut().unwrap().values_mut() {
            for (index, profile) in profiles.as_array_mut().unwrap().iter_mut().enumerate() {
                profile["id"] = json!(if index == 0 { "shared" } else { "vnc" });
                profile["name"] = json!("shared target");
                profile["group"] = json!("production");
            }
        }
        std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let store = ConnectionStore::load(path).unwrap();
        let tunnel = PersistedForward {
            id: "shared".into(),
            session_id: String::new(),
            owner_connection_id: Some("shared".into()),
            forward_type: ForwardType::Local,
            rule: ForwardRule::local("127.0.0.1", 15432, "db.example", 5432),
            created_at: now,
            updated_at: None,
            auto_start: false,
            version: 1,
            tunnel: Some(SshTunnelProfile {
                name: "shared target".into(),
                group: Some("production".into()),
                connect_on_startup: false,
            }),
        };
        let items = Catalog::command_palette_connection_items(&store, vec![tunnel], true);
        let mut results = rank_palette_section(items.clone(), "shared target");
        results.sort_by(|a, b| a.item.id.cmp(&b.item.id));
        let actual = results
            .iter()
            .map(|result| {
                let target = match &result.item.action {
                    PaletteAction::OpenSavedConnection(id) => {
                        SessionManagerOpenTarget::Connection(id.clone())
                    }
                    PaletteAction::OpenSavedLocalTerminal(id) => {
                        SessionManagerOpenTarget::LocalTerminal(id.clone())
                    }
                    PaletteAction::OpenSavedProfile(target) => target.clone(),
                    _ => panic!("saved result must open a saved target"),
                };
                (result.item.id.as_str(), target)
            })
            .collect::<Vec<_>>();
        use SessionManagerOpenTarget as Target;
        assert_eq!(
            actual,
            vec![
                ("ble-profile:shared", Target::Ble("shared".into())),
                ("conn:shared", Target::Connection("shared".into())),
                ("ftp-profile:shared", Target::Ftp("shared".into())),
                (
                    "local-profile:shared",
                    Target::LocalTerminal("shared".into())
                ),
                ("mosh-profile:shared", Target::Mosh("shared".into())),
                ("plugin-profile:shared", Target::Plugin("shared".into())),
                (
                    "remote-desktop-profile:shared",
                    Target::RemoteDesktop("shared".into())
                ),
                (
                    "remote-desktop-profile:vnc",
                    Target::RemoteDesktop("vnc".into())
                ),
                ("serial-profile:shared", Target::Serial("shared".into())),
                (
                    "sftp-profile:shared",
                    Target::StandaloneSftp("shared".into())
                ),
                ("telnet-profile:shared", Target::Telnet("shared".into())),
                ("tunnel:shared", Target::Tunnel("shared".into())),
            ]
        );
        let results = rank_palette_section(items, "rdp.example production");
        assert_eq!(
            results
                .iter()
                .map(|r| r.item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["remote-desktop-profile:shared"]
        );
        assert_eq!(
            results[0].item.detail.as_deref(),
            Some("RDP · rdp.example:3389 production")
        );
    }

    #[test]
    fn saved_local_profiles_are_searchable_without_running_tabs() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        for (id, name, shell_id, cwd) in [
            ("linux", "wsl", "wsl-ubuntu", "~/work"),
            ("ps", "PowerShell", "pwsh", "C:/work"),
            ("cmd", "Command Prompt", "cmd", "C:/work"),
        ] {
            store
                .upsert_local_terminal_profile(
                    oxideterm_connections::SaveLocalTerminalProfileRequest {
                        pre_connect_command: None,
                        id: Some(id.into()),
                        name: name.into(),
                        shell_id: Some(shell_id.into()),
                        cwd: Some(cwd.into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        for (query, expected) in [("wsl", vec!["wsl", "PowerShell"]), ("ubuntu", vec!["wsl"])] {
            let results = rank_palette_section(
                Catalog::command_palette_connection_items(&store, Vec::new(), true),
                query,
            );
            assert_eq!(
                results
                    .iter()
                    .map(|r| r.item.label.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(
                matches!(&results[0].item.action, PaletteAction::OpenSavedLocalTerminal(id) if id == "linux")
            );
            assert_eq!(results[0].item.detail.as_deref(), Some("wsl-ubuntu ~/work"));
        }
    }

    #[test]
    fn search_ranks_across_sections_and_prefers_active_sessions_only_for_ties() {
        let mut ranked = Vec::new();
        for (id, label, section) in [
            ("auxiliary", "demo-worker-off", PaletteSection::Sessions),
            ("saved", "demo-worker-on", PaletteSection::Connections),
            ("active", "demo-worker-on", PaletteSection::Sessions),
        ] {
            let item = PaletteItem {
                id: id.into(),
                label: label.into(),
                section,
                icon: LucideIcon::Terminal,
                icon_appearance: None,
                detail: Some("zone-on".into()),
                shortcut: None,
                count: None,
                active: false,
                value: format!("{label} zone-on"),
                action: PaletteAction::OpenSavedConnection(id.into()),
                disabled: false,
            };
            ranked.extend(rank_palette_section(vec![item], "demo on"));
        }
        sort_palette_results(&mut ranked);
        assert_eq!(
            ranked
                .iter()
                .map(|result| result.item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["active", "saved", "auxiliary"]
        );
        assert_eq!(
            palette_detail_highlights("operator@db.example:22 zone-on", "#demo on"),
            vec![28, 29]
        );
        let rows = command_palette_virtual_rows(&ranked);
        for index in 0..ranked.len() {
            let row_index = command_palette_scroll_child_index(&ranked, index).unwrap();
            assert!(
                matches!(&rows[row_index], CommandPaletteVirtualRow::Item { item_index }
                if *item_index == index && ranked[*item_index].item.id == ["active","saved","auxiliary"][index])
            );
        }
    }

    #[test]
    fn palette_list_snaps_to_whole_rows_and_navigation_skips_disabled_items() {
        assert_eq!(
            command_palette_list_max_height(720.0, 720.0 * COMMAND_PALETTE_TOP_RATIO, 0.0, false),
            416.0
        );
        assert_eq!(
            command_palette_list_max_height(900.0, 900.0 * COMMAND_PALETTE_TOP_RATIO, 0.0, false),
            512.0
        );
        assert_eq!(
            command_palette_list_max_height(1200.0, 1200.0 * COMMAND_PALETTE_TOP_RATIO, 0.0, false),
            640.0
        );
        assert_eq!(
            command_palette_list_max_height(900.0, 40.0, 0.0, true),
            384.0
        );
        assert_eq!(compact_palette_panel_width(1200.0), 432.0);

        let ranked = vec![true, false, true, false]
            .into_iter()
            .enumerate()
            .map(|(index, disabled)| RankedItem {
                score: 1.0,
                highlights: Vec::new(),
                item: PaletteItem {
                    id: format!("item-{index}"),
                    label: format!("Item {index}"),
                    section: if index < 2 {
                        PaletteSection::Commands
                    } else {
                        PaletteSection::Connections
                    },
                    icon: LucideIcon::Terminal,
                    icon_appearance: None,
                    detail: None,
                    shortcut: None,
                    count: None,
                    active: false,
                    value: String::new(),
                    action: PaletteAction::CloseTab,
                    disabled,
                },
            })
            .collect::<Vec<_>>();

        assert_eq!(
            resolve_command_palette_selected_index(&ranked, Some(0)),
            Some(1)
        );
        assert_eq!(
            next_enabled_palette_index(&ranked, 1, PaletteStep::Forward(1)),
            Some(3)
        );
        assert_eq!(
            next_enabled_palette_index(&ranked, 3, PaletteStep::Backward(1)),
            Some(1)
        );
        assert_eq!(
            next_enabled_palette_index(&ranked, 1, PaletteStep::Last),
            Some(3)
        );

        let rows = command_palette_virtual_rows(&ranked);
        assert!(matches!(
            rows.first(),
            Some(CommandPaletteVirtualRow::Heading {
                section: PaletteSection::Commands,
                show_separator: false,
            })
        ));
        assert!(matches!(
            rows.get(3),
            Some(CommandPaletteVirtualRow::Heading {
                section: PaletteSection::Connections,
                show_separator: true,
            })
        ));
    }
}
