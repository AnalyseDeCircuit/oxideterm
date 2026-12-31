use crate::host::{Action, Workspace};
use gpui::{prelude::*, *};
use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget;
use oxideterm_gpui_editor::line_edit::{FieldEvent, LineField};
use oxideterm_gpui_settings_view::SettingsTab;
use oxideterm_gpui_shell::{
    RailSide, ShellHost, ShellRequest, SidebarSection,
    chrome::tab_icon,
    palette::{model::*, *},
};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    motion::{MotionDuration, exit_settle_duration},
};
use oxideterm_settings::{CursorStyle as SettingsCursorStyle, PersistedSettings};
use oxideterm_workspace::{SplitDirection, TabId, TabKind, parse_command_palette_query};
use std::rc::Rc;

#[derive(Clone)]
pub enum PaletteAction {
    Command(Action),
    ToggleLeftSidebar,
    ToggleRail(RailSide),
    OpenDeviceFolder,
    ToggleFullscreen,
    TabHistory(bool),
    AdjacentPane(bool),
    ClosePane,
    SelectSidebar(SidebarSection),
    ActivateTab(TabId),
    SelectScope(crate::host::Scope),
    NextTab(isize),
    CloseOtherTabs,
    CloseAllTabs,
    Connect(String),
    RunQuickCommand(String),
    QuickCategory(Option<String>),
    QuickConnect,
    FontAdjust(i32),
    FontReset,
    CursorStyle(SettingsCursorStyle),
    DisconnectAll,
    DemoSessionStatus,
    SettingsTab(SettingsTab),
    ResetSettings,
    ReloadWindow,
    DuplicateTerminal,
    ResetPanes,
    PrivacyMode,
    StepTheme(bool),
}

type CommandSpec = catalog::CommandSpec<PaletteAction>;

#[derive(Default)]
pub struct WebProvider(std::cell::RefCell<PaletteDirectory<PaletteAction>>);
impl PaletteProvider for WebProvider {
    fn cancel_pending(&mut self) {}
    fn clear_results(&mut self) {
        self.0.get_mut().end_session();
    }
    fn invalidate_display(&mut self) {
        *self.0.get_mut() = Default::default();
    }
}
pub struct Palette {
    pub model: Entity<PaletteModel<WebProvider>>,
    pub view: Entity<ShellPalette<PaletteAction>>,
    pub(crate) input: Entity<LineField>,
    pub(crate) tab_scope_anchor: Option<Bounds<Pixels>>,
    commands: Vec<CommandSpec>,
    help: Vec<CommandSpec>,
}

