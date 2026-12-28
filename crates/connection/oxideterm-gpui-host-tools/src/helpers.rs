use super::*;

use oxideterm_topology::TopologyViewStatus;

pub(crate) fn host_tools_row_id(
    kind: &'static str,
    connection_id: &str,
    resource_id: impl Into<SharedString>,
) -> gpui::ElementId {
    // Native tooltip state belongs to a resource, even when rows reorder or hosts switch.
    let connection = gpui::ElementId::from((gpui::ElementId::from(kind), connection_id.to_owned()));
    (connection, resource_id).into()
}

pub fn host_tools_tooltip_icon_button(
    tokens: &ThemeTokens,
    icon: &'static str,
    icon_size: f32,
    icon_color: Rgba,
    options: oxideterm_gpui_ui::button::IconButtonOptions,
    tooltip: String,
    element_id_prefix: &'static str,
    flex_none: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    oxideterm_gpui_ui::button::icon_button_with_tooltip(
        tokens,
        icon,
        icon_size,
        icon_color,
        options,
        tooltip,
        element_id_prefix,
        flex_none,
        listener,
    )
}

/// Same button with an explicit element id, so a virtualized row can scope the
/// control to the resource it belongs to instead of a recycled slot.
pub(crate) fn host_tools_scoped_tooltip_icon_button(
    tokens: &ThemeTokens,
    icon_path: &'static str,
    icon_size: f32,
    icon_color: Rgba,
    options: oxideterm_gpui_ui::button::IconButtonOptions,
    tooltip: String,
    element_id: gpui::ElementId,
    flex_none: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let actionable = !(options.disabled || options.loading);
    let tooltip_label = tooltip.clone();
    let aria_label = tooltip;
    let tooltip_tokens = *tokens;

    oxideterm_gpui_ui::button::icon_button(
        tokens,
        svg()
            .path(icon_path)
            .size(px(icon_size))
            .text_color(icon_color)
            .into_any_element(),
        options,
    )
    .id(element_id)
    .role(gpui::Role::Button)
    .aria_label(aria_label)
    .tooltip(move |_window, cx| {
        oxideterm_gpui_ui::tooltip::tooltip_view(tooltip_tokens, tooltip_label.clone(), None, cx)
    })
    .when(actionable, |button| {
        button.on_mouse_down(MouseButton::Left, listener)
    })
    .when(!actionable, |button| {
        button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
    })
    .when(flex_none, |button| button.flex_none())
    .into_any_element()
}

pub fn host_tools_center_state(
    icon: &'static str,
    color: u32,
    label: String,
    selectable_text: &HostToolsText,
    cx: &mut App,
) -> AnyElement {
    host_tools_center_message(icon, color, label, selectable_text, cx)
        .size_full()
        .flex_1()
        .into_any_element()
}

// Inside a scrollable diagnostic the message must leave room for its sibling actions.
pub(crate) fn host_tools_center_message(
    icon: &'static str,
    color: u32,
    label: String,
    selectable_text: &HostToolsText,
    cx: &mut App,
) -> gpui::Div {
    let label_key = label.clone();
    div()
        .p_4()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_align(gpui::TextAlign::Center)
        .text_color(rgb(color))
        .child(
            div()
                .mb_2()
                .child(render_lucide_icon(icon, 20.0, rgb(color))),
        )
        .child(div().child(selectable_text.render_label(
            HostToolsTextRole::PlainDocument,
            "monitor-center-state",
            label_key,
            label,
            color,
            cx,
        )))
}

fn has_connection_endpoint(connection: &MonitorConnectionOption) -> bool {
    #[cfg(not(target_family = "wasm"))]
    if connection.connection_id == LOCAL_HOST_CONNECTION_ID {
        return false;
    }
    !connection.host.is_empty()
}

pub(crate) fn apply_connection_labels(
    connections: &mut [MonitorConnectionOption],
    labels: &HashMap<String, String>,
) {
    for option in connections {
        if option.label.is_none() && has_connection_endpoint(option) {
            option.label = labels
                .get(&option.connection_id)
                .map(|name| name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
        }
    }
}

pub(crate) fn monitor_connection_endpoint(connection: &MonitorConnectionOption) -> Option<String> {
    if !has_connection_endpoint(connection) {
        return None;
    }
    Some(format!(
        "{}@{}:{}",
        connection.username, connection.host, connection.port
    ))
}

pub(crate) fn monitor_connection_label(connection: &MonitorConnectionOption) -> String {
    connection
        .label
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| monitor_connection_endpoint(connection))
        .unwrap_or_default()
}

