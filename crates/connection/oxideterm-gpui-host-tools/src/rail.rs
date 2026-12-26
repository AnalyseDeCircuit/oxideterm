use super::ContextSidebarTool;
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

/// The pinned prefix and More always share a single ordering, including keyboard navigation.
pub struct ToolOrder {
    tools: [ContextSidebarTool; TOOLS.len()],
    pinned: usize,
    monitoring: usize,
    operations: usize,
    assistant: bool,
}

impl ToolOrder {
    pub fn new(hidden: &std::collections::BTreeSet<String>) -> Self {
        let mut order = Self {
            tools: TOOLS,
            pinned: TOOLS.len(),
            monitoring: MONITORING_TOOL_COUNT,
            operations: OPERATIONS_TOOL_END - MONITORING_TOOL_COUNT,
            assistant: !hidden.contains("ai"),
        };
        if !hidden.is_empty() {
            order.pinned = 0;
            order.monitoring = 0;
            order.operations = 0;
            for (index, tool) in TOOLS.into_iter().enumerate() {
                if !hidden.contains(oxideterm_settings::HostToolId::from(tool).as_str()) {
                    order.tools[order.pinned..=index].rotate_right(1);
                    order.pinned += 1;
                    if index < MONITORING_TOOL_COUNT {
                        order.monitoring += 1;
                    } else if index < OPERATIONS_TOOL_END {
                        order.operations += 1;
                    }
                }
            }
        }
        order
    }

    pub(crate) fn has_separator_before(&self, index: usize) -> bool {
        if index == 0 {
            return false;
        }
        let ops_boundary = self.monitoring + self.operations;
        (self.monitoring > 0 && index == self.monitoring)
            || (self.operations > 0 && ops_boundary > 0 && index == ops_boundary)
    }

    fn visible_tool_count(
        &self,
        available_height: f32,
        row_height: f32,
        separator_height: f32,
    ) -> usize {
        (0..=self.pinned)
            .rev()
            .find(|&count| {
                let more = if count < TOOLS.len() { row_height } else { 0. };
                self.tool_stack_height(count, row_height, separator_height) + more
                    <= available_height
            })
            .unwrap_or(0)
    }

    fn tool_stack_height(&self, count: usize, row_height: f32, separator_height: f32) -> f32 {
        let monitoring_sep = usize::from(self.monitoring > 0 && count > self.monitoring);
        let ops_boundary = self.monitoring + self.operations;
        let operations_sep =
            usize::from(self.operations > 0 && ops_boundary > 0 && count > ops_boundary);
        let groups = monitoring_sep + operations_sep;
        let assistant = usize::from(self.assistant);
        (count + assistant) as f32 * row_height + (assistant + groups) as f32 * separator_height
    }

    pub fn overflow_tools(&self, visible: usize) -> &[ContextSidebarTool] {
        &self.tools[visible..]
    }
}

pub fn menu_items(
    mut emit: impl FnMut(Option<(&'static str, String)>),
    i18n: &oxideterm_i18n::I18n,
    available: bool,
    lock: bool,
) {
    emit(Some(("ai", i18n.t("sidebar.panels.ai"))));
    if available {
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
    Activate(ContextSidebarTool),
}

/// Resolve the highlight by tool identity again after a rail resize.
pub fn overflow_key<H: 'static>(
    options: &[ContextSidebarTool],
    key: &str,
    highlighted: &mut Option<ContextSidebarTool>,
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
        assert_eq!(
            order.overflow_tools(TOOLS.len()),
            &[] as &[ContextSidebarTool]
        );
        assert_eq!(
            order.visible_tool_count(tall + 200.0, row_height, separator_height),
            TOOLS.len()
        );
        // Once the stack no longer fits, More needs a row of its own and only
        // trailing tools move into it.
        let tight = order.visible_tool_count(tall - 1.0, row_height, separator_height);
        assert_eq!(tight, 10);
        assert_eq!(
            order.overflow_tools(tight),
            [ContextSidebarTool::Packages, ContextSidebarTool::Redis]
        );
        // Below the group divider only leading monitoring tools stay visible.
        let below_divider = order.visible_tool_count(
            stack(MONITORING_TOOL_COUNT) - 1.0,
            row_height,
            separator_height,
        );
        assert!(below_divider < MONITORING_TOOL_COUNT);
        assert_eq!(
            order.overflow_tools(below_divider),
            TOOLS[below_divider..].to_vec()
        );
        assert_eq!(order.visible_tool_count(80.0, 40.0, 9.0), 0);
        let custom = ToolOrder::new(&["ai".to_string(), "monitor".to_string()].into());
        let count = custom.visible_tool_count(tall, row_height, separator_height);
        assert_eq!(custom.overflow_tools(count), &[ContextSidebarTool::Monitor]);
        assert_eq!(
            &custom.tools[..2],
            &[ContextSidebarTool::Processes, ContextSidebarTool::Gpu]
        );
        assert_eq!(
            custom.visible_tool_count(row_height * 4., row_height, separator_height),
            3
        );
    }
}