impl Palette {
    pub fn new(demo: bool, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let model = cx.new(|_| PaletteModel::new(WebProvider::default()));
        let input =
            cx.new(|cx| LineField::new(oxideterm_theme::default_tokens(), String::new(), true, cx));
        cx.subscribe_in(&input, w, |h, input, event, w, cx| {
            if !h.palette.model.read(cx).is_open() || h.palette.model.read(cx).is_closing() {
                return;
            }
            match event {
                FieldEvent::Changed => h.palette.model.update(cx, |m, cx| {
                    let end = m.query().encode_utf16().count();
                    let text = zeroize::Zeroizing::new(input.read(cx).text().to_owned());
                    m.replace_query_utf16(Some(0..end), &text, cx);
                }),
                FieldEvent::Submit => {
                    let m = h.palette.model.read(cx);
                    let items = h.ranked(cx);
                    if let Some(index) =
                        resolve_command_palette_selected_index(&items, m.selected_index())
                    {
                        h.palette_request(
                            ShellPaletteRequest::Execute(items[index].item.id.clone()),
                            w,
                            cx,
                        );
                    }
                }
                FieldEvent::Cancel => h.palette_request(ShellPaletteRequest::Close, w, cx),
            }
        })
        .detach();
        let field = input.clone();
        let host = cx.weak_entity();
        let dispatch = host.clone();
        let view = cx.new(|cx| {
            ShellPalette::new(
                &model,
                move |_, cx| {
                    let result = host
                        .read_with(cx, |h, cx| {
                            let m = h.palette.model.read(cx);
                            let palette = m.view();
                            let ranked_items = h.ranked(cx);
                            let selected = m.selected_index();
                            let selected_index =
                                resolve_command_palette_selected_index(&ranked_items, selected);
                            let preview_selected = selected_index.is_some_and(|idx| {
                                m.content() == PaletteContent::Commands
                                    && ranked_items[idx].item.section == PaletteSection::Connections
                            });
                            PaletteFrame {
                                tokens: h.tokens,
                                i18n: h.i18n.clone(),
                                mono_font: "Lilex".into(),
                                selected,
                                preview_selected,
                                titlebar_height: h.tokens.metrics.titlebar_height,
                                scope_counts: (m.content() == PaletteContent::TabScopes).then(
                                    || {
                                        format!(
                                            "{}/{}",
                                            h.layout.main_tabs().count(),
                                            h.layout.unfiltered_main_tabs().count()
                                        )
                                    },
                                ),
                                anchor: (m.content() == PaletteContent::TabScopes)
                                    .then_some(h.palette.tab_scope_anchor)
                                    .flatten(),
                                input: div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(20.))
                                    .child(h.palette.input.clone())
                                    .into_any_element(),
                                ranked_items,
                                palette,
                            }
                        })
                        .ok()?;
                    field.update(cx, |f, cx| {
                        f.environment(
                            result.tokens,
                            query_placeholder(&result.i18n, &result.palette),
                            cx,
                        )
                    });
                    Some(result)
                },
                Rc::new(move |r, w, cx| {
                    let _ = dispatch.update(cx, |h, cx| h.palette_request(r, w, cx));
                }),
                cx,
            )
        });
        Self {
            view,
            model,
            input,
            tab_scope_anchor: None,
            commands: catalog::commands(|cmd| browser_command(cmd, demo)),
            help: catalog::help(|cmd| browser_command(cmd, demo)),
        }
    }

    pub(super) fn supports_shortcut(
        &self,
        def: &oxideterm_gpui_shell::shortcuts::bindings::ActionDefinition,
        demo: bool,
    ) -> bool {
        use oxideterm_gpui_editor::EditorShortcut;
        use oxideterm_gpui_shell::shortcuts::bindings::ActionScope;
        use oxideterm_gpui_terminal_view::input::TerminalShortcut;
        let id = def.id.as_ref();
        if matches!(id, "app.commandPalette" | "terminal.aiSubmit")
            || id
                .strip_prefix("app.goToTab")
                .and_then(|s| s.parse::<u8>().ok())
                .is_some_and(|n| (1..=9).contains(&n))
        {
            return true;
        }
        if let Some(spec) = self
            .commands
            .iter()
            .chain(&self.help)
            .find(|s| s.shortcut_action == Some(id))
        {
            return demo || !matches!(spec.action, PaletteAction::Command(Action::NewConnection));
        }
        match def.scope {
            ActionScope::Sftp => demo,
            ActionScope::FileManager | ActionScope::Preview => {
                demo || crate::files::can_pick_directory()
            }
            ActionScope::Editor => EditorShortcut::BINDINGS.iter().any(|&(key, _)| key == id),
            ActionScope::Terminal => TerminalShortcut::BINDINGS.iter().any(|&(key, action)| {
                key == id
                    && (action.scroll_action().is_some()
                        || matches!(
                            action,
                            TerminalShortcut::Copy
                                | TerminalShortcut::SelectAll
                                | TerminalShortcut::CopyAll
                                | TerminalShortcut::Paste
                                | TerminalShortcut::WordBackward
                                | TerminalShortcut::WordForward
                        ))
            }),
            _ => false,
        }
    }

    pub fn open(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.model.update(cx, |m, cx| {
            m.open_content(PaletteContent::Commands, cx);
            m.focus.enter(&self.input.focus_handle(cx), w, cx);
        });
    }
}

fn tab_detail_key(kind: &TabKind) -> &'static str {
    match kind {
        TabKind::Workspace => "tabbar.workspace",
        TabKind::LocalTerminal => "layout.empty.new_local_terminal",
        TabKind::SshTerminal => "command_palette.session_ssh_terminal",
        TabKind::MoshTerminal => "terminal.typeMosh",
        TabKind::EtTerminal => "terminal.typeEt",
        TabKind::Settings => "settings_view.title",
        TabKind::Onboarding => "onboarding.welcome",
        TabKind::SessionManager => "sidebar.panels.saved_connections",
        TabKind::Runtime => "sidebar.panels.runtime",
        TabKind::ConnectionPool => "sidebar.panels.runtime_overview",
        TabKind::Topology => "topology.title",
        TabKind::NotificationCenter => "sidebar.panels.notifications",
        TabKind::PluginManager => "plugin.manager_title",
        TabKind::Plugin { .. } => "sidebar.panels.plugins",
        TabKind::CloudSync => "plugin.cloud_sync.panel_title",
        TabKind::Knowledge => "sidebar.panels.knowledge",
        TabKind::Sqlite => "sqlite.tab_title",
        TabKind::RemoteDesktop => "settings_view.terminal.bg_tab_remote_desktop",
        TabKind::Forwards => "sidebar.panels.forwarding",
        TabKind::Sftp => "sidebar.panels.sftp",
        TabKind::Ide => "settings_view.tabs.ide",
        TabKind::FileManager => "settings_view.help.category_file_manager",
        TabKind::Graphics => "settings_view.tabs.graphics",
    }
}

