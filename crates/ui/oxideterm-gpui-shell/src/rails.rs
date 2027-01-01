use crate::{ShellEnvironment, ShellHost, ShellRequest};
use gpui::{AnyElement, CursorStyle, MouseButton, div, prelude::*, px, rgb, rgba, svg};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    icons::LucideIcon,
    motion::{DrawerEdge, SidebarMotion},
    separator::{
        MODERN_SIDEBAR_RESIZE_HOTZONE_INSET, SIDEBAR_RESIZE_HOTZONE_WIDTH,
        modern_sidebar_resize_pill_hotzone, modern_workbench_split_hotzone,
        sidebar_resize_hotzone_chrome_with_idle,
    },
};
use oxideterm_theme::ThemeTokens;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SidebarSection {
    Sessions,
    Connections,
    Forwards,
    Runtime,
    Terminal,
    Network,
    Extensions,
    CloudSync,
    Knowledge,
    Assistant,
    HostTools,
    Automation,
    Workspace,
    Files,
    Notifications,
    Settings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContextSidebarPanel {
    Assistant,
    HostTools,
}

impl SidebarSection {
    pub fn from_settings_key(key: &str) -> Self {
        match key {
            // The retired saved-connections sidebar now restores the active
            // session navigator while the full manager remains a workspace tab.
            "connections" | "saved" => Self::Sessions,
            // The session manager sidebar body persists under its own key.
            "session_manager" => Self::Connections,
            // Embedded SFTP now shares the active-sessions panel. Preserve the
            // old persisted key as a migration path instead of reopening a
            // retired standalone sidebar.
            "sftp" => Self::Sessions,
            "forwards" => Self::Forwards,
            "runtime" => Self::Runtime,
            "connection_pool" | "terminal" => Self::Terminal,
            // Retired health-page keys now restore the Host Tools replacement.
            "connection_monitor" | "activity" => Self::HostTools,
            "network" | "topology" => Self::Network,
            "extensions" => Self::Extensions,
            "cloud_sync" => Self::CloudSync,
            "knowledge" => Self::Knowledge,
            "ai" | "assistant" => Self::Assistant,
            "host_tools" => Self::HostTools,
            "automation" => Self::Automation,
            "workspace" => Self::Workspace,
            "files" => Self::Files,
            // The standalone monitor activity button was retired after Host Tools
            // became the cross-platform owner of connection monitoring.
            "monitor" => Self::HostTools,
            "notifications" => Self::Notifications,
            "settings" => Self::Settings,
            _ => Self::Sessions,
        }
    }

    pub fn as_settings_key(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            // The session manager sidebar renders the saved-connections tree
            // inline in the sidebar body; persist under a stable key so the
            // retired "saved"/"connections" migrations stay distinct.
            Self::Connections => "session_manager",
            Self::Forwards => "forwards",
            Self::Runtime => "runtime",
            Self::Terminal => "connection_pool",
            Self::Network => "topology",
            Self::Extensions => "extensions",
            Self::CloudSync => "cloud_sync",
            Self::Knowledge => "knowledge",
            Self::Assistant => "ai",
            Self::HostTools => "host_tools",
            Self::Automation => "automation",
            Self::Workspace => "workspace",
            Self::Files => "files",
            Self::Notifications => "notifications",
            Self::Settings => "settings",
        }
    }
}

