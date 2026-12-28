use super::ContextSidebarTool;
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_settings::SidebarUiState;
use oxideterm_theme::UiMetrics;
pub mod view;

pub const TOOLS: [ContextSidebarTool; 12] = [
    ContextSidebarTool::Monitor,
    ContextSidebarTool::Processes,
    ContextSidebarTool::Gpu,
    ContextSidebarTool::Container,
    ContextSidebarTool::Services,
    ContextSidebarTool::Logs,
    ContextSidebarTool::Ports,
    ContextSidebarTool::Tmux,
    ContextSidebarTool::Filesystems,
    ContextSidebarTool::Schedules,
    ContextSidebarTool::Packages,
    ContextSidebarTool::Redis,
];

pub const MONITORING_TOOL_COUNT: usize = 4;
pub const OPERATIONS_TOOL_END: usize = 8;

/// Synthetic toolbar customization menu item ID toggling grouped vs flat host-tool rail.
pub const GROUP_HOST_TOOLS_MENU_ID: &str = "__group_host_tools__";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HostToolGroup {
    Monitoring,
    Operations,
    Tools,
}

impl HostToolGroup {
    pub const ALL: [Self; 3] = [Self::Monitoring, Self::Operations, Self::Tools];

    pub const fn index(self) -> usize {
        match self {
            Self::Monitoring => 0,
            Self::Operations => 1,
            Self::Tools => 2,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Monitoring => "group:monitoring",
            Self::Operations => "group:operations",
            Self::Tools => "group:tools",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Monitoring => "sidebar.panels.group_monitoring",
            Self::Operations => "sidebar.panels.group_operations",
            Self::Tools => "sidebar.panels.group_tools",
        }
    }

    pub const fn icon(self) -> LucideIcon {
        match self {
            Self::Monitoring => LucideIcon::Activity,
            Self::Operations => LucideIcon::Layers,
            Self::Tools => LucideIcon::Wrench,
        }
    }

    pub fn tools(self) -> &'static [ContextSidebarTool] {
        match self {
            Self::Monitoring => &TOOLS[..MONITORING_TOOL_COUNT],
            Self::Operations => &TOOLS[MONITORING_TOOL_COUNT..OPERATIONS_TOOL_END],
            Self::Tools => &TOOLS[OPERATIONS_TOOL_END..],
        }
    }
}

impl ContextSidebarTool {
    pub const fn group(self) -> HostToolGroup {
        match self {
            Self::Monitor | Self::Processes | Self::Gpu | Self::Container => {
                HostToolGroup::Monitoring
            }
            Self::Services | Self::Logs | Self::Ports | Self::Tmux => HostToolGroup::Operations,
            Self::Filesystems | Self::Schedules | Self::Packages | Self::Redis => {
                HostToolGroup::Tools
            }
        }
    }

