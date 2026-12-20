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
    let tooltip_label = tooltip;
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
        .into_any_element()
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

pub(crate) fn monitor_connection_display_label(
    connection: &MonitorConnectionOption,
    connections: &[MonitorConnectionOption],
) -> String {
    let label = monitor_connection_label(connection);
    if connection.label.is_none() || !has_connection_endpoint(connection) {
        return label;
    }
    let mut duplicate = false;
    for other in connections {
        if other.connection_id != connection.connection_id && other.label.as_deref() == Some(&label)
        {
            duplicate = true;
            if other.host == connection.host
                && let Some(endpoint) = monitor_connection_endpoint(connection)
            {
                return format!("{label} ({endpoint})");
            }
        }
    }
    if duplicate {
        format!("{label} ({})", connection.host)
    } else {
        label
    }
}

pub fn monitor_connection_can_switch(connections: &[MonitorConnectionOption]) -> bool {
    // A single Host Tools connection is already identified by the monitor and
    // process headers. Only expose switch affordances when another host exists.
    connections.len() > 1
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

pub fn topology_view_status_color(status: TopologyViewStatus) -> u32 {
    match status {
        TopologyViewStatus::Connected => TOPOLOGY_CONNECTED,
        TopologyViewStatus::Connecting => TOPOLOGY_CONNECTING,
        TopologyViewStatus::Failed => TOPOLOGY_FAILED,
        TopologyViewStatus::Disconnected => TOPOLOGY_DISCONNECTED,
        TopologyViewStatus::Pending => TOPOLOGY_PENDING,
    }
}

pub(crate) fn threshold_color(value: Option<f64>) -> u32 {
    monitor_value_level_color(percent_level(value), 0x94a3b8)
}

pub(crate) fn monitor_value_level_color(level: MonitorValueLevel, muted_color: u32) -> u32 {
    match level {
        MonitorValueLevel::Muted => muted_color,
        MonitorValueLevel::Normal => MONITOR_EMERALD,
        MonitorValueLevel::Warning => MONITOR_AMBER,
        MonitorValueLevel::Critical => MONITOR_RED,
    }
}