impl SidebarSection {
    pub const PRIMARY_ITEMS: [(Self, LucideIcon); 6] = [
        (SidebarSection::Sessions, LucideIcon::Link2),
        (SidebarSection::Connections, LucideIcon::LayoutList),
        (SidebarSection::Runtime, LucideIcon::Gauge),
        (SidebarSection::Extensions, LucideIcon::Puzzle),
        (SidebarSection::CloudSync, LucideIcon::Cloud),
        (SidebarSection::Knowledge, LucideIcon::BookOpen),
    ];
    pub const FOOTER_ITEMS: [(Self, LucideIcon); 4] = [
        (SidebarSection::Workspace, LucideIcon::Square),
        (SidebarSection::Files, LucideIcon::FolderOpen),
        (SidebarSection::Notifications, LucideIcon::Bell),
        (SidebarSection::Settings, LucideIcon::Settings),
    ];
    pub fn panel(self) -> Self {
        match self {
            SidebarSection::Sessions
            | SidebarSection::Connections
            | SidebarSection::Forwards
            | SidebarSection::Extensions
            | SidebarSection::CloudSync => self,
            // Tauri separates activity-bar tab buttons from sidebar sections.
            // Keep tab-only entries from replacing the Sessions sidebar body.
            SidebarSection::Terminal
            | SidebarSection::Runtime
            | SidebarSection::Network
            | SidebarSection::Knowledge
            | SidebarSection::Assistant
            | SidebarSection::HostTools
            | SidebarSection::Automation
            | SidebarSection::Workspace
            | SidebarSection::Files
            | SidebarSection::Notifications
            | SidebarSection::Settings => SidebarSection::Sessions,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RailSide {
    Left,
    Right,
}

impl RailSide {
    // Desktop persists the left rail and panel together, but only the right panel.
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub fn width_at(self, x: f32, viewport: f32, activity_width: f32) -> f32 {
        match self {
            Self::Left => x,
            Self::Right => viewport - activity_width - x,
        }
    }

    pub fn toggle_id(self) -> &'static str {
        match self {
            Self::Left => "activity-sidebar-toggle",
            Self::Right => "context-sidebar-toggle",
        }
    }
}

/// Outer gutter around the Modern workbench sheet. Kept at 0px so the sheet
/// runs flush to the window's right and bottom edges as well as the docked
/// navigation seam, leaving only the top corner beside navigation rounded.
pub const MODERN_SHEET_GUTTER: f32 = 0.0;

/// Whether the logical right context panel (AI / Host Tools) lives inside the
/// Modern rounded workbench sheet alongside the main canvas.
pub fn modern_context_panel_in_sheet(tokens: &ThemeTokens, zen_mode: bool, floating: bool) -> bool {
    !floating && !zen_mode && tokens.is_modern_shell()
}

pub fn clamp_responsive_sidebar_width(width: f32, viewport: f32, min: f32, max: f32) -> f32 {
    let viewport = viewport.max(0.0);
    let min = min.max(0.0);
    // Keep the lower bound fixed in logical pixels so 4K/ultrawide viewports do
    // not force inflated minimum sidebar widths, while still letting max scale up.
    let max = max.max(viewport * 0.45).min(viewport.max(min)).max(min);
    width.clamp(min, max)
}

pub struct RailState {
    side: RailSide,
    width: f32,
    preferred_width: f32,
    hidden: bool,
    floating: bool,
    collapsed: bool,
    mounted: bool,
    resizing: bool,
    generation: u64,
    motion: SidebarMotion,
}

impl RailState {
    fn new(
        side: RailSide,
        width: f32,
        collapsed: bool,
        hidden: bool,
        floating: bool,
        tokens: &ThemeTokens,
    ) -> Self {
        let mut rail = Self {
            side,
            width,
            preferred_width: width,
            hidden: hidden || floating,
            floating,
            collapsed,
            mounted: false,
            resizing: false,
            generation: 0,
            motion: SidebarMotion::new(0.0),
        };
        rail.reset_visibility(!rail.collapsed(), tokens);
        rail
    }
    pub fn width(&self) -> f32 {
        self.width
    }
    pub fn panel_width(&self, tokens: &ThemeTokens) -> f32 {
        match self.side {
            RailSide::Left => (self.width - tokens.metrics.activity_bar_width).max(0.0),
            RailSide::Right => self.width,
        }
    }
    pub fn overlay_width(&self, tokens: &ThemeTokens) -> f32 {
        tokens.metrics.activity_bar_width + self.panel_width(tokens)
    }
    fn target_motion_width(&self, visible: bool, tokens: &ThemeTokens) -> f32 {
        if !visible {
            0.0
        } else if self.floating {
            self.overlay_width(tokens)
        } else {
            self.panel_width(tokens)
        }
    }
    pub fn collapsed(&self) -> bool {
        if self.floating {
            self.hidden
        } else {
            self.hidden || self.collapsed
        }
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }
    pub fn floating(&self) -> bool {
        self.floating
    }
    pub fn overlay_generation(&self) -> Option<u64> {
        self.overlay_open().then_some(self.generation)
    }
    pub fn overlay_open(&self) -> bool {
        self.floating && !self.hidden
    }
    pub fn overlay_mounted(&self) -> bool {
        self.floating && (!self.hidden || self.mounted)
    }
    pub fn rail_mounted(&self) -> bool {
        !self.hidden || (self.floating && self.mounted)
    }
    pub fn occupied_width(&self, tokens: &ThemeTokens) -> f32 {
        if self.hidden || self.floating {
            return 0.;
        }
        tokens.metrics.activity_bar_width
            + if self.collapsed {
                0.
            } else {
                self.panel_width(tokens)
            }
    }

    pub fn tab_inset(&self, tokens: &ThemeTokens) -> f32 {
        self.occupied_width(tokens)
            .max(tokens.metrics.activity_bar_width)
    }

    pub fn toggle_whole(&mut self, tokens: &ThemeTokens) -> u64 {
        self.hidden = !self.hidden;
        self.end_resize();
        if self.floating {
            self.generation = self.generation.wrapping_add(1);
            if !self.hidden {
                let target = self.overlay_width(tokens);
                self.mounted = true;
                if tokens.motion.enabled {
                    self.motion.retarget(target);
                } else {
                    self.motion.settle(target);
                }
            } else if tokens.motion.enabled {
                self.motion.retarget(0.0);
            } else {
                self.motion.settle(0.0);
                self.mounted = false;
            }
            return self.generation;
        }
        self.reset_visibility(!self.collapsed(), tokens);
        self.generation
    }

    pub fn set_floating(&mut self, floating: bool, tokens: &ThemeTokens) {
        if self.floating == floating {
            return;
        }
        self.floating = floating;
        self.end_resize();
        if floating {
            self.hidden = true;
            self.reset_visibility(false, tokens);
        } else {
            self.hidden = false;
            self.reset_visibility(!self.collapsed, tokens);
        }
    }

    pub fn toggle_pin(&mut self, tokens: &ThemeTokens) {
        if !self.collapsed() {
            self.floating = !self.floating;
            self.end_resize();
            self.reset_visibility(true, tokens);
            return;
        }
        // Right-clicking a closed sidebar toggle switches modes directly.
        self.floating = !self.floating;
        self.end_resize();
        if !self.floating {
            self.hidden = false;
            self.collapsed = false;
            self.reset_visibility(true, tokens);
        } else {
            self.hidden = true;
            self.collapsed = false;
            self.reset_visibility(false, tokens);
        }
    }
    pub fn mounted(&self) -> bool {
        self.mounted
    }
    pub fn resizing(&self) -> bool {
        self.resizing
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn reset_visibility(&mut self, visible: bool, tokens: &ThemeTokens) {
        self.generation = self.generation.wrapping_add(1);
        self.mounted = visible;
        self.motion
            .settle(self.target_motion_width(visible, tokens));
    }

    pub fn set_collapsed(&mut self, collapsed: bool, tokens: &ThemeTokens) -> u64 {
        if self.floating {
            self.hidden = collapsed;
            self.end_resize();
            self.generation = self.generation.wrapping_add(1);
            if !collapsed {
                let target = self.overlay_width(tokens);
                self.mounted = true;
                if tokens.motion.enabled {
                    self.motion.retarget(target);
                } else {
                    self.motion.settle(target);
                }
            } else if tokens.motion.enabled {
                self.motion.retarget(0.0);
            } else {
                self.motion.settle(0.0);
                self.mounted = false;
            }
            return self.generation;
        }
        if self.hidden {
            self.hidden = false;
            self.collapsed = collapsed;
            self.reset_visibility(!collapsed, tokens);
            return self.generation;
        }
        self.collapsed = collapsed;
        self.generation = self.generation.wrapping_add(1);
        self.motion.retarget(if collapsed {
            0.0
        } else {
            self.panel_width(tokens)
        });
        if !collapsed {
            self.mounted = true;
        } else if !tokens.motion.enabled || !tokens.motion.spatial_enabled {
            self.motion.settle(0.0);
            self.mounted = false;
        }
        self.generation
    }

    /// An intervening expand or drag invalidates the pending exit.
    pub fn finish_collapse(&mut self, generation: u64) -> bool {
        if self.collapsed() && self.mounted && self.generation == generation {
            self.mounted = false;
            return true;
        }
        false
    }

    pub fn set_width(&mut self, width: f32, visible: bool, tokens: &ThemeTokens) -> bool {
        self.preferred_width = width;
        self.display_width(width, visible, tokens)
    }

    fn display_width(&mut self, width: f32, visible: bool, tokens: &ThemeTokens) -> bool {
        if (width - self.width).abs() < f32::EPSILON {
            return false;
        }
        self.width = width;
        self.motion
            .settle(self.target_motion_width(visible, tokens));
        true
    }

    pub fn begin_resize(&mut self, tokens: &ThemeTokens) {
        // Only pinned drawers have a pending collapse animation to invalidate.
        // A drag must not invalidate work started from the same open overlay.
        if !self.floating {
            self.generation = self.generation.wrapping_add(1);
        }
        self.resizing = true;
        self.motion.settle(self.target_motion_width(true, tokens));
    }
    pub fn end_resize(&mut self) -> bool {
        std::mem::take(&mut self.resizing)
    }

    pub fn present<H: ShellHost>(
        &mut self,
        panel: Option<AnyElement>,
        visible: bool,
        env: &ShellEnvironment,
        top: f32,
        cx: &Context<H>,
    ) -> RailElements {
        let side = self.side;
        let left = (side == RailSide::Left) != env.swap_sidebars;
        let edge = if left {
            DrawerEdge::Left
        } else {
            DrawerEdge::Right
        };
        let width = self.panel_width(&env.tokens);
        let overlay_width = self.overlay_width(&env.tokens);
        let overlay_mounted = self.overlay_mounted();
        let overlay_open = self.overlay_open();
        let drawer = panel.map(|panel| {
            let panel = div()
                .relative()
                .size_full()
                .child(panel)
                .when(!self.floating, |body| {
                    body.capture_any_mouse_down(cx.listener(|host, _, window, cx| {
                        host.request(ShellRequest::DismissOverlay, window, cx);
                    }))
                });
            if self.floating {
                return div()
                    .flex_none()
                    .w(px(width))
                    .h_full()
                    .child(panel)
                    .into_any_element();
            }
            self.motion.retarget(if visible { width } else { 0.0 });
            self.motion.animate_drawer(
                &env.tokens,
                if left {
                    "workspace-left-sidebar-motion"
                } else {
                    "workspace-right-sidebar-motion"
                },
                width,
                edge,
                div()
                    .flex_none()
                    .w(px(width))
                    .h_full()
                    .child(panel)
                    .into_any_element(),
            )
        });
        if overlay_mounted {
            self.motion
                .retarget(if overlay_open { overlay_width } else { 0.0 });
        }
        let handle_visible = if self.floating { overlay_open } else { visible };
        let handle = (handle_visible && !env.chrome_locked).then(|| {
            let id = if left {
                "workspace-left-sidebar-resize-hotzone"
            } else {
                "context-right-sidebar-resize-hotzone"
            };
            let modern_docked = !self.floating && !env.zen_mode && env.tokens.is_modern_shell();
            let context_in_sheet = side == RailSide::Right
                && modern_context_panel_in_sheet(&env.tokens, env.zen_mode, self.floating);
            let sheet_top_inset = if env.titlebar_visible {
                0.0
            } else {
                MODERN_SHEET_GUTTER
            };
            let hotzone = if context_in_sheet {
                let theme = env.tokens.ui;
                let hover_line =
                    rgba((theme.border_strong << 8) | if theme.is_light() { 0xb3 } else { 0x99 });
                let active_line = rgb(theme.accent);
                modern_workbench_split_hotzone(id, hover_line, active_line, self.resizing)
                    .top(px(top + sheet_top_inset))
                    .bottom(px(MODERN_SHEET_GUTTER))
            } else if modern_docked {
                let theme = env.tokens.ui;
                let hover_pill =
                    rgba((theme.text_muted << 8) | if theme.is_light() { 0x66 } else { 0x5c });
                let active_pill = rgb(theme.accent);
                modern_sidebar_resize_pill_hotzone(id, hover_pill, active_pill, self.resizing, left)
                    .top(px(top))
                    .bottom_0()
            } else {
                let (idle_line, hover_line) = if self.resizing {
                    let accent = rgb(env.tokens.ui.accent);
                    (accent, accent)
                } else {
                    let line = if left { env.left_divider } else { env.divider };
                    (line, line.alpha(1.0))
                };
                sidebar_resize_hotzone_chrome_with_idle(id, idle_line, hover_line, left)
                    .top(px(top))
                    .bottom_0()
            }
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host, _: &gpui::MouseDownEvent, window, cx| {
                    host.request(ShellRequest::BeginResize(side), window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .child(workspace_sidebar_resize_cursor());
            let base = if self.floating {
                0.0
            } else {
                env.tokens.metrics.activity_bar_width
            };
            self.motion.animate(
                &env.tokens,
                if left {
                    "left-sidebar-edge-motion"
                } else {
                    "right-sidebar-edge-motion"
                },
                hotzone,
                move |edge, animated_width| {
                    let seam = base + animated_width;
                    let offset = px(if context_in_sheet {
                        // The docked context drawer and rail live inside the sheet,
                        // inset by `MODERN_SHEET_GUTTER` from the window edge (plus
                        // the 1px internal hairline beside the rail); center the 9px
                        // hotzone directly over the drawer split hairline.
                        seam + MODERN_SHEET_GUTTER + 1.0 - SIDEBAR_RESIZE_HOTZONE_WIDTH * 0.5
                    } else if modern_docked {
                        modern_sidebar_resize_hotzone_origin(seam)
                    } else {
                        sidebar_resize_hotzone_origin(seam)
                    });
                    if left {
                        edge.left(offset)
                    } else {
                        edge.right(offset)
                    }
                },
            )
        });
        let content_press = (overlay_open && !env.chrome_locked).then(|| {
            div()
                .absolute()
                .inset_0()
                .capture_any_mouse_down(cx.listener(|host, _, window, cx| {
                    host.request(ShellRequest::DismissOverlay, window, cx)
                }))
        });
        RailElements {
            drawer,
            handle,
            floating: overlay_mounted,
            floating_open: overlay_open,
            overlay_motion: overlay_mounted.then(|| (self.motion.clone(), edge)),
            content_press,
            width: if overlay_mounted {
                overlay_width
            } else {
                env.tokens.metrics.activity_bar_width + if visible { width } else { 0. }
            },
        }
    }
}

#[derive(Default)]
pub struct RailElements {
    pub(crate) floating: bool,
    pub(crate) floating_open: bool,
    pub(crate) overlay_motion: Option<(SidebarMotion, DrawerEdge)>,
    pub(crate) content_press: Option<gpui::Div>,
    pub(crate) width: f32,
    pub(crate) drawer: Option<AnyElement>,
    pub(crate) handle: Option<AnyElement>,
}

pub struct WorkspaceRails {
    pub toolbar_menu: Option<crate::toolbar_menu::ToolbarMenu>,
    pub left: RailState,
    pub right: RailState,
    pub section: SidebarSection,
    pub context_panel: ContextSidebarPanel,
    return_focus: Option<gpui::WeakFocusHandle>,
    section_generation: u64,
    section_transition: Option<(SidebarSection, u64)>,
}

impl WorkspaceRails {
    pub fn new(
        left: RailState,
        right: RailState,
        section: SidebarSection,
        context_panel: ContextSidebarPanel,
    ) -> Self {
        Self {
            left,
            right,
            toolbar_menu: None,
            section,
            context_panel,
            return_focus: None,
            section_generation: 0,
            section_transition: None,
        }
    }

    pub fn select_section(&mut self, section: SidebarSection, tokens: &ThemeTokens) -> Option<u64> {
        let previous = self.section.panel();
        if previous != section.panel() {
            self.left.generation = self.left.generation.wrapping_add(1);
        }
        self.section = section;
        let panel = section.panel();
        self.section_transition =
            (!self.left.collapsed() && previous != panel && tokens.motion.enabled).then(|| {
                self.section_generation = self.section_generation.wrapping_add(1);
                (panel, self.section_generation)
            });
        self.section_transition.map(|(_, generation)| generation)
    }

    pub fn section_transition(&self, panel: SidebarSection) -> Option<u64> {
        self.section_transition
            .filter(|(current, _)| *current == panel)
            .map(|(_, generation)| generation)
    }

    pub fn finish_section_transition(&mut self, generation: u64) -> bool {
        if self
            .section_transition
            .is_some_and(|(_, current)| current == generation)
        {
            self.section_transition = None;
            return true;
        }
        false
    }

    pub fn resizing_side(&self) -> Option<RailSide> {
        if self.left.resizing {
            Some(RailSide::Left)
        } else if self.right.resizing {
            Some(RailSide::Right)
        } else {
            None
        }
    }
    pub fn rail_mut(&mut self, side: RailSide) -> &mut RailState {
        match side {
            RailSide::Left => &mut self.left,
            RailSide::Right => &mut self.right,
        }
    }

    pub fn from_settings(
        ui: &oxideterm_settings::SidebarUiState,
        assistant: bool,
        tools: bool,
        tokens: &ThemeTokens,
    ) -> Self {
        let left = RailState::new(
            RailSide::Left,
            ui.width as f32,
            ui.collapsed,
            ui.navigation_hidden,
            ui.navigation_floating || ui.zen_mode,
            tokens,
        );
        let right = RailState::new(
            RailSide::Right,
            ui.ai_sidebar_width as f32,
            ui.ai_sidebar_collapsed,
            ui.tools_hidden,
            ui.tools_floating || ui.zen_mode,
            tokens,
        );
        let panel = if assistant && (ui.context_panel == "assistant" || !tools) {
            ContextSidebarPanel::Assistant
        } else {
            ContextSidebarPanel::HostTools
        };
        let section = match SidebarSection::from_settings_key(&ui.active_section).panel() {
            SidebarSection::Forwards => SidebarSection::Sessions,
            section => section,
        };
        Self::new(left, right, section, panel)
    }

    pub fn restore_layout(
        &mut self,
        ui: &oxideterm_settings::SidebarUiState,
        assistant: bool,
        tools: bool,
        tokens: &ThemeTokens,
    ) {
        let mut next = Self::from_settings(ui, assistant, tools, tokens);
        next.left.generation = self.left.generation.wrapping_add(1);
        next.right.generation = self.right.generation.wrapping_add(1);
        next.section_generation = self.section_generation.wrapping_add(1);
        *self = next;
    }
    pub fn write_settings(&self, ui: &mut oxideterm_settings::SidebarUiState) {
        if ui.zen_mode {
            return;
        }
        ui.navigation_floating = self.left.floating;
        ui.tools_floating = self.right.floating;
        ui.navigation_hidden = self.left.hidden && !self.left.floating;
        ui.tools_hidden = self.right.hidden && !self.right.floating;
        ui.collapsed = self.left.collapsed;
        ui.ai_sidebar_collapsed = self.right.collapsed;
        ui.width = self.left.preferred_width.round() as i64;
        ui.ai_sidebar_width = self.right.preferred_width.round() as i64;
        ui.active_section = self.section.panel().as_settings_key().into();
        ui.context_panel = match self.context_panel {
            ContextSidebarPanel::Assistant => "assistant",
            ContextSidebarPanel::HostTools => "host_tools",
        }
        .into();
    }

    pub fn floating(&self) -> bool {
        self.left.floating() || self.right.floating()
    }

    pub fn toggle_floating(&mut self, tokens: &ThemeTokens) -> bool {
        let next = !self.floating();
        self.left.set_floating(next, tokens);
        self.right.set_floating(next, tokens);
        next
    }

    pub fn titlebar_floating_button<H: ShellHost>(
        &self,
        style: crate::titlebar::TitlebarStyle,
        env: &ShellEnvironment,
        cx: &Context<H>,
    ) -> (f32, AnyElement) {
        let floating = self.floating();
        let t = env.tokens;
        let label = env.i18n.t(if floating {
            "sidebar.actions.pin"
        } else {
            "sidebar.actions.float"
        });
        let glyph = svg()
            .path(LucideIcon::Layers.path())
            .size(px(t.metrics.sidebar_action_icon_size))
            .text_color(rgb(if floating { t.ui.accent } else { style.text }));
        let owner = cx.weak_entity();
        let locked = env.chrome_locked;
        let mut options = IconButtonOptions::opaque_toolbar(style.button_size, ButtonRadius::Md);
        options.disabled = locked;
        if floating {
            options.has_background = true;
            options.background = Some(rgba((t.ui.accent << 8) | 0x1a));
            options.hover_background = Some(rgba((t.ui.accent << 8) | 0x26));
        }
        let width = style.button_size + style.button_padding * 2.0;
        let button = div()
            .flex_none()
            .px(px(style.button_padding))
            .child(
                icon_button(&t, glyph.into_any_element(), options)
                    .id("sidebar-floating-toggle")
                    .debug_selector(|| "sidebar-floating-toggle".into())
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(t, label.clone(), None, cx)
                    })
                    .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
                        if !locked {
                            let _ = owner.update(cx, |host, cx| {
                                host.request(ShellRequest::ToggleFloating, w, cx)
                            });
                        }
                    })
                    .when(!locked, |b| {
                        b.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|host, _, w, cx| {
                                host.request(ShellRequest::ToggleFloating, w, cx);
                                w.prevent_default();
                                cx.stop_propagation();
                            }),
                        )
                    }),
            )
            .into_any_element();
        (width, button)
    }

    pub fn titlebar_toggles<H: ShellHost>(
        &self,
        style: crate::titlebar::TitlebarStyle,
        env: &ShellEnvironment,
        cx: &Context<H>,
    ) -> [Option<(f32, AnyElement)>; 2] {
        let left = if env.swap_sidebars {
            RailSide::Right
        } else {
            RailSide::Left
        };
        let button_width = style.button_size + style.button_padding * 2.0;
        let slot = |side| {
            let rail = self.rail(side);
            // Pinned visible sidebars keep their classic rail toggle; only floating
            // or hidden sidebars place a toggle on the matching edge of the title bar.
            (rail.hidden() || rail.floating()).then(|| {
                (
                    button_width,
                    titlebar_toggle(side, !rail.hidden(), style, env, cx),
                )
            })
        };
        [slot(left), slot(left.opposite())]
    }

    pub fn tab_row<H: ShellHost>(
        &self,
        strip: AnyElement,
        first: bool,
        last: bool,
        env: &ShellEnvironment,
        cx: &Context<H>,
    ) -> AnyElement {
        let left = if env.swap_sidebars {
            RailSide::Right
        } else {
            RailSide::Left
        };
        // Server decorations and hidden client chrome leave no title bar
        // for these controls. Zen keeps only the temporary side switches.
        let fallback = !env.titlebar_visible && !env.zen_mode && !env.chrome_locked;
        let switch = |side| {
            if !env.zen_mode && !fallback {
                return None;
            }
            let rail = self.rail(side);
            (rail.hidden || rail.floating)
                .then(|| tab_row_control(toggle_button(side, !rail.hidden, false, env, cx), env))
        };
        div()
            .flex_none()
            .flex()
            .w_full()
            .min_w_0()
            .h(px(env.tokens.metrics.tabbar_height))
            .when_some(
                (env.zen_mode || fallback)
                    .then(|| oxideterm_gpui_ui::in_app_frosted_glass_blur(16.0))
                    .flatten(),
                |row, radius| row.backdrop_blur(radius),
            )
            .when(first, |row| {
                row.when(env.tab_leading_inset > 0., |row| {
                    // Extend tabbar chrome and bottom hairline under macOS traffic lights.
                    row.child(
                        div()
                            .flex_none()
                            .w(px(env.tab_leading_inset))
                            .h_full()
                            .when(env.tabbar_visible, |spacer| {
                                spacer
                                    .bg(env.chrome_background)
                                    .border_b_1()
                                    .border_color(env.divider)
                            }),
                    )
                })
                .children(switch(left))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .capture_any_mouse_down(cx.listener(|host, _, w, cx| {
                        host.request(ShellRequest::DismissOverlay, w, cx);
                    }))
                    .child(strip),
            )
            .when(last && fallback, |row| {
                let style = crate::titlebar::TitlebarStyle::new(&env.tokens);
                let (_, button) = self.titlebar_floating_button(style, env, cx);
                row.child(tab_row_control(button, env))
            })
            .when(last, |row| row.children(switch(left.opposite())))
            .into_any_element()
    }

    pub fn remember_focus(&mut self, window: &gpui::Window, cx: &gpui::App) {
        if self.overlay().is_none() {
            self.return_focus = window.focused(cx).map(|focus| focus.downgrade());
        }
    }

    pub fn restore_focus(
        &mut self,
        fallback: &gpui::FocusHandle,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        let previous = self.return_focus.take().and_then(|focus| focus.upgrade());
        window.focus(previous.as_ref().unwrap_or(fallback), cx);
    }

    pub fn overlay(&self) -> Option<RailSide> {
        if self.left.overlay_open() {
            Some(RailSide::Left)
        } else if self.right.overlay_open() {
            Some(RailSide::Right)
        } else {
            None
        }
    }

    pub fn dismiss_overlays(&mut self, tokens: &ThemeTokens) -> [Option<(RailSide, u64)>; 2] {
        let mut dismissed = [None, None];
        for (slot, side) in dismissed.iter_mut().zip([RailSide::Left, RailSide::Right]) {
            if self.rail(side).overlay_open() {
                let generation = self.rail_mut(side).toggle_whole(tokens);
                *slot = Some((side, generation));
            }
        }
        dismissed
    }

    pub fn rail(&self, side: RailSide) -> &RailState {
        match side {
            RailSide::Left => &self.left,
            RailSide::Right => &self.right,
        }
    }

    pub fn width_for_drag(
        &self,
        side: RailSide,
        requested: f32,
        viewport: f32,
        tokens: &ThemeTokens,
    ) -> f32 {
        let m = tokens.metrics;
        let width = responsive(side, requested, viewport, tokens);
        let other = match side {
            RailSide::Left => &self.right,
            RailSide::Right => &self.left,
        };
        let reserved = if self.rail(side).floating {
            if other.overlay_open() {
                other.overlay_width(tokens)
            } else {
                0.
            }
        } else {
            m.min_main_width + other.occupied_width(tokens)
        };
        let bar = if side == RailSide::Right {
            m.activity_bar_width
        } else {
            0.
        };
        width.min((viewport - reserved - bar).max(0.))
    }

    pub fn fit(&mut self, viewport: f32, tokens: &ThemeTokens) {
        let m = tokens.metrics;
        let mut remaining = viewport - m.min_main_width;
        let mut total = 0.;
        for rail in [&self.left, &self.right] {
            if !rail.floating && !rail.hidden {
                remaining -= m.activity_bar_width;
                if !rail.collapsed {
                    total += (responsive(rail.side, rail.preferred_width, viewport, tokens)
                        - if rail.side == RailSide::Left {
                            m.activity_bar_width
                        } else {
                            0.
                        })
                    .max(0.);
                }
            }
        }
        let scale = if total > 0. {
            (remaining / total).clamp(0., 1.)
        } else {
            1.
        };
        let both_floating_open = self.left.overlay_open() && self.right.overlay_open();
        let floating_scale = if both_floating_open {
            let floating_remaining = (viewport - 2. * m.activity_bar_width).max(0.);
            let floating_total: f32 = [&self.left, &self.right]
                .into_iter()
                .map(|rail| {
                    let bar = if rail.side == RailSide::Left {
                        m.activity_bar_width
                    } else {
                        0.
                    };
                    (responsive(rail.side, rail.preferred_width, viewport, tokens) - bar).max(0.)
                })
                .sum();
            if floating_total > 0. {
                (floating_remaining / floating_total).clamp(0., 1.)
            } else {
                1.
            }
        } else {
            1.
        };
        for rail in [&mut self.left, &mut self.right] {
            let mut width = responsive(rail.side, rail.preferred_width, viewport, tokens);
            let bar = if rail.side == RailSide::Left {
                m.activity_bar_width
            } else {
                0.
            };
            if rail.floating {
                if both_floating_open {
                    width = bar + (width - bar) * floating_scale;
                } else {
                    width = width.min((viewport - m.activity_bar_width + bar).max(0.));
                }
            } else if !rail.collapsed() {
                width = bar + (width - bar) * scale;
            }
            rail.display_width(width, !rail.collapsed(), tokens);
        }
    }
}