fn browser_command(command: catalog::Command, demo: bool) -> Option<PaletteAction> {
    use catalog::Command as C;
    Some(match command {
        C::OpenFiles => PaletteAction::Command(Action::Files),
        C::DeviceFolderIde => PaletteAction::OpenDeviceFolder,
        C::NewTerminal => PaletteAction::Command(Action::Terminal),
        C::FindInTerminal => PaletteAction::Command(Action::TerminalSearch),
        C::NewConnection => PaletteAction::Command(Action::NewConnection),
        C::OpenBleConnection => PaletteAction::Command(Action::Ble),
        C::OpenConnectionManager => PaletteAction::Command(Action::Catalog),
        C::Settings => PaletteAction::Command(Action::Settings),
        C::ToggleNavigationRail => PaletteAction::ToggleRail(RailSide::Left),
        C::ToggleToolsRail => PaletteAction::ToggleRail(RailSide::Right),
        C::ToggleSidebar => PaletteAction::ToggleLeftSidebar,
        C::SplitHorizontal => PaletteAction::Command(Action::Split(SplitDirection::Horizontal)),
        C::SplitVertical => PaletteAction::Command(Action::Split(SplitDirection::Vertical)),
        C::ZenMode => PaletteAction::Command(Action::Zen),
        C::ToggleAiSidebar => PaletteAction::Command(Action::Assistant),
        C::Notifications => PaletteAction::Command(Action::Notifications),
        C::CloseTab => PaletteAction::Command(Action::Close),
        C::NextTab => PaletteAction::NextTab(1),
        C::PrevTab => PaletteAction::NextTab(-1),
        C::CloseOtherTabs => PaletteAction::CloseOtherTabs,
        C::CloseAllTabs => PaletteAction::CloseAllTabs,
        C::ThemeNext => PaletteAction::StepTheme(true),
        C::ToggleFullscreen => PaletteAction::ToggleFullscreen,
        C::GoBack => PaletteAction::TabHistory(false),
        C::GoForward => PaletteAction::TabHistory(true),
        C::ClosePane => PaletteAction::ClosePane,
        C::PreviousPane => PaletteAction::AdjacentPane(false),
        C::FocusNextPane => PaletteAction::AdjacentPane(true),
        C::FontIncrease => PaletteAction::FontAdjust(1),
        C::FontDecrease => PaletteAction::FontAdjust(-1),
        C::FontReset => PaletteAction::FontReset,
        C::CursorBlock => PaletteAction::CursorStyle(SettingsCursorStyle::Block),
        C::CursorBar => PaletteAction::CursorStyle(SettingsCursorStyle::Bar),
        C::CursorUnderline => PaletteAction::CursorStyle(SettingsCursorStyle::Underline),
        C::OpenPluginManager => PaletteAction::Command(Action::Plugins),
        C::SidebarSessions => PaletteAction::SelectSidebar(SidebarSection::Sessions),
        C::SidebarSaved => PaletteAction::SelectSidebar(SidebarSection::Connections),
        C::DemoSessionStatus if demo => PaletteAction::DemoSessionStatus,
        C::SidebarSftp if demo => PaletteAction::Command(Action::Sftp),
        C::SidebarForwards if demo => PaletteAction::Command(Action::Forwards),
        C::SidebarAi if demo => PaletteAction::Command(Action::Assistant),
        C::OpenRuntime if demo => PaletteAction::Command(Action::Runtime),
        C::OpenTopology if demo => PaletteAction::Command(Action::Topology),
        C::OpenCloudSync if demo => PaletteAction::Command(Action::CloudSync),
        C::OpenKnowledge if demo => PaletteAction::Command(Action::Knowledge),
        C::OpenIde if demo => PaletteAction::Command(Action::Ide),
        C::QuickCommands if demo => PaletteAction::Command(Action::Quick),
        C::CloseTerminals => PaletteAction::DisconnectAll,
        C::ResetSettings => PaletteAction::ResetSettings,
        C::ReloadWindow => PaletteAction::ReloadWindow,
        C::ShowShortcuts => PaletteAction::SettingsTab(SettingsTab::Keybindings),
        C::ShowWelcome => PaletteAction::Command(Action::Welcome),
        C::DuplicateTerminal if demo => PaletteAction::DuplicateTerminal,
        C::ResetPanes => PaletteAction::ResetPanes,
        C::PrivacyMode => PaletteAction::PrivacyMode,
        C::ThemePrev => PaletteAction::StepTheme(false),
        _ => return None,
    })
}
impl Workspace {
    fn spec_to_item(
        &self,
        spec: &CommandSpec,
        section: PaletteSection,
        cx: &App,
    ) -> PaletteItem<PaletteAction> {
        let label = self.i18n.t(spec.label_key);
        let shortcut = spec.shortcut_action.and_then(|id| self.shortcut(id, cx));
        PaletteItem {
            id: spec.id.to_string(),
            value: format!("{label} {}", spec.id),
            label,
            section,
            icon: spec.icon,
            icon_appearance: None,
            detail: None,
            shortcut,
            count: None,
            active: false,
            action: spec.action.clone(),
            disabled: false,
        }
    }