// None marks a label shared by distinct connections. Repeated references
// to a single connection must not force a more verbose display name.
pub(crate) struct ConnectionLabelIndex<'a> {
    owners: HashMap<(&'a str, Option<&'a str>), Option<&'a str>>,
}

impl<'a> ConnectionLabelIndex<'a> {
    pub(crate) fn new(connections: &'a [MonitorConnectionOption]) -> Self {
        let mut owners = HashMap::new();
        for row in connections {
            let Some(label) = row.label.as_deref() else {
                continue;
            };
            let id = row.connection_id.as_str();
            for host in [None, Some(row.host.as_str())] {
                let owner = owners.entry((label, host)).or_insert(Some(id));
                if *owner != Some(id) {
                    *owner = None;
                }
            }
        }
        Self { owners }
    }

    pub(crate) fn display(&self, row: &MonitorConnectionOption) -> String {
        connection_label_with_conflicts(row, |label, host| {
            self.owners
                .get(&(label, host))
                .is_some_and(|id| *id != Some(row.connection_id.as_str()))
        })
    }
}

pub(crate) fn monitor_connection_display_label(
    connection: &MonitorConnectionOption,
    connections: &[MonitorConnectionOption],
) -> String {
    // The closed selector needs a single label, not a full menu index.
    connection_label_with_conflicts(connection, |label, host| {
        connections.iter().any(|other| {
            other.connection_id != connection.connection_id
                && other.label.as_deref() == Some(label)
                && host.is_none_or(|host| other.host == host)
        })
    })
}

fn connection_label_with_conflicts(
    connection: &MonitorConnectionOption,
    conflict: impl Fn(&str, Option<&str>) -> bool,
) -> String {
    let raw = {
        let label = monitor_connection_label(connection);
        if connection.label.is_none()
            || !has_connection_endpoint(connection)
            || !conflict(&label, None)
        {
            label
        } else if conflict(&label, Some(&connection.host))
            && let Some(endpoint) = monitor_connection_endpoint(connection)
        {
            format!("{label} ({endpoint})")
        } else {
            format!("{label} ({})", connection.host)
        }
    };
    if oxideterm_gpui_ui::privacy_mode_enabled() {
        let host = (!connection.host.trim().is_empty()).then_some(connection.host.as_str());
        oxideterm_gpui_ui::mask_display_name(&raw, host)
    } else {
        raw
    }
}

pub(crate) fn host_process_table_uses_separate_user_column(sidebar_width: f32) -> bool {
    // The default Host Tools sidebar is too narrow for Program/User/PID/CPU/Mem
    // plus action affordances. Keep User and PID on the metadata line until the
    // sidebar is wide enough for a full multi-column table.
    sidebar_width >= HOST_PROCESS_SEPARATE_USER_COLUMN_MIN_WIDTH
}

pub fn monitor_connection_selected_index(
    connections: &[MonitorConnectionOption],
    selected_id: &str,
) -> usize {
    // Radix Select opens with the current value highlighted. Keep the lookup
    // shared between pointer-open rendering and keyboard-open behavior so the
    // monitor selector cannot drift by input modality.
    connections
        .iter()
        .position(|connection| connection.connection_id == selected_id)
        .unwrap_or(0)
}

pub fn topology_transform_x(x: f32, transform: TopologyTransform) -> f32 {
    transform.x + x * transform.k
}

pub fn topology_transform_y(y: f32, transform: TopologyTransform) -> f32 {
    transform.y + y * transform.k
}

pub fn topology_view_status_color(status: TopologyViewStatus, theme: &AppUiColors) -> u32 {
    match status {
        TopologyViewStatus::Connected => theme.success,
        TopologyViewStatus::Connecting | TopologyViewStatus::Pending => theme.warning,
        TopologyViewStatus::Failed => theme.error,
        TopologyViewStatus::Disconnected => theme.text_muted,
    }
}

pub(crate) fn threshold_color(value: Option<f64>, tokens: &ThemeTokens) -> u32 {
    monitor_value_level_color(percent_level(value), tokens)
}

pub(crate) fn monitor_value_level_color(level: MonitorValueLevel, tokens: &ThemeTokens) -> u32 {
    match level {
        MonitorValueLevel::Muted => tokens.ui.text_muted,
        // Keep nominal process CPU/memory readouts neutral so warning and
        // critical thresholds stand out without visual noise.
        MonitorValueLevel::Normal => tokens.ui.text,
        MonitorValueLevel::Warning => tokens.ui.warning,
        MonitorValueLevel::Critical => tokens.ui.error,
    }
}