fn responsive(side: RailSide, width: f32, viewport: f32, tokens: &ThemeTokens) -> f32 {
    let (min, max) = match side {
        RailSide::Left => (
            tokens.metrics.sidebar_min_width,
            tokens.metrics.sidebar_max_width,
        ),
        RailSide::Right => (
            oxideterm_settings::AI_SIDEBAR_ABSOLUTE_MIN_WIDTH,
            oxideterm_settings::AI_SIDEBAR_ABSOLUTE_MAX_WIDTH,
        ),
    };
    clamp_responsive_sidebar_width(width, viewport, min, max)
}

pub fn sidebar_resize_hotzone_origin(seam: f32) -> f32 {
    seam - SIDEBAR_RESIZE_HOTZONE_WIDTH
}

/// Centers docked Modern sidebar resize hotzones directly over the 1px seam
/// between the navigation sidebar and the flush workbench sheet.
pub fn modern_sidebar_resize_hotzone_origin(seam: f32) -> f32 {
    seam - MODERN_SIDEBAR_RESIZE_HOTZONE_INSET
}

pub fn workspace_sidebar_resize_cursor() -> impl IntoElement {
    // The handle is above terminal cursors, but its override must end at the
    // hitbox rather than depend on a mouse-leave arriving during capture.
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            window.set_cursor_style_override(gpui::CursorStyle::ResizeColumn, &hitbox);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Keeps the captured drag above virtual lists and terminal cursor overrides.
pub fn rail_resize_capture<H: ShellHost>(cx: &Context<H>) -> AnyElement {
    div()
        .id("workspace-pointer-capture-overlay")
        .absolute()
        .inset_0()
        .cursor(CursorStyle::ResizeColumn)
        .occlude()
        .on_mouse_move(
            cx.listener(|host, event: &gpui::MouseMoveEvent, window, cx| {
                host.request(
                    if event.dragging() {
                        ShellRequest::DragResize(event.position.x)
                    } else {
                        ShellRequest::EndResize
                    },
                    window,
                    cx,
                );
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|host, _, window, cx| {
                host.request(ShellRequest::EndResize, window, cx);
                cx.stop_propagation();
            }),
        )
        .child(
            gpui::canvas(
                |_, _, _| (),
                |_, _, window, _| window.set_window_cursor_style(CursorStyle::ResizeColumn),
            )
            .absolute(),
        )
        .into_any_element()
}

pub(crate) fn toggle_button<H: ShellHost>(
    side: RailSide,
    visible: bool,
    compact: bool,
    env: &ShellEnvironment,
    cx: &Context<H>,
) -> AnyElement {
    let left = (side == RailSide::Left) != env.swap_sidebars;
    let icon = match (left, visible) {
        (true, true) => LucideIcon::PanelLeftClose,
        (true, false) => LucideIcon::PanelLeft,
        (false, true) => LucideIcon::PanelRightClose,
        (false, false) => LucideIcon::PanelRight,
    };
    let t = env.tokens;
    let dot = !visible && env.attention[usize::from(side == RailSide::Right)];
    let mut label = env.i18n.t(match (left, visible) {
        (true, true) => "sidebar.actions.hide_left",
        (true, false) => "sidebar.actions.show_left",
        (false, true) => "sidebar.actions.hide_right",
        (false, false) => "sidebar.actions.show_right",
    });
    if dot {
        label.push_str(" · ");
        label.push_str(&env.i18n.t("sidebar.actions.attention"));
    }
    let button_size = if compact {
        24.
    } else {
        t.metrics.activity_icon_size
    };
    let glyph = svg()
        .path(icon.path())
        .size(px(if t.is_modern_shell() {
            16.0
        } else {
            t.metrics.sidebar_collapse_icon_size
        }))
        .text_color(rgb(t.ui.text_muted));
    let dot_ring = if compact {
        rgb(t.ui.bg_elevated)
    } else {
        env.chrome_background
    };
    let owner = cx.weak_entity();
    icon_button(
        &t,
        glyph.into_any_element(),
        IconButtonOptions {
            radius: ButtonRadius::Md,
            hover_background: Some(rgb(t.ui.bg_hover)),
            idle_opacity: 1.,
            ..IconButtonOptions::compact(button_size)
        },
    )
    .id(side.toggle_id())
    .debug_selector(move || side.toggle_id().into())
    .relative()
    .role(gpui::Role::Button)
    .aria_label(label.clone())
    .when(dot, |b| {
        b.child(
            div()
                .debug_selector(move || {
                    if side == RailSide::Left {
                        "navigation-attention".into()
                    } else {
                        "tools-attention".into()
                    }
                })
                .absolute()
                .right(px(3.))
                .top(px(3.))
                .size(px(6.))
                .rounded_full()
                .border_1()
                .border_color(dot_ring)
                .bg(rgb(t.ui.accent)),
        )
    })
    .on_mouse_move(cx.listener(move |host, e: &gpui::MouseMoveEvent, w, cx| {
        host.request(
            ShellRequest::ShowToggleHint(side, label.clone(), e.position),
            w,
            cx,
        )
    }))
    .on_hover(cx.listener(move |host, hovered: &bool, w, cx| {
        if !hovered {
            host.request(ShellRequest::HideToggleHint(side), w, cx)
        }
    }))
    .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
        let _ = owner.update(cx, |host, cx| {
            host.request(ShellRequest::Toggle(side), w, cx)
        });
    })
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |host, _, w, cx| {
            host.request(ShellRequest::Toggle(side), w, cx);
            w.prevent_default();
            cx.stop_propagation();
        }),
    )
    .into_any_element()
}