    fn quick_connect_item(
        &self,
        launch: &oxideterm_ssh_launch::TemporarySshLaunch,
    ) -> PaletteItem<PaletteAction> {
        let target = oxideterm_ssh_launch::format_user_host_port_target(
            &launch.username,
            &launch.host,
            launch.port,
        );
        let needs_auth = !self.demo && launch.password.is_some();
        PaletteItem {
            id: "quick_connect".to_string(),
            label: format!(
                "{}: {}",
                self.i18n.t("command_palette.quick_connect"),
                if self.privacy_mode {
                    oxideterm_gpui_ui::mask_endpoint(&target)
                } else {
                    target.clone()
                }
            ),
            section: PaletteSection::QuickConnect,
            icon: LucideIcon::Zap,
            icon_appearance: None,
            detail: needs_auth.then(|| self.i18n.t("command_palette.gateway_auth_unavailable")),
            shortcut: None,
            count: None,
            active: false,
            value: format!("quick_connect {target}"),
            action: PaletteAction::QuickConnect,
            disabled: needs_auth || (!self.demo && !self.ready),
        }
    }

    fn quick_category_choices(&self, query: &str, cx: &App) -> Vec<RankedItem<PaletteAction>> {
        let favorites = self.favorites(cx);
        let choices = favorites.choices();
        let selected = favorites.category.filter(|id| {
            choices
                .iter()
                .any(|(key, _, _)| key.as_deref() == Some(*id))
        });
        choices
            .into_iter()
            .filter_map(|(key, label, icon)| {
                rank_palette_item(
                    PaletteItem {
                        id: format!("quick-bar-category:{key:?}"),
                        value: label.clone(),
                        label,
                        detail: None,
                        icon,
                        icon_appearance: None,
                        section: PaletteSection::QuickCommands,
                        count: None,
                        active: key.as_deref() == selected,
                        shortcut: None,
                        disabled: false,
                        action: PaletteAction::QuickCategory(key),
                    },
                    query,
                )
            })
            .collect()
    }

    pub(crate) fn open_quick_category(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let choices = self.quick_category_choices("", cx);
        let selected = choices.iter().position(|i| i.item.active).unwrap_or(0);
        self.palette.model.update(cx, |m, cx| {
            m.open_content(PaletteContent::QuickBarCategories, cx);
            m.set_selected_index(Some(selected), cx);
            m.reveal_selection(&choices);
            m.focus.enter(&self.palette.input.focus_handle(cx), w, cx);
        });
        self.changed(cx);
    }
    fn ranked(&self, cx: &App) -> Rc<PaletteResults<PaletteAction>> {
        let results = self.palette_results(cx);
        self.palette.model.read(cx).reconcile_selection(&results);
        results
    }