/// Hairline panel/row divider for Modern Host Tools, preserving Classic alpha borders.
pub(crate) fn host_tools_divider(tokens: &ThemeTokens) -> Rgba {
    if tokens.is_modern_shell() {
        oxideterm_gpui_ui::hairline_divider_color(tokens, false)
    } else {
        rgba((tokens.ui.border << 8) | MONITOR_BORDER_ALPHA)
    }
}

/// Soft translucent hover fill for Modern Host Tools controls and rows.
pub(crate) fn host_tools_hover_bg(tokens: &ThemeTokens) -> Rgba {
    if tokens.is_modern_shell() {
        oxideterm_gpui_ui::control_soft_hover_color(tokens)
    } else {
        rgb(tokens.ui.bg_panel)
    }
}

/// Soft translucent idle fill for Modern Host Tools action icon buttons.
pub(crate) fn host_tools_icon_bg(tokens: &ThemeTokens) -> Rgba {
    if tokens.is_modern_shell() {
        oxideterm_gpui_ui::control_soft_fill_color(tokens)
    } else {
        rgb(tokens.ui.bg_hover)
    }
}

/// Soft translucent hover fill for controls whose Classic fallback uses `bg_hover`.
pub(crate) fn host_tools_soft_hover_bg(tokens: &ThemeTokens) -> Rgba {
    if tokens.is_modern_shell() {
        oxideterm_gpui_ui::control_soft_hover_color(tokens)
    } else {
        rgb(tokens.ui.bg_hover)
    }
}

/// Inset card / detail tray surface background, border, and radius for Host Tools.
pub(crate) fn host_tools_card_bg(tokens: &ThemeTokens) -> Rgba {
    if tokens.is_modern_shell() {
        rgb(tokens.ui.bg_secondary)
    } else {
        rgb(tokens.ui.bg_panel)
    }
}

pub(crate) fn host_tools_card_radius(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        tokens.radii.lg
    } else {
        tokens.radii.md
    }
}

pub(crate) fn host_tools_chip_radius(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        tokens.radii.modern_row()
    } else {
        tokens.radii.sm
    }
}

pub(crate) fn host_tools_chip_bg(tokens: &ThemeTokens, active: bool) -> Rgba {
    if tokens.is_modern_shell() {
        if active {
            rgba((tokens.ui.accent << 8) | if tokens.ui.is_light() { 0x1a } else { 0x26 })
        } else {
            oxideterm_gpui_ui::control_soft_fill_color(tokens)
        }
    } else if active {
        rgb(tokens.ui.bg_hover)
    } else {
        rgba(0x00000000)
    }
}

pub(crate) fn host_tools_chip_text(tokens: &ThemeTokens, active: bool) -> u32 {
    if tokens.is_modern_shell() {
        if active {
            tokens.ui.accent
        } else {
            tokens.ui.text_muted
        }
    } else if active {
        tokens.ui.text
    } else {
        tokens.ui.text_muted
    }
}

/// Applies unified Modern chip chrome (soft fill / accent selection + hairline border)
/// while leaving Classic flat chips untouched.
pub(crate) fn host_tools_style_chip(
    chip: gpui::Div,
    tokens: &ThemeTokens,
    active: bool,
) -> gpui::Div {
    let modern = tokens.is_modern_shell();
    let hover_bg = host_tools_soft_hover_bg(tokens);
    chip.rounded(px(host_tools_chip_radius(tokens)))
        .when(modern, |el| {
            el.border_1().border_color(if active {
                rgba((tokens.ui.accent << 8) | 0x45)
            } else {
                oxideterm_gpui_ui::control_border_color(tokens)
            })
        })
        .bg(host_tools_chip_bg(tokens, active))
        .text_color(rgb(host_tools_chip_text(tokens, active)))
        .when(!active, |el| el.hover(move |s| s.bg(hover_bg)))
        .when(active && !modern, |el| el.hover(move |s| s.bg(hover_bg)))
}

/// Applies unified Modern inset-card / detail-tray chrome while preserving Classic panels.
pub(crate) fn host_tools_inset_card(card: gpui::Div, tokens: &ThemeTokens) -> gpui::Div {
    card.rounded(px(host_tools_card_radius(tokens)))
        .border_1()
        .border_color(host_tools_divider(tokens))
        .bg(host_tools_card_bg(tokens))
}