fn tab_row_control(button: AnyElement, env: &ShellEnvironment) -> AnyElement {
    let t = env.tokens;
    div()
        .flex_none()
        .w(px(t.metrics.activity_bar_width))
        .h(px(t.metrics.tabbar_height))
        .flex()
        .items_center()
        .justify_center()
        .when(env.tabbar_visible, |cell| {
            cell.bg(env.chrome_background)
                .when(env.zen_mode || !t.is_modern_shell(), |cell| {
                    cell.border_b_1().border_color(env.divider)
                })
        })
        .child(button)
        .into_any_element()
}

fn titlebar_toggle<H: ShellHost>(
    side: RailSide,
    visible: bool,
    style: crate::titlebar::TitlebarStyle,
    env: &ShellEnvironment,
    cx: &Context<H>,
) -> AnyElement {
    let left = (side == RailSide::Left) != env.swap_sidebars;
    let icon = match (left, visible) {
        (true, true) => LucideIcon::PanelLeftClose,
        (true, false) => LucideIcon::PanelLeft,
        (false, true) => LucideIcon::PanelRightClose,
        (false, false) => LucideIcon::PanelRight,
    };
    let t = env.tokens;
    let dot = !visible && env.attention[usize::from(side == RailSide::Right)];
    let mut label = env.i18n.t(match (left, visible) {
        (true, true) => "sidebar.actions.hide_left",
        (true, false) => "sidebar.actions.show_left",
        (false, true) => "sidebar.actions.hide_right",
        (false, false) => "sidebar.actions.show_right",
    });
    if dot {
        label.push_str(" · ");
        label.push_str(&env.i18n.t("sidebar.actions.attention"));
    }
    let glyph = svg()
        .path(icon.path())
        .size(px(t.metrics.sidebar_action_icon_size))
        .text_color(rgb(style.text));
    let owner = cx.weak_entity();
    let locked = env.chrome_locked;
    div()
        .flex_none()
        .px(px(style.button_padding))
        .child(
            icon_button(
                &t,
                glyph.into_any_element(),
                IconButtonOptions {
                    disabled: locked,
                    ..IconButtonOptions::opaque_toolbar(style.button_size, ButtonRadius::Md)
                },
            )
            .id(side.toggle_id())
            .debug_selector(move || side.toggle_id().into())
            .relative()
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .when(dot, |b| {
                b.child(
                    div()
                        .debug_selector(move || {
                            if side == RailSide::Left {
                                "navigation-attention".into()
                            } else {
                                "tools-attention".into()
                            }
                        })
                        .absolute()
                        .right(px(2.))
                        .top(px(2.))
                        .size(px(6.))
                        .rounded_full()
                        .border_1()
                        .border_color(env.chrome_background)
                        .bg(rgb(t.ui.accent)),
                )
            })
            .on_mouse_move(cx.listener(move |host, e: &gpui::MouseMoveEvent, w, cx| {
                host.request(
                    ShellRequest::ShowToggleHint(side, label.clone(), e.position),
                    w,
                    cx,
                )
            }))
            .on_hover(cx.listener(move |host, hovered: &bool, w, cx| {
                if !hovered {
                    host.request(ShellRequest::HideToggleHint(side), w, cx)
                }
            }))
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
                if !locked {
                    let _ = owner.update(cx, |host, cx| {
                        host.request(ShellRequest::Toggle(side), w, cx)
                    });
                }
            })
            .when(!locked, |b| {
                b.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |host, _, w, cx| {
                        host.request(ShellRequest::Toggle(side), w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }),
                )
            }),
        )
        .into_any_element()
}