    fn palette_results(&self, cx: &App) -> Rc<PaletteResults<PaletteAction>> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let model = self.palette.model.read(cx);
        let raw_query = model.query();
        if model.content() == PaletteContent::TabScopes {
            return PaletteResults::new(self.scope_choices(raw_query, cx), raw_query);
        }
        if model.content() == PaletteContent::QuickBarCategories {
            return PaletteResults::new(self.quick_category_choices(raw_query, cx), raw_query);
        }
        let launch = (model.mode() == oxideterm_workspace::CommandPaletteMode::All)
            .then(|| oxideterm_ssh_launch::parse_quick_ssh_launch(raw_query.trim_start()))
            .flatten();
        if let Some(launch) = launch.as_ref().filter(|l| l.password.is_some()) {
            // Credentials belong to the form, never the matcher, MRU, or an action payload.
            return PaletteResults::new(
                vec![RankedItem {
                    item: self.quick_connect_item(launch),
                    score: 4.0,
                    highlights: Vec::new(),
                }],
                "",
            );
        }
        let (mode, query) = parse_command_palette_query(raw_query);
        let active_tab_id = self.layout.active_tab_id();

        let mut directory = model.provider.0.borrow_mut();
        let locale = self.i18n.locale();
        let settings = self.settings.read(cx).settings(cx);
        if Source::Commands.includes(mode) {
            let available = self
                .palette
                .commands
                .iter()
                .filter(|spec| match spec.action {
                    PaletteAction::Command(a) => self.action_available(a, cx),
                    PaletteAction::OpenDeviceFolder => crate::files::can_pick_directory(),
                    PaletteAction::ToggleFullscreen => web_sys::window()
                        .and_then(|w| w.document())
                        .is_some_and(|d| d.fullscreen_enabled()),
                    PaletteAction::DuplicateTerminal => self.demo && self.split_target().is_some(),
                    PaletteAction::AdjacentPane(_) | PaletteAction::ResetPanes => self
                        .layout
                        .active_tab()
                        .and_then(|t| t.root_pane.as_ref())
                        .is_some_and(|r| r.pane_count() > 1),
                    PaletteAction::ClosePane => self
                        .layout
                        .active_tab()
                        .is_some_and(|t| t.active_pane_id.is_some()),
                    PaletteAction::SelectSidebar(SidebarSection::Connections) => self.demo,
                    _ => true,
                })
                .collect::<Vec<_>>();
            let mut key = DefaultHasher::new();
            locale.hash(&mut key);
            for pair in &settings.keybindings.overrides {
                pair.hash(&mut key);
            }
            for spec in &available {
                spec.id.hash(&mut key);
            }
            directory.update(Source::Commands, key.finish(), true, || {
                available
                    .into_iter()
                    .map(|spec| self.spec_to_item(spec, PaletteSection::Commands, cx))
                    .collect()
            });
            directory.update(Source::Help, key.finish(), true, || {
                self.palette
                    .help
                    .iter()
                    .map(|spec| self.spec_to_item(spec, PaletteSection::Help, cx))
                    .collect()
            });
        }
        if Source::Sessions.includes(mode) {
            let mut key = DefaultHasher::new();
            (locale, self.privacy_mode, active_tab_id).hash(&mut key);
            let mut ids = Vec::new();
            let tabs = self
                .layout
                .unfiltered_main_tabs()
                .map(|(_, tab)| {
                    ids.clear();
                    if let Some(root) = &tab.root_pane {
                        root.collect_session_ids(&mut ids);
                    }
                    let ble = ids
                        .iter()
                        .any(|sid| self.sessions.get(sid).is_some_and(|s| s.is_ble()));
                    (tab.id, &tab.title, std::mem::discriminant(&tab.kind), ble).hash(&mut key);
                    (tab, ble)
                })
                .collect::<Vec<_>>();
            directory.update(Source::Sessions, key.finish(), true, || {
                tabs.into_iter()
                    .map(|(tab, is_ble_tab)| {
                        let detail = if is_ble_tab {
                            self.i18n.t("modals.new_connection.transport_ble")
                        } else {
                            self.i18n.t(tab_detail_key(&tab.kind))
                        };
                        PaletteItem {
                            id: format!("session:{}", tab.id.0),
                            label: self.display_title(&tab.title),
                            section: PaletteSection::Sessions,
                            icon: if is_ble_tab {
                                LucideIcon::Bluetooth
                            } else {
                                tab_icon(&tab.kind)
                            },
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
            });
        }
        if Source::Saved.includes(mode) {
            let mut key = DefaultHasher::new();
            self.privacy_mode.hash(&mut key);
            for row in &self.catalog_data.items {
                if let SessionManagerOpenTarget::Connection(id)
                | SessionManagerOpenTarget::Ble(id)
                | SessionManagerOpenTarget::StandaloneSftp(id) = &row.target
                {
                    (
                        std::mem::discriminant(&row.target),
                        id,
                        &row.name,
                        &row.host,
                        &row.subtitle,
                        &row.tags,
                    )
                        .hash(&mut key);
                }
            }
            let connected_nodes = self
                .sessions
                .values()
                .filter(|s| s.connected(self.ready))
                .map(|s| s.node.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            connected_nodes.hash(&mut key);
            directory.update(Source::Saved, key.finish(), true, || {
                self.catalog_data
                    .items
                    .iter()
                    .filter_map(|row| {
                        let (SessionManagerOpenTarget::Connection(id)
                        | SessionManagerOpenTarget::Ble(id)
                        | SessionManagerOpenTarget::StandaloneSftp(id)) = &row.target
                        else {
                            return None;
                        };
                        let is_ble = crate::ble::is_ble_node(id);
                        let connected = connected_nodes.contains(id.as_str());
                        let mut detail = row.subtitle.clone();
                        for tag in &row.tags {
                            if !tag.is_empty() {
                                detail.push(' ');
                                detail.push_str(tag);
                            }
                        }
                        Some(PaletteItem {
                            id: format!("{}:{id}", if is_ble { "ble-profile" } else { "conn" }),
                            label: if self.privacy_mode {
                                oxideterm_gpui_ui::mask_display_name(&row.name, Some(&row.host))
                            } else {
                                row.name.clone()
                            },
                            section: PaletteSection::Connections,
                            icon: if is_ble {
                                LucideIcon::Bluetooth
                            } else if matches!(
                                row.target,
                                SessionManagerOpenTarget::StandaloneSftp(_)
                            ) {
                                LucideIcon::FolderSync
                            } else {
                                LucideIcon::Server
                            },
                            icon_appearance: None,
                            detail: Some(if self.privacy_mode {
                                oxideterm_gpui_ui::mask_endpoint(&detail)
                            } else {
                                detail.clone()
                            }),
                            shortcut: None,
                            count: None,
                            active: connected,
                            value: format!("{} {detail} {}", row.name, row.host),
                            action: PaletteAction::Connect(id.clone()),
                            disabled: false,
                        })
                    })
                    .collect()
            });
        }
        if Source::Quick.includes(mode) {
            let target = self.active_session().and_then(|id| self.target_context(id));
            let mut key = DefaultHasher::new();
            (
                self.tools.quick.store.palette_revision(target.as_ref()),
                locale,
                target.is_none() && mode == oxideterm_workspace::CommandPaletteMode::QuickCommands,
            )
                .hash(&mut key);
            directory.update(Source::Quick, key.finish(), true, || {
                self.quick_command_palette_items(mode, target)
            });
        }
        directory.rank(
            mode,
            &query,
            model.query_revision(),
            &settings.command_palette_mru,
            || launch.as_ref().map(|l| self.quick_connect_item(l)),
        )
    }

    fn quick_command_palette_items(
        &self,
        mode: oxideterm_workspace::CommandPaletteMode,
        target: Option<oxideterm_quick_commands::QuickCommandTargetContext>,
    ) -> Vec<PaletteItem<PaletteAction>> {
        if target.is_none() && mode != oxideterm_workspace::CommandPaletteMode::QuickCommands {
            return Vec::new();
        }
        let store = &self.tools.quick.store;
        let categories = store
            .categories
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str()))
            .collect::<std::collections::HashMap<_, _>>();
        let text_only_badge = self.i18n.t("terminal.quick_commands.text_only_badge");
        let matcher = oxideterm_quick_commands::QuickCommandMatcher::new(target.as_ref());
        store
            .commands
            .iter()
            .filter(|command| target.is_none() || matcher.allows(command))
            .map(|command| {
                let category_name = categories
                    .get(command.category.as_str())
                    .copied()
                    .unwrap_or_default();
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
                    icon: LucideIcon::Terminal,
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

    pub fn palette_key(&mut self, k: &Keystroke, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.palette.input.read(cx).composing()
            || !matches!(
                k.key.as_str(),
                "up" | "down" | "arrowup" | "arrowdown" | "pageup" | "pagedown" | "home" | "end"
            )
        {
            return false;
        }
        let m = self.palette.model.read(cx);
        let items = self.ranked(cx);
        if let Some(r) = key_request(k, m.query(), m.selected_index(), || &items[..]) {
            let reveal = matches!(r, ShellPaletteRequest::Select(..));
            self.palette_request(r, w, cx);
            if reveal {
                // Only keyboard navigation scrolls the list; pointer hover keeps the viewport still.
                self.palette
                    .model
                    .update(cx, |m, _| m.reveal_selection(&items));
            }
        }
        true
    }

    pub(super) fn command_for_shortcut(&self, id: &str) -> Option<PaletteAction> {
        if id == "app.commandPalette" {
            return Some(PaletteAction::Command(Action::Palette));
        }
        self.palette
            .commands
            .iter()
            .chain(&self.palette.help)
            .find(|spec| spec.shortcut_action == Some(id))
            .map(|spec| spec.action.clone())
    }

    pub(super) fn execute_command(
        &mut self,
        action: PaletteAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PaletteAction::DuplicateTerminal => {
                if let Some(id) = self.active_session() {
                    self.duplicate_demo_terminal(id, w, cx);
                }
            }
            PaletteAction::ResetPanes => self.request_reset_panes(w, cx),
            PaletteAction::PrivacyMode => self.toggle_privacy_mode(cx),
            PaletteAction::StepTheme(forward) => self.settings.update(cx, |s, cx| {
                s.edit_preferences(cx, |prefs| {
                    if let Some(next) =
                        oxideterm_gpui_settings_view::next_terminal_theme(prefs, forward)
                    {
                        prefs.terminal.theme = next;
                    }
                })
            }),
            PaletteAction::Command(a) if self.action_available(a, cx) => self.action(a, w, cx),
            PaletteAction::Command(_) => {}
            PaletteAction::SelectScope(scope) => self.select_scope(scope, w, cx),
            PaletteAction::QuickCategory(category) => {
                self.settings.update(cx, |s, cx| {
                    s.edit_preferences(cx, |p| {
                        p.terminal.command_bar.quick_bar_category = category
                    });
                });
                self.changed(cx);
            }
            PaletteAction::OpenDeviceFolder => self.pick_device_project(w, cx),
            PaletteAction::ToggleFullscreen => w.toggle_fullscreen(),
            PaletteAction::TabHistory(forward) => {
                let visible = self.layout.main_tabs().map(|(_, t)| t.id).collect();
                if let Some(id) = self.layout.navigate_history(forward, &visible) {
                    self.tab_request(
                        oxideterm_gpui_shell::tabs::strip::ShellTabRequest::Select(id),
                        w,
                        cx,
                    );
                }
            }
            PaletteAction::AdjacentPane(forward) => self.pane_shortcut(Some(forward), w, cx),
            PaletteAction::ClosePane => self.pane_shortcut(None, w, cx),
            PaletteAction::ToggleLeftSidebar => {
                self.collapse(RailSide::Left, !self.rails.left.collapsed(), cx);
                self.changed(cx);
            }
            PaletteAction::ToggleRail(side) => {
                self.request(ShellRequest::Toggle(side), w, cx);
            }
            PaletteAction::SelectSidebar(section) => {
                self.request(ShellRequest::Select(section), w, cx);
            }
            PaletteAction::ActivateTab(id) => self.tab_request(
                oxideterm_gpui_shell::tabs::strip::ShellTabRequest::Select(id),
                w,
                cx,
            ),
            PaletteAction::NextTab(delta) => {
                let wrap = self
                    .settings
                    .read(cx)
                    .settings(cx)
                    .general
                    .wrap_tab_switching;
                let shortcut = oxideterm_gpui_shell::shortcuts::TabShortcut::Cycle {
                    forward: delta > 0,
                    wrap,
                };
                if let Some(request) = shortcut.request(&self.layout, self.layout.active_tab_id()) {
                    self.tab_request(request, w, cx);
                }
            }
            PaletteAction::CloseOtherTabs => {
                let active = self.layout.active_tab_id();
                let others: Vec<TabId> = self
                    .layout
                    .main_tabs()
                    .map(|(_, t)| t.id)
                    .filter(|id| Some(*id) != active)
                    .collect();
                self.request_close(crate::host::CloseTarget::Others(others), w, cx);
            }
            PaletteAction::CloseAllTabs => {
                let all: Vec<TabId> = self.layout.main_tabs().map(|(_, t)| t.id).collect();
                self.request_close(crate::host::CloseTarget::All(all), w, cx);
            }
            PaletteAction::Connect(node_id) => {
                self.connect_catalog_item(&node_id, w, cx);
            }
            PaletteAction::RunQuickCommand(id) => {
                if let Some(command) = self
                    .tools
                    .quick
                    .store
                    .commands
                    .iter()
                    .find(|candidate| candidate.id == id)
                    .cloned()
                {
                    self.quick_request(
                        oxideterm_gpui_quick_commands::QuickCommandsRequest::Run(command),
                        Some(w),
                        cx,
                    );
                }
            }
            PaletteAction::QuickConnect => {
                let Some(launch) = oxideterm_ssh_launch::parse_quick_ssh_launch(
                    self.palette.model.read(cx).query().trim_start(),
                ) else {
                    return;
                };
                self.palette_request(ShellPaletteRequest::Close, w, cx);
                self.open_quick_ssh(launch, w, cx);
            }
            PaletteAction::FontAdjust(delta) => {
                self.settings.update(cx, |s, cx| {
                    s.edit_preferences(cx, |p| {
                        let next = (p.terminal.font_size as i32 + delta).clamp(8, 32);
                        p.terminal.font_size = next as i64;
                    });
                });
            }
            PaletteAction::FontReset => {
                let default_size = PersistedSettings::default().terminal.font_size;
                self.settings.update(cx, |s, cx| {
                    s.edit_preferences(cx, |p| {
                        p.terminal.font_size = default_size;
                    });
                });
            }
            PaletteAction::CursorStyle(style) => {
                self.settings.update(cx, |s, cx| {
                    s.edit_preferences(cx, |p| p.terminal.cursor_style = style);
                });
            }
            PaletteAction::DisconnectAll => self.request_close_terminals(None, w, cx),
            PaletteAction::DemoSessionStatus => {
                let sessions = self.sessions.values().filter(|s| !s.is_ble());
                let total = sessions.clone().count();
                let running = sessions.filter(|s| s.connected(self.ready)).count();
                let msg = self
                    .i18n
                    .t("command_palette.demo_session_status")
                    .replace("{{running}}", &running.to_string())
                    .replace("{{total}}", &total.to_string());
                self.notifications_notice(msg, cx);
            }
            PaletteAction::SettingsTab(tab) => {
                self.settings.update(cx, |s, cx| s.open_section(tab, cx));
                self.action(Action::Settings, w, cx);
            }
            PaletteAction::ResetSettings => self.request_settings_reset(w, cx),
            PaletteAction::ReloadWindow => {
                if let Some(win) = web_sys::window() {
                    let _ = win.location().reload();
                }
            }
        }
    }

    fn palette_request(&mut self, r: ShellPaletteRequest, w: &mut Window, cx: &mut Context<Self>) {
        match r {
            ShellPaletteRequest::Execute(id) => {
                if !self.palette.model.read(cx).is_open()
                    || self.palette.model.read(cx).is_closing()
                {
                    return;
                }
                if let Some(action) = self
                    .ranked(cx)
                    .iter()
                    .find(|i| i.item.id == id && !i.item.disabled)
                    .map(|i| i.item.action.clone())
                {
                    if !matches!(action, PaletteAction::QuickConnect) {
                        if self.palette.model.read(cx).content() == PaletteContent::Commands
                            && self
                                .settings
                                .read(cx)
                                .settings(cx)
                                .command_palette_mru
                                .first()
                                != Some(&id)
                        {
                            self.settings.update(cx, |s, cx| {
                                s.edit_preferences(cx, |p| p.record_command_palette_use(&id));
                            });
                        }
                        self.palette_request(ShellPaletteRequest::Close, w, cx);
                    }
                    self.execute_command(action, w, cx);
                }
            }
            ShellPaletteRequest::Close => {
                let delay = exit_settle_duration(&self.tokens, MotionDuration::Control);
                self.palette.model.update(cx, |m, cx| {
                    if m.query().split_once('@').is_some_and(|(user_info, _)| {
                        user_info.trim_start_matches("ssh://").contains(':')
                    }) {
                        use zeroize::Zeroize;
                        m.take_query().zeroize();
                    }
                    m.begin_close(delay, cx);
                    m.focus.restore(&self.palette.input.focus_handle(cx), w, cx);
                    self.palette.input.update(cx, |v, cx| v.sync_value("", cx));
                });
                self.changed(cx);
            }
            ShellPaletteRequest::Select(i, id) => {
                self.palette.model.update(cx, |m, cx| {
                    m.select_item(i, id, cx);
                });
            }
            ShellPaletteRequest::QueryChanged(q) => self.palette.model.update(cx, |m, cx| {
                let n = m.query().encode_utf16().count();
                m.replace_query_utf16(Some(0..n), &q, cx);
            }),
        }
    }
}