    pub fn from_settings_key(key: &str) -> Option<Self> {
        TOOLS
            .into_iter()
            .find(|&tool| oxideterm_settings::HostToolId::from(tool).as_str() == key)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RailEntry {
    Group(HostToolGroup),
    Tool(ContextSidebarTool),
}

impl RailEntry {
    pub fn icon(self) -> LucideIcon {
        match self {
            Self::Group(group) => group.icon(),
            Self::Tool(tool) => tool.icon(),
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Group(group) => group.label_key(),
            Self::Tool(tool) => tool.label_key(),
        }
    }
}

/// The visible prefix and More overflow always share a single ordering, including keyboard navigation.
pub struct ToolOrder {
    entries: Vec<RailEntry>,
    visible_prefix: usize,
    separators: Vec<usize>,
    assistant: bool,
    grouped: bool,
}

impl ToolOrder {
    pub fn from_sidebar(sidebar: &SidebarUiState) -> Self {
        if sidebar.group_host_tools {
            Self::grouped(
                &sidebar.hidden_toolbar_items.tools,
                &sidebar.pinned_host_tools,
            )
        } else {
            Self::new(&sidebar.hidden_toolbar_items.tools)
        }
    }

    pub fn grouped(hidden: &std::collections::BTreeSet<String>, pinned_ids: &[String]) -> Self {
        let mut visible_groups = Vec::with_capacity(HostToolGroup::ALL.len());
        let mut hidden_groups = Vec::new();
        for group in HostToolGroup::ALL {
            if hidden.contains(group.id()) {
                hidden_groups.push(RailEntry::Group(group));
            } else {
                visible_groups.push(RailEntry::Group(group));
            }
        }
        let mut pinned_tools = Vec::new();
        for id in pinned_ids {
            if let Some(tool) = ContextSidebarTool::from_settings_key(id) {
                let entry = RailEntry::Tool(tool);
                if !pinned_tools.contains(&entry) {
                    pinned_tools.push(entry);
                }
            }
        }
        let group_count = visible_groups.len();
        let mut entries = visible_groups;
        let mut separators = Vec::new();
        if group_count > 0 && !pinned_tools.is_empty() {
            separators.push(group_count);
        }
        entries.extend(pinned_tools);
        let visible_prefix = entries.len();
        entries.extend(hidden_groups);
        Self {
            entries,
            visible_prefix,
            separators,
            assistant: !hidden.contains("ai"),
            grouped: true,
        }
    }

    pub fn new(hidden: &std::collections::BTreeSet<String>) -> Self {
        let mut visible = Vec::with_capacity(TOOLS.len());
        let mut hidden_entries = Vec::new();
        let mut monitoring = 0usize;
        let mut operations = 0usize;
        for (index, tool) in TOOLS.into_iter().enumerate() {
            let entry = RailEntry::Tool(tool);
            if hidden.contains(oxideterm_settings::HostToolId::from(tool).as_str()) {
                hidden_entries.push(entry);
            } else {
                visible.push(entry);
                if index < MONITORING_TOOL_COUNT {
                    monitoring += 1;
                } else if index < OPERATIONS_TOOL_END {
                    operations += 1;
                }
            }
        }
        let visible_prefix = visible.len();
        let mut separators = Vec::new();
        if monitoring > 0 && monitoring < visible_prefix {
            separators.push(monitoring);
        }
        let ops_boundary = monitoring + operations;
        if operations > 0 && ops_boundary > 0 && ops_boundary < visible_prefix {
            separators.push(ops_boundary);
        }
        visible.extend(hidden_entries);
        Self {
            entries: visible,
            visible_prefix,
            separators,
            assistant: !hidden.contains("ai"),
            grouped: false,
        }
    }

    pub fn is_grouped(&self) -> bool {
        self.grouped
    }

    pub fn has_pinned_tool(&self, tool: ContextSidebarTool) -> bool {
        self.grouped && self.entries[..self.visible_prefix].contains(&RailEntry::Tool(tool))
    }

    pub(crate) fn has_separator_before(&self, index: usize) -> bool {
        index > 0 && self.separators.contains(&index)
    }

    fn visible_tool_count(
        &self,
        available_height: f32,
        row_height: f32,
        separator_height: f32,
    ) -> usize {
        (0..=self.visible_prefix)
            .rev()
            .find(|&count| {
                let more = if count < self.entries.len() {
                    row_height
                } else {
                    0.
                };
                self.tool_stack_height(count, row_height, separator_height) + more
                    <= available_height
            })
            .unwrap_or(0)
    }

    fn tool_stack_height(&self, count: usize, row_height: f32, separator_height: f32) -> f32 {
        let groups = self.separators.iter().filter(|&&sep| sep < count).count();
        let assistant = usize::from(self.assistant);
        (count + assistant) as f32 * row_height + (assistant + groups) as f32 * separator_height
    }

    pub fn overflow_entries(&self, visible: usize) -> &[RailEntry] {
        &self.entries[visible..]
    }
}

pub fn menu_items(
    mut emit: impl FnMut(Option<(&'static str, String)>),
    i18n: &oxideterm_i18n::I18n,
    available: bool,
    lock: bool,
    grouped: bool,
) {
    if available {
        emit(Some((
            GROUP_HOST_TOOLS_MENU_ID,
            i18n.t("sidebar.actions.group_host_tools"),
        )));
        emit(None);
    }
    emit(Some(("ai", i18n.t("sidebar.panels.ai"))));
    if available {
        if grouped {
            for group in HostToolGroup::ALL {
                emit(Some((group.id(), i18n.t(group.label_key()))));
            }
        } else {
            emit(None);
            for (index, tool) in TOOLS.into_iter().enumerate() {
                if index == MONITORING_TOOL_COUNT || index == OPERATIONS_TOOL_END {
                    emit(None);
                }
                emit(Some((
                    oxideterm_settings::HostToolId::from(tool).as_str(),
                    i18n.t(tool.label_key()),
                )));
            }
        }
    }
    if lock {
        emit(None);
        emit(Some((
            "app_lock",
            i18n.t("settings_view.general.app_lock_title"),
        )));
    }
}

pub enum OverflowKey {
    Inactive,
    Consumed,
    Activate(RailEntry),
}

/// Resolve the highlight by entry identity again after a rail resize.
pub fn overflow_key<H: 'static>(
    options: &[RailEntry],
    key: &str,
    highlighted: &mut Option<RailEntry>,
    scroll: &gpui::ScrollHandle,
    cx: &mut gpui::Context<H>,
) -> OverflowKey {
    use oxideterm_gpui_ui::select::{OpenSelectKey, open_select_key};
    if options.is_empty() {
        *highlighted = None;
        return OverflowKey::Inactive;
    }
    let index = options
        .iter()
        .position(|t| Some(*t) == *highlighted)
        .unwrap_or(0);
    match open_select_key(key, index, options.len()) {
        Some(OpenSelectKey::Dismiss) => *highlighted = None,
        Some(OpenSelectKey::Activate(i)) => {
            *highlighted = None;
            return OverflowKey::Activate(options[i]);
        }
        Some(OpenSelectKey::Highlight(i)) => {
            *highlighted = Some(options[i]);
            scroll.scroll_to_item(i);
        }
        None => return OverflowKey::Consumed,
    }
    cx.notify();
    OverflowKey::Consumed
}

pub const DIVIDER_MARGIN: f32 = 2.0;

pub fn separator_height(metrics: UiMetrics) -> f32 {
    metrics.divider_height + metrics.activity_icon_gap + 2.0 * DIVIDER_MARGIN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_the_rail_moves_only_trailing_tools_into_more() {
        let order = ToolOrder::new(&Default::default());
        let row_height = 40.0;
        let separator_height = 9.0;
        let stack = |count| order.tool_stack_height(count, row_height, separator_height);
        // All tools fit exactly (AI + 4 monitoring + 4 operations + 4 resources,
        // separated by 3 dividers) without reserving an unnecessary More button.
        let tall = 13.0 * row_height + 3.0 * separator_height;
        assert_eq!(
            order.visible_tool_count(tall, row_height, separator_height),
            TOOLS.len()
        );
        assert_eq!(order.overflow_entries(TOOLS.len()), &[] as &[RailEntry]);
        assert_eq!(
            order.visible_tool_count(tall + 200.0, row_height, separator_height),
            TOOLS.len()
        );
        // Once the stack no longer fits, More needs a row of its own and only
        // trailing tools move into it.
        let tight = order.visible_tool_count(tall - 1.0, row_height, separator_height);
        assert_eq!(tight, 10);
        assert_eq!(
            order.overflow_entries(tight),
            [
                RailEntry::Tool(ContextSidebarTool::Packages),
                RailEntry::Tool(ContextSidebarTool::Redis),
            ]
        );
        // Below the group divider only leading monitoring tools stay visible.
        let below_divider = order.visible_tool_count(
            stack(MONITORING_TOOL_COUNT) - 1.0,
            row_height,
            separator_height,
        );
        assert!(below_divider < MONITORING_TOOL_COUNT);
        assert_eq!(
            order.overflow_entries(below_divider),
            TOOLS[below_divider..]
                .iter()
                .copied()
                .map(RailEntry::Tool)
                .collect::<Vec<_>>()
        );
        assert_eq!(order.visible_tool_count(80.0, 40.0, 9.0), 0);
        let custom = ToolOrder::new(&["ai".to_string(), "monitor".to_string()].into());
        let count = custom.visible_tool_count(tall, row_height, separator_height);
        assert_eq!(
            custom.overflow_entries(count),
            &[RailEntry::Tool(ContextSidebarTool::Monitor)]
        );
        assert_eq!(
            &custom.entries[..2],
            &[
                RailEntry::Tool(ContextSidebarTool::Processes),
                RailEntry::Tool(ContextSidebarTool::Gpu),
            ]
        );
        assert_eq!(
            custom.visible_tool_count(row_height * 4., row_height, separator_height),
            3
        );
    }

    #[test]
    fn grouped_rail_shows_three_groups_plus_pinned_shortcuts_and_hides_toggled_groups() {
        let grouped = ToolOrder::grouped(
            &Default::default(),
            &["container".to_string(), "redis".to_string()],
        );
        assert_eq!(
            grouped.entries,
            vec![
                RailEntry::Group(HostToolGroup::Monitoring),
                RailEntry::Group(HostToolGroup::Operations),
                RailEntry::Group(HostToolGroup::Tools),
                RailEntry::Tool(ContextSidebarTool::Container),
                RailEntry::Tool(ContextSidebarTool::Redis),
            ]
        );
        assert!(grouped.has_separator_before(3));
        assert!(!grouped.has_separator_before(1));
        assert!(grouped.has_pinned_tool(ContextSidebarTool::Container));
        assert!(!grouped.has_pinned_tool(ContextSidebarTool::Monitor));

        let with_hidden_group = ToolOrder::grouped(
            &["group:tools".to_string()].into(),
            &["container".to_string()],
        );
        let count = with_hidden_group.visible_tool_count(600.0, 40.0, 9.0);
        assert_eq!(count, 3);
        assert_eq!(
            with_hidden_group.overflow_entries(count),
            &[RailEntry::Group(HostToolGroup::Tools)]
        );
    }
}