fn rail_panel_toggle<H: ShellHost>(
    side: RailSide,
    panel_open: bool,
    env: &ShellEnvironment,
    cx: &Context<H>,
) -> AnyElement {
    let left = (side == RailSide::Left) != env.swap_sidebars;
    let icon = match (left, panel_open) {
        (true, true) => LucideIcon::PanelLeftClose,
        (true, false) => LucideIcon::PanelLeft,
        (false, true) => LucideIcon::PanelRightClose,
        (false, false) => LucideIcon::PanelRight,
    };
    let t = env.tokens;
    let label = env.i18n.t(if panel_open {
        "sidebar.actions.collapse"
    } else {
        "sidebar.actions.expand"
    });
    let glyph = svg()
        .path(icon.path())
        .size(px(if t.is_modern_shell() {
            16.0
        } else {
            t.metrics.sidebar_collapse_icon_size
        }))
        .text_color(rgb(t.ui.text_muted));
    let owner = cx.weak_entity();
    let id = match side {
        RailSide::Left => "activity-rail-panel-toggle",
        RailSide::Right => "context-rail-panel-toggle",
    };
    let in_sheet =
        side == RailSide::Right && modern_context_panel_in_sheet(&t, env.zen_mode, false);
    let cell_bg = if in_sheet {
        if env.chrome_background.a >= 0.99 {
            rgb(t.ui.bg)
        } else {
            let alpha = (env.chrome_background.a.clamp(0.0, 1.0) * 255.0).round() as u32;
            rgba((t.ui.bg << 8) | alpha)
        }
    } else {
        env.chrome_background
    };
    div()
        .flex_none()
        .w(px(t.metrics.activity_bar_width))
        .h(px(t.metrics.tabbar_height))
        .flex()
        .items_center()
        .justify_center()
        .when(env.tabbar_visible, |cell| {
            cell.bg(cell_bg).when(!t.is_modern_shell(), |cell| {
                cell.border_b_1().border_color(env.divider)
            })
        })
        .child(
            icon_button(
                &t,
                glyph.into_any_element(),
                IconButtonOptions {
                    radius: ButtonRadius::Md,
                    hover_background: Some(rgb(t.ui.bg_hover)),
                    idle_opacity: 1.,
                    ..IconButtonOptions::compact(t.metrics.activity_icon_size)
                },
            )
            .id(id)
            .active(|style| style.opacity(0.76))
            .debug_selector(move || id.into())
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .on_mouse_move(cx.listener(move |host, e: &gpui::MouseMoveEvent, w, cx| {
                host.request(
                    ShellRequest::ShowToggleHint(side, label.clone(), e.position),
                    w,
                    cx,
                )
            }))
            .on_hover(cx.listener(move |host, hovered: &bool, w, cx| {
                if !hovered {
                    host.request(ShellRequest::HideToggleHint(side), w, cx)
                }
            }))
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, w, cx| {
                let _ = owner.update(cx, |host, cx| {
                    host.request(ShellRequest::TogglePanel(side), w, cx)
                });
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host, _, w, cx| {
                    host.request(ShellRequest::TogglePanel(side), w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }),
            ),
        )
        .into_any_element()
}

pub fn activity_rail<H: ShellHost>(
    side: RailSide,
    floating: bool,
    panel_open: bool,
    body: impl IntoElement,
    env: &ShellEnvironment,
    cx: &Context<H>,
) -> AnyElement {
    div()
        .w(px(env.tokens.metrics.activity_bar_width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .when(!floating, |bar| {
            bar.when_some(
                oxideterm_gpui_ui::in_app_frosted_glass_blur(16.),
                |bar, radius| bar.backdrop_blur(radius),
            )
            .capture_any_mouse_down(
                cx.listener(|host, _, w, cx| host.request(ShellRequest::DismissOverlay, w, cx)),
            )
            .child(rail_panel_toggle(side, panel_open, env, cx))
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |host, event: &gpui::MouseDownEvent, w, cx| {
                use crate::toolbar_menu::Area;
                let area = match side {
                    RailSide::Left => Area::Navigation,
                    RailSide::Right => Area::Tools,
                };
                host.request(ShellRequest::CustomizeToolbar(area, event.position), w, cx);
                cx.stop_propagation();
            }),
        )
        .child(body)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_settings::SidebarUiState;
    use oxideterm_theme::default_tokens;

    #[test]
    fn hidden_rails_restore_icons_and_overlay_reopens_without_reserving_space() {
        let tokens = default_tokens();
        let mut ui = SidebarUiState {
            collapsed: true,
            ..Default::default()
        };
        let mut rails = WorkspaceRails::from_settings(&ui, true, true, &tokens);
        assert_eq!(
            rails.left.occupied_width(&tokens) + rails.right.occupied_width(&tokens),
            84.
        );
        for side in [RailSide::Left, RailSide::Right] {
            rails.rail_mut(side).toggle_whole(&tokens);
            assert_eq!(rails.rail(side).occupied_width(&tokens), 0.);
        }
        rails.write_settings(&mut ui);
        let mut restored = WorkspaceRails::from_settings(&ui, true, true, &tokens);
        restored.left.toggle_whole(&tokens);
        assert_eq!(restored.left.occupied_width(&tokens), 42.);
        assert_eq!(restored.right.occupied_width(&tokens), 0.);
        restored.left.set_collapsed(false, &tokens);
        assert_eq!(restored.left.occupied_width(&tokens), 300.);
        restored.left.toggle_pin(&tokens);
        let first = restored.left.overlay_generation().unwrap();
        restored.left.begin_resize(&tokens);
        restored.left.set_width(360., true, &tokens);
        restored.left.end_resize();
        assert_eq!(restored.left.overlay_generation(), Some(first));
        assert_eq!(restored.left.occupied_width(&tokens), 0.);
        let [Some((dismissed, dismiss_gen)), None] = restored.dismiss_overlays(&tokens) else {
            panic!("expected left overlay to dismiss");
        };
        assert_eq!(dismissed, RailSide::Left);
        assert_eq!(restored.overlay(), None);
        assert!(restored.left.overlay_mounted() && restored.left.rail_mounted());
        restored.left.toggle_whole(&tokens);
        // Reopening mid-exit invalidates the pending unmount timer.
        assert!(!restored.left.finish_collapse(dismiss_gen));
        assert_ne!(restored.left.overlay_generation().unwrap(), first);
        let [Some((_, close_gen)), None] = restored.dismiss_overlays(&tokens) else {
            panic!("expected left overlay to dismiss");
        };
        assert!(restored.left.finish_collapse(close_gen));
        assert!(!restored.left.overlay_mounted() && !restored.left.rail_mounted());
        restored.left.toggle_whole(&tokens);
        restored.write_settings(&mut ui);
        restored.restore_layout(&ui, true, true, &tokens);
        assert!(restored.left.floating() && restored.left.hidden());
        assert_eq!(restored.overlay(), None);
        restored.left.toggle_whole(&tokens);
        assert_eq!(restored.overlay(), Some(RailSide::Left));
        restored.left.toggle_pin(&tokens);
        assert_eq!(restored.left.occupied_width(&tokens), 360.);
        // Global floating toggle preserves per-side pinned collapse preferences,
        // and both floating overlays can stay open concurrently without overlapping.
        assert!(restored.toggle_floating(&tokens));
        assert!(restored.floating());
        assert_eq!(
            restored.left.occupied_width(&tokens) + restored.right.occupied_width(&tokens),
            0.
        );
        restored.left.toggle_whole(&tokens);
        restored.right.toggle_whole(&tokens);
        assert!(restored.left.overlay_open() && restored.right.overlay_open());
        restored.fit(500., &tokens);
        assert!(
            restored.left.overlay_width(&tokens) + restored.right.overlay_width(&tokens) <= 500.01
        );
        let dismissed = restored.dismiss_overlays(&tokens);
        assert!(dismissed[0].is_some() && dismissed[1].is_some());
        assert_eq!(restored.overlay(), None);
        restored.fit(1400., &tokens);
        assert!(!restored.toggle_floating(&tokens));
        assert!(!restored.floating());
        assert_eq!(restored.left.occupied_width(&tokens), 360.);
        assert_eq!(restored.right.occupied_width(&tokens), 42.);
    }

    #[test]
    fn fitting_two_panels_and_resizing_in_zen_preserve_normal_preferences() {
        let t = default_tokens();
        let mut ui = SidebarUiState {
            width: 400,
            ai_sidebar_width: 370,
            ai_sidebar_collapsed: false,
            active_section: "session_manager".into(),
            context_panel: "assistant".into(),
            ..Default::default()
        };
        let mut rails = WorkspaceRails::from_settings(&ui, false, true, &t);
        assert_eq!(rails.context_panel, ContextSidebarPanel::HostTools);
        rails.fit(850., &t);
        assert!(
            (850.
                - rails.left.occupied_width(&t)
                - rails.right.occupied_width(&t)
                - t.metrics.min_main_width)
                .abs()
                < 0.01
        );
        rails.write_settings(&mut ui);
        assert_eq!((ui.width, ui.ai_sidebar_width), (400, 370));
        rails.fit(1400., &t);
        assert_eq!((rails.left.width(), rails.right.width()), (400., 370.));
        assert_eq!(rails.width_for_drag(RailSide::Left, 600., 1100., &t), 448.);
        ui.zen_mode = true;
        rails.restore_layout(&ui, true, true, &t);
        rails.left.toggle_whole(&t);
        rails.select_section(SidebarSection::Sessions, &t);
        rails.left.set_width(510., true, &t);
        assert_eq!(
            rails.left.occupied_width(&t) + rails.right.occupied_width(&t),
            0.
        );
        rails.write_settings(&mut ui);
        ui.zen_mode = false;
        rails.restore_layout(&ui, true, true, &t);
        assert_eq!(rails.section, SidebarSection::Connections);
        assert_eq!(rails.left.occupied_width(&t), 400.);
        assert_eq!(rails.right.occupied_width(&t), 412.);
    }
}
