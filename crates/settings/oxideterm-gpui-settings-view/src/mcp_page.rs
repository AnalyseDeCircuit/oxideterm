use crate::{
    components::{SettingsCalloutTone, SettingsControls, settings_mono_font_family},
    entity::SettingsWorkspaceEntity,
    surface::nav::render_icon,
    *,
};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, MouseButton, MouseDownEvent, Render,
    ScrollHandle, Subscription, Window, div, prelude::*, px, rgb,
};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
        toolbar_button,
    },
    checkbox::checkbox,
    modal::{
        dialog_description, dialog_footer, dialog_header, dialog_title, dismissible_dialog_backdrop,
    },
    scroll::ScrollableElement,
};
use oxideterm_public_mcp::{
    ApprovalProjection, ApprovalRef, ClientApprovalMode, ClientProjection, ClientRef,
    ClientRegistry, ToolGroup,
};
use std::{collections::HashMap, ops::Deref, rc::Rc};

const SETTINGS_NETWORK_PORT_FIELD_WIDTH: f32 = 140.0;
// External MCP rows use compact settings-card spacing rather than terminal layout metrics.
const SETTINGS_PUBLIC_MCP_ENDPOINT_GAP: f32 = 12.0;
const SETTINGS_PUBLIC_MCP_ROW_GAP: f32 = 10.0;
const SETTINGS_PUBLIC_MCP_STATUS_GAP: f32 = 2.0;
const SETTINGS_PUBLIC_MCP_DETAIL_GAP: f32 = 4.0;
const SETTINGS_PUBLIC_MCP_COMMAND_PADDING_X: f32 = 8.0;
const SETTINGS_PUBLIC_MCP_COMMAND_PADDING_Y: f32 = 6.0;
const SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE: f32 = 14.0;
const PUBLIC_MCP_CLIENT_MODAL_WIDTH: f32 = 680.0;
const PUBLIC_MCP_CONFIRM_MODAL_WIDTH: f32 = 440.0;
const PUBLIC_MCP_CLIENT_MODAL_MAX_HEIGHT: f32 = 660.0;

pub fn terminal_input_description(
    input: &oxideterm_public_mcp::approval::TerminalInputReview,
    i18n: &oxideterm_i18n::I18n,
) -> String {
    let kind = if input.is_text {
        "ai.floating_approval.text_input"
    } else {
        "ai.floating_approval.hex_input"
    };
    let enter = if input.append_enter {
        "ai.floating_approval.append_enter"
    } else {
        "ai.floating_approval.no_enter"
    };
    format!(
        "{} · {}",
        i18n.t(kind).replace("{{bytes}}", &input.bytes.to_string()),
        i18n.t(enter)
    )
}

fn public_mcp_tool_group_label_key(tool_group: oxideterm_public_mcp::ToolGroup) -> &'static str {
    match tool_group {
        oxideterm_public_mcp::ToolGroup::Basic => "settings_view.network.mcp_group_basic",
        oxideterm_public_mcp::ToolGroup::ConnectionDirectory => {
            "settings_view.network.mcp_group_connection_directory"
        }
        oxideterm_public_mcp::ToolGroup::ConnectionRead => {
            "settings_view.network.mcp_group_connection_read"
        }
        oxideterm_public_mcp::ToolGroup::ConnectionManage => {
            "settings_view.network.mcp_group_connection_manage"
        }
        oxideterm_public_mcp::ToolGroup::CredentialManage => {
            "settings_view.network.mcp_group_credential_manage"
        }
        oxideterm_public_mcp::ToolGroup::NodeSession => {
            "settings_view.network.mcp_group_node_session"
        }
        oxideterm_public_mcp::ToolGroup::TerminalSession => {
            "settings_view.network.mcp_group_terminal_session"
        }
        oxideterm_public_mcp::ToolGroup::TerminalObserve => {
            "settings_view.network.mcp_group_terminal_observe"
        }
        oxideterm_public_mcp::ToolGroup::TerminalInput => {
            "settings_view.network.mcp_group_terminal_input"
        }
        oxideterm_public_mcp::ToolGroup::RecordingControl => {
            "settings_view.network.mcp_group_recording_control"
        }
        oxideterm_public_mcp::ToolGroup::RecordingContent => {
            "settings_view.network.mcp_group_recording_content"
        }
        oxideterm_public_mcp::ToolGroup::DesktopSession => {
            "settings_view.network.mcp_group_desktop_session"
        }
        oxideterm_public_mcp::ToolGroup::DesktopObserve => {
            "settings_view.network.mcp_group_desktop_observe"
        }
        oxideterm_public_mcp::ToolGroup::DesktopInput => {
            "settings_view.network.mcp_group_desktop_input"
        }
        oxideterm_public_mcp::ToolGroup::DesktopClipboard => {
            "settings_view.network.mcp_group_desktop_clipboard"
        }
        oxideterm_public_mcp::ToolGroup::CommandObserve => {
            "settings_view.network.mcp_group_command_observe"
        }
        oxideterm_public_mcp::ToolGroup::CommandExecute => {
            "settings_view.network.mcp_group_command_execute"
        }
        oxideterm_public_mcp::ToolGroup::AuditRead => "settings_view.network.mcp_group_audit_read",
        oxideterm_public_mcp::ToolGroup::ArtifactTransfer => {
            "settings_view.network.mcp_group_artifact_transfer"
        }
        oxideterm_public_mcp::ToolGroup::HostToolsObserve => {
            "settings_view.network.mcp_group_host_tools_observe"
        }
        oxideterm_public_mcp::ToolGroup::HostToolsOperate => {
            "settings_view.network.mcp_group_host_tools_operate"
        }
        oxideterm_public_mcp::ToolGroup::QuickCommandRead => {
            "settings_view.network.mcp_group_quick_command_read"
        }
        oxideterm_public_mcp::ToolGroup::QuickCommandContentRead => {
            "settings_view.network.mcp_group_quick_command_content_read"
        }
        oxideterm_public_mcp::ToolGroup::QuickCommandManage => {
            "settings_view.network.mcp_group_quick_command_manage"
        }
        oxideterm_public_mcp::ToolGroup::QuickCommandExecute => {
            "settings_view.network.mcp_group_quick_command_execute"
        }
        oxideterm_public_mcp::ToolGroup::AddonRead => "settings_view.network.mcp_group_addon_read",
        oxideterm_public_mcp::ToolGroup::AddonManage => {
            "settings_view.network.mcp_group_addon_manage"
        }
        oxideterm_public_mcp::ToolGroup::ForwardRead => {
            "settings_view.network.mcp_group_forward_read"
        }
        oxideterm_public_mcp::ToolGroup::ForwardManage => {
            "settings_view.network.mcp_group_forward_manage"
        }
        oxideterm_public_mcp::ToolGroup::FileRead => "settings_view.network.mcp_group_file_read",
        oxideterm_public_mcp::ToolGroup::FileWrite => "settings_view.network.mcp_group_file_write",
        oxideterm_public_mcp::ToolGroup::WorkspaceRead => {
            "settings_view.network.mcp_group_workspace_read"
        }
        oxideterm_public_mcp::ToolGroup::WorkspaceEdit => {
            "settings_view.network.mcp_group_workspace_edit"
        }
        oxideterm_public_mcp::ToolGroup::CloudSync => "settings_view.network.mcp_group_cloud_sync",
    }
}

// These are display families only; each checkbox retains its original ToolGroup authority.
fn public_mcp_permission_sections()
-> [(&'static str, &'static [oxideterm_public_mcp::ToolGroup]); 6] {
    use oxideterm_public_mcp::ToolGroup::*;
    [
        (
            "settings_view.network.mcp_family_connections",
            &[
                ConnectionDirectory,
                ConnectionRead,
                ConnectionManage,
                CredentialManage,
                NodeSession,
            ],
        ),
        (
            "settings_view.network.mcp_family_terminal",
            &[
                TerminalSession,
                TerminalObserve,
                TerminalInput,
                RecordingControl,
                RecordingContent,
                CommandObserve,
                CommandExecute,
                QuickCommandRead,
                QuickCommandContentRead,
                QuickCommandManage,
                QuickCommandExecute,
            ],
        ),
        (
            "settings_view.network.mcp_family_desktop",
            &[
                DesktopSession,
                DesktopObserve,
                DesktopInput,
                DesktopClipboard,
            ],
        ),
        (
            "settings_view.network.mcp_family_files",
            &[
                ArtifactTransfer,
                FileRead,
                FileWrite,
                WorkspaceRead,
                WorkspaceEdit,
            ],
        ),
        (
            "settings_view.network.mcp_family_host",
            &[
                HostToolsObserve,
                HostToolsOperate,
                ForwardRead,
                ForwardManage,
            ],
        ),
        (
            "settings_view.network.mcp_family_other",
            &[AddonRead, AddonManage, AuditRead, CloudSync],
        ),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum McpClientAction {
    CopyPermissions,
    RotateCredential,
    Remove,
}

#[derive(Clone)]
pub enum McpSettingsRequest {
    CreateClient(String),
    ApplyPort,
    Approve(ApprovalRef),
    Reject(ApprovalRef),
    CopyCredential(ClientRef),
    CopyStdio(ClientRef),
    DismissCredential(ClientRef),
    OpenEditor(ClientRef),
    ConfirmAction(ClientRef, Option<McpClientAction>),
    Rename(ClientRef, String),
    CopyPermissions(ClientRef, String),
    RotateCredential(ClientRef),
    SetToolGroup(ClientRef, ToolGroup, bool),
    SetMode(ClientRef, ClientApprovalMode),
    SetIncludeUserTerminals(ClientRef, bool),
    SetEnabled(ClientRef, bool),
    RemoveClient(ClientRef),
    CloseEditor,
}

pub struct McpSettingsFrame<'a> {
    pub endpoint: Option<&'a str>,
    pub startup_error: Option<&'a str>,
    pub clients: Rc<[ClientProjection]>,
    pub approvals: Rc<[ApprovalProjection]>,
    pub port_draft: &'a str,
    pub credential_owner: Option<&'a ClientRef>,
}

pub struct McpSettingsPage<'a> {
    pub controls: SettingsControls<'a>,
    pub state: &'a Entity<SettingsWorkspaceEntity>,
    pub frame: McpSettingsFrame<'a>,
    pub dispatch: Rc<dyn Fn(McpSettingsRequest, &mut App)>,
    pub target_label: &'a dyn Fn(&ClientRef, &str, &App) -> String,
    pub scroll: &'a ScrollHandle,
}

impl<'a> Deref for McpSettingsPage<'a> {
    type Target = SettingsControls<'a>;

    fn deref(&self) -> &Self::Target {
        &self.controls
    }
}

impl McpSettingsPage<'_> {
    fn select_mode(
        &self,
        mode: ClientApprovalMode,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let state = self.state.downgrade();
        move |_, _, cx| {
            let _ = state.update(cx, |state, cx| {
                state.new_mcp_client_mode = mode;
                cx.notify();
            });
            cx.stop_propagation();
        }
    }

    fn press(
        &self,
        request: McpSettingsRequest,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| {
            dispatch(request.clone(), cx);
            cx.stop_propagation();
        }
    }

    fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let enabled = !(options.button.disabled || options.loading);
        toolbar_button(self.tokens, label, icon, options).on_mouse_down(
            MouseButton::Left,
            move |event, window, cx| {
                if enabled {
                    press(event, window, cx);
                } else {
                    cx.stop_propagation();
                }
            },
        )
    }
    fn terminal_scope_row(
        &self,
        id: &'static str,
        checked: bool,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        self.setting_row(
            "settings_view.network.mcp_include_user_terminals",
            "settings_view.network.mcp_include_user_terminals_hint",
            checkbox(&self.tokens, id, String::new(), checked)
                .on_mouse_down(MouseButton::Left, press)
                .into_any_element(),
            cx,
        )
    }

    fn client_policy_summary(&self, client: &ClientProjection) -> String {
        let status = if client.enabled {
            "settings_view.network.client_enabled"
        } else {
            "settings_view.network.client_disabled"
        };
        let mode = match client.approval_mode {
            ClientApprovalMode::Standard => "settings_view.network.client_mode_standard",
            ClientApprovalMode::Unattended => "settings_view.network.client_mode_full",
        };
        let count = client
            .tool_groups
            .iter()
            .filter(|group| **group != ToolGroup::Basic)
            .count();
        format!(
            "{} · {} · {}",
            self.i18n.t(status),
            self.i18n.t(mode),
            self.i18n
                .t_count("settings_view.network.mcp_permission_count", count as u64),
        )
    }

    fn client_name_field(
        &self,
        input: SettingsInput,
        draft: &str,
        editing: Option<&ClientProjection>,
        cx: &App,
    ) -> (AnyElement, String, bool) {
        let clients = &self.frame.clients;
        let mut name = draft.trim().to_owned();
        let placeholder = if editing.is_none() && name.is_empty() {
            let prefix = self.i18n.t("settings_view.network.external_client_name");
            let taken = clients
                .iter()
                .map(|c| c.label.trim().to_lowercase())
                .collect::<std::collections::HashSet<_>>();
            let mut number = 1;
            name = format!("{prefix} {number}");
            while taken.contains(&name.to_lowercase()) {
                number += 1;
                name = format!("{prefix} {number}");
            }
            name.clone()
        } else {
            self.i18n.t("settings_view.network.mcp_client_name")
        };
        let valid =
            ClientRegistry::label_available(&name, clients.iter(), editing.map(|c| &c.client_ref));
        let field = div()
            .min_w(px(156.0))
            .max_w_full()
            .flex_1()
            .flex()
            .flex_col()
            .child(self.settings_text_input_control_fill(input, draft, placeholder, cx))
            .when(!valid, |field| {
                field.child(
                    div()
                        .mt(px(4.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.error))
                        .child(self.i18n.t("settings_view.network.mcp_invalid_name")),
                )
            });
        (field.into_any_element(), name, valid)
    }

    fn approval_mode_segmented_picker<F>(
        &self,
        id: &'static str,
        current: ClientApprovalMode,
        on_select: impl Fn(ClientApprovalMode) -> F,
    ) -> AnyElement
    where
        F: Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    {
        let entries = [
            (
                ClientApprovalMode::Standard,
                self.i18n.t("settings_view.network.client_mode_standard"),
            ),
            (
                ClientApprovalMode::Unattended,
                self.i18n.t("settings_view.network.client_mode_full"),
            ),
        ];
        let active_index = usize::from(current == ClientApprovalMode::Unattended);
        let width = oxideterm_gpui_ui::estimate_segmented_control_width(
            &self.tokens,
            176.0,
            480.0,
            false,
            entries.iter().map(|(_, label)| (label.as_str(), None)),
        );
        let items = entries
            .into_iter()
            .map(|(value, label)| {
                oxideterm_gpui_ui::segmented_control_item(&self.tokens, label, current == value)
                    .on_mouse_down(MouseButton::Left, on_select(value))
                    .into_any_element()
            })
            .collect();
        oxideterm_gpui_ui::segmented_control(
            &self.tokens,
            id,
            oxideterm_gpui_ui::SegmentedControlOptions::new(active_index, active_index, 2)
                .compact(width),
            items,
        )
        .into_any_element()
    }

    fn public_mcp_create_client_controls(&self, cx: &App) -> AnyElement {
        let settings = self.state.read(cx);
        let mode = settings.new_mcp_client_mode;
        let (field, name, valid) = self.client_name_field(
            SettingsInput::PublicMcpNewName,
            &settings.public_mcp_new_name,
            None,
            cx,
        );
        let mode_picker =
            self.approval_mode_segmented_picker("mcp-new-client-approval-mode", mode, |value| {
                self.select_mode(value)
            });
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.setting_row(
                "settings_view.network.mcp_new_client_mode",
                "",
                mode_picker,
                cx,
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(8.0))
                    .child(field)
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.mcp_create_client"),
                        Some(render_icon(
                            "lucide/plus.svg",
                            SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                            rgb(self.tokens.ui.bg),
                        )),
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Default,
                                disabled: !valid,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        self.press(McpSettingsRequest::CreateClient(name)),
                    )),
            )
            .into_any_element()
    }

    pub fn settings_public_mcp_section(&self, cx: &App) -> AnyElement {
        let endpoint = self.frame.endpoint.map(str::to_owned);
        let startup_error = self.frame.startup_error.map(str::to_owned);
        let clients = &self.frame.clients;
        let client_labels = clients
            .iter()
            .map(|client| (client.client_ref.clone(), client.label.clone()))
            .collect::<HashMap<_, _>>();
        let approvals = &self.frame.approvals;

        let mut content = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.settings_card_gap));

        if let Some(error) = startup_error {
            content = content.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.error))
                    .child(error),
            );
        }
        if let Some(endpoint) = endpoint {
            let endpoint_for_copy = endpoint.clone();
            content = content.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(SETTINGS_PUBLIC_MCP_ENDPOINT_GAP))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .font_family(settings_mono_font_family(self.settings))
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(endpoint),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.success))
                            .child(self.i18n.t("settings_view.network.mcp_running")),
                    )
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.copy_endpoint"),
                        Some(render_icon(
                            "lucide/copy.svg",
                            SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                            rgb(self.tokens.ui.text),
                        )),
                        ToolbarButtonOptions::default(),
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                endpoint_for_copy.clone(),
                            ));
                            cx.stop_propagation();
                        },
                    )),
            );
        }

        content = content.child(
            self.setting_row(
                "settings_view.network.public_mcp_port",
                "",
                div()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(SETTINGS_PUBLIC_MCP_ENDPOINT_GAP))
                    .child(
                        div()
                            .w(px(SETTINGS_NETWORK_PORT_FIELD_WIDTH))
                            .max_w_full()
                            .child(self.settings_text_input_control_fill(
                                SettingsInput::PublicMcpPort,
                                self.frame.port_draft,
                                "0".to_string(),
                                cx,
                            )),
                    )
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.apply_public_mcp_port"),
                        None,
                        ToolbarButtonOptions::default(),
                        self.press(McpSettingsRequest::ApplyPort),
                    ))
                    .into_any_element(),
                cx,
            ),
        );

        content = content.child(
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(
                    self.i18n
                        .t("settings_view.network.public_mcp_security_hint"),
                ),
        );

        let pending = approvals
            .iter()
            .filter(|approval| approval.status == oxideterm_public_mcp::ApprovalStatus::Pending)
            .collect::<Vec<_>>();
        content = content.child(self.card_separator()).child(
            self.card_subsection_header(
                format!(
                    "{} · {}",
                    self.i18n.t("settings_view.network.pending_approvals"),
                    pending.len()
                ),
                (!pending.is_empty())
                    .then(|| self.i18n.t("settings_view.network.pending_approvals_hint")),
            ),
        );
        if !pending.is_empty() {
            for approval in pending {
                let approval_ref_for_accept = approval.approval_ref.clone();
                let approval_ref_for_reject = approval.approval_ref.clone();
                let client_label = client_labels
                    .get(&approval.client_ref)
                    .cloned()
                    .unwrap_or_else(|| approval.client_ref.to_string());
                let client_summary = self
                    .i18n
                    .t("settings_view.network.approval_client")
                    .replace("{{client}}", &client_label);
                let target_label =
                    (self.target_label)(&approval.client_ref, approval.review_target(), cx);
                let mut approval_details = div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(SETTINGS_PUBLIC_MCP_DETAIL_GAP))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(self.tokens.ui.text))
                            .child(approval.tool_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(client_summary),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(target_label),
                    );
                let input = approval.review.terminal_input();
                if let Some(input) = input {
                    approval_details = approval_details.child(
                        div()
                            .text_color(rgb(self.tokens.ui.text))
                            .child(terminal_input_description(input, self.i18n)),
                    );
                }
                let preview = input
                    .map(|input| input.preview.as_str().to_owned())
                    .or_else(|| {
                        approval.review.command().map(|command| {
                            self.i18n
                                .t("settings_view.network.approval_command")
                                .replace("{{command}}", command)
                        })
                    });
                if let Some(preview) = preview.filter(|s| !s.is_empty()) {
                    approval_details = approval_details.child(
                        div()
                            .id(gpui::SharedString::from(format!(
                                "mcp-preview-{}",
                                approval.approval_ref.as_str()
                            )))
                            .w_full()
                            .min_w(px(0.0))
                            .max_h(px(240.0))
                            .overflow_y_scrollbar()
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .rounded(px(self.tokens.radii.sm))
                            .bg(rgb(self.tokens.ui.bg_hover))
                            .px(px(SETTINGS_PUBLIC_MCP_COMMAND_PADDING_X))
                            .py(px(SETTINGS_PUBLIC_MCP_COMMAND_PADDING_Y))
                            .font_family(settings_mono_font_family(self.settings))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text))
                            .whitespace_normal()
                            .child(preview),
                    );
                }
                if let Some(working_directory) = approval.review.working_directory() {
                    approval_details = approval_details.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(
                                self.i18n
                                    .t("settings_view.network.approval_working_directory")
                                    .replace("{{directory}}", working_directory),
                            ),
                    );
                }
                content = content.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(SETTINGS_PUBLIC_MCP_ROW_GAP))
                        .child(approval_details)
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.network.approve_action"),
                            Some(render_icon(
                                "lucide/check.svg",
                                SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                                rgb(self.tokens.ui.bg),
                            )),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Default,
                                    ..ButtonOptions::default()
                                },
                                ..ToolbarButtonOptions::default()
                            },
                            self.press(McpSettingsRequest::Approve(approval_ref_for_accept)),
                        ))
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.network.reject_action"),
                            None,
                            ToolbarButtonOptions::default(),
                            self.press(McpSettingsRequest::Reject(approval_ref_for_reject)),
                        )),
                );
            }
        }

        content =
            content
                .child(self.card_separator())
                .child(self.card_subsection_header(
                    self.i18n.t("settings_view.network.external_clients"),
                    None,
                ));

        let include = self.state.read(cx).new_mcp_client_include_user_terminals;
        let state = self.state.downgrade();
        content = content
            .child(self.terminal_scope_row(
                "mcp-create-include-user-terminals",
                include,
                move |_, _, cx| {
                    let _ = state.update(cx, |state, cx| {
                        state.new_mcp_client_include_user_terminals = !include;
                        cx.notify();
                    });
                    cx.stop_propagation();
                },
                cx,
            ))
            .child(self.public_mcp_create_client_controls(cx));

        if let Some(owner) = self.frame.credential_owner
            && let Some(label) = client_labels.get(owner)
        {
            content = content.child(
                self.settings_callout(
                    SettingsCalloutTone::Warning,
                    Some("lucide/alert-triangle.svg"),
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(SETTINGS_PUBLIC_MCP_ROW_GAP))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(SETTINGS_PUBLIC_MCP_STATUS_GAP))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .text_color(rgb(self.tokens.ui.text))
                                        .child(format!(
                                            "{label} · {}",
                                            self.i18n.t("settings_view.network.credential_once")
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .text_color(rgb(self.tokens.ui.warning))
                                        .child(
                                            self.i18n.t("settings_view.network.stdio_json_hint"),
                                        ),
                                ),
                        )
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.network.copy_credential"),
                            Some(render_icon(
                                "lucide/copy.svg",
                                SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                                rgb(self.tokens.ui.bg),
                            )),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Default,
                                    ..ButtonOptions::default()
                                },
                                ..ToolbarButtonOptions::default()
                            },
                            self.press(McpSettingsRequest::CopyCredential(owner.clone())),
                        ))
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.network.copy_stdio_json"),
                            Some(render_icon(
                                "lucide/copy.svg",
                                SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                                rgb(self.tokens.ui.text),
                            )),
                            ToolbarButtonOptions::default(),
                            self.press(McpSettingsRequest::CopyStdio(owner.clone())),
                        ))
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.network.dismiss_credential"),
                            None,
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Ghost,
                                    ..Default::default()
                                },
                                text_color: Some(rgb(self.tokens.ui.text_muted)),
                                ..Default::default()
                            },
                            self.press(McpSettingsRequest::DismissCredential(owner.clone())),
                        ))
                        .into_any_element(),
                ),
            );
        }

        if clients.is_empty() {
            content = content.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.network.no_external_clients")),
            );
        } else {
            let mut client_rows = Vec::with_capacity(clients.len());
            for client in clients.iter() {
                let client_ref_for_edit = client.client_ref.clone();
                let summary = self.client_policy_summary(client);
                client_rows.push(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(SETTINGS_PUBLIC_MCP_ROW_GAP))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(SETTINGS_PUBLIC_MCP_STATUS_GAP))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .text_color(rgb(self.tokens.ui.text))
                                        .child(client.label.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .text_color(rgb(self.tokens.ui.text_muted))
                                        .child(summary),
                                ),
                        )
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.network.show_permissions"),
                            None,
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    radius: ButtonRadius::Md,
                                    disabled: false,
                                },
                                ..Default::default()
                            },
                            self.press(McpSettingsRequest::OpenEditor(client_ref_for_edit)),
                        ))
                        .into_any_element(),
                );
            }
            content = content.children(self.separated_settings_rows(client_rows));
        }

        self.settings_card(
            "settings_view.network.public_mcp",
            "",
            vec![content.into_any_element()],
        )
    }

    pub fn render_public_mcp_client_editor_modal(&self, cx: &App) -> Option<AnyElement> {
        let target_ref = self.state.read(cx).public_mcp_client_editor.clone()?;
        let client = self
            .frame
            .clients
            .iter()
            .find(|client| client.client_ref.as_str() == target_ref)?;

        let id = &client.client_ref;
        let settings = self.state.read(cx);
        let action = settings.public_mcp_confirmation;
        let modal_width = if action.is_some() {
            PUBLIC_MCP_CONFIRM_MODAL_WIDTH
        } else {
            PUBLIC_MCP_CLIENT_MODAL_WIDTH
        };
        let dialog = oxideterm_gpui_ui::modal_container(&self.tokens)
            .w(px(modal_width))
            .max_w_full()
            .max_h(px(PUBLIC_MCP_CLIENT_MODAL_MAX_HEIGHT))
            .shadow(oxideterm_gpui_ui::theme_overlay_shadow(&self.tokens))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            });
        let title_row = |icon: Option<(&'static str, u32)>, text: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .when_some(icon, |row, (path, color)| {
                    row.child(render_icon(path, 16.0, rgb(color)))
                })
                .child(dialog_title(&self.tokens, text))
        };
        let action_icon = action.map(|a| match a {
            McpClientAction::CopyPermissions => ("lucide/copy.svg", self.tokens.ui.accent),
            McpClientAction::RotateCredential => ("lucide/refresh-cw.svg", self.tokens.ui.warning),
            McpClientAction::Remove => ("lucide/trash-2.svg", self.tokens.ui.error),
        });
        let header = dialog_header(&self.tokens)
            .child(title_row(action_icon, client.label.clone()))
            .when(settings.public_mcp_action_failed, |header| {
                header.child(
                    div()
                        .mt(px(4.0))
                        .text_color(rgb(self.tokens.ui.error))
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .child(self.i18n.t("settings_view.network.mcp_action_failed")),
                )
            });
        if let Some(action) = action {
            let mut body = div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_body_gap));
            let (title, hint, request, disabled) = match action {
                McpClientAction::CopyPermissions => {
                    let (field, name, valid) = self.client_name_field(
                        SettingsInput::PublicMcpEditName,
                        &settings.public_mcp_edit_name,
                        None,
                        cx,
                    );
                    body = body.child(div().w_full().flex().child(field)).child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.client_policy_summary(client)),
                    );
                    if client.include_user_terminals {
                        body = body.child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.warning))
                                .child(
                                    self.i18n
                                        .t("settings_view.network.mcp_include_user_terminals"),
                                ),
                        );
                    }
                    (
                        "settings_view.network.mcp_create_client",
                        "settings_view.network.mcp_copy_hint",
                        McpSettingsRequest::CopyPermissions(id.clone(), name),
                        !valid,
                    )
                }
                McpClientAction::RotateCredential => (
                    "settings_view.network.mcp_rotate",
                    "settings_view.network.mcp_rotate_hint",
                    McpSettingsRequest::RotateCredential(id.clone()),
                    false,
                ),
                McpClientAction::Remove => (
                    "settings_view.network.revoke_client",
                    "settings_view.network.mcp_revoke_hint",
                    McpSettingsRequest::RemoveClient(id.clone()),
                    false,
                ),
            };
            let footer = dialog_footer(&self.tokens)
                .child(self.workspace_toolbar_action_button(
                    self.i18n.t("common.actions.cancel"),
                    None,
                    ToolbarButtonOptions::default(),
                    self.press(McpSettingsRequest::ConfirmAction(id.clone(), None)),
                ))
                .child(self.workspace_toolbar_action_button(
                    self.i18n.t(title),
                    None,
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: if action == McpClientAction::CopyPermissions {
                                ButtonVariant::Default
                            } else {
                                ButtonVariant::Destructive
                            },
                            disabled,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    self.press(request),
                ));
            return Some(
                self.client_dialog(
                    dialog
                        .child(header)
                        .child(if action == McpClientAction::CopyPermissions {
                            oxideterm_gpui_ui::modal::modal_body(&self.tokens)
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .text_color(rgb(self.tokens.ui.text_muted))
                                        .child(self.i18n.t(hint)),
                                )
                                .child(body)
                        } else {
                            oxideterm_gpui_ui::modal::modal_body(&self.tokens).child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(self.i18n.t(hint)),
                            )
                        })
                        .child(footer),
                ),
            );
        }
        let (field, name, valid) = self.client_name_field(
            SettingsInput::PublicMcpEditName,
            &settings.public_mcp_edit_name,
            Some(client),
            cx,
        );
        let arm = |action| self.press(McpSettingsRequest::ConfirmAction(id.clone(), Some(action)));
        let client_ref_for_toggle = client.client_ref.clone();
        let next_enabled = !client.enabled;
        let toggle_key = if client.enabled {
            "settings_view.network.disable_client"
        } else {
            "settings_view.network.enable_client"
        };
        let editor_mode_picker = self.approval_mode_segmented_picker(
            "mcp-edit-client-approval-mode",
            client.approval_mode,
            |mode| self.press(McpSettingsRequest::SetMode(id.clone(), mode)),
        );

        let group_border = oxideterm_gpui_ui::control_border_color(&self.tokens);
        let group_bg = oxideterm_gpui_ui::control_soft_fill_color(&self.tokens);
        let row_divider = oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false);
        let mut families = div().w_full().min_w_0().flex().flex_wrap().gap(px(12.0));
        for (title_key, groups) in public_mcp_permission_sections() {
            let selected = groups
                .iter()
                .filter(|group| client.tool_groups.contains(group))
                .count();
            let mut card = div()
                .flex_grow(1.0)
                .flex_basis(px(260.0))
                .min_w(px(240.0))
                .max_w_full()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(group_border)
                .bg(group_bg)
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .pb(px(8.0))
                        .mb(px(2.0))
                        .border_b_1()
                        .border_color(row_divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(self.tokens.ui.text_heading))
                                .child(self.i18n.t(title_key)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded_full()
                                .bg(oxideterm_gpui_ui::control_soft_hover_color(&self.tokens))
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(format!("{selected}/{}", groups.len())),
                        ),
                );
            let total_rows = groups.len();
            for (row_idx, &tool_group) in groups.iter().enumerate() {
                let checked = client.tool_groups.contains(&tool_group);
                let client_ref = client.client_ref.clone();
                let control = checkbox(
                    &self.tokens,
                    format!("mcp-permission-{client_ref}-{tool_group:?}"),
                    String::new(),
                    checked,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.press(McpSettingsRequest::SetToolGroup(
                        client_ref, tool_group, !checked,
                    )),
                );
                card =
                    card.child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .py(px(6.0))
                            .when(row_idx + 1 < total_rows, |row| {
                                row.border_b_1().border_color(row_divider)
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(self.tokens.ui.text))
                            .child(
                                div().min_w(px(0.0)).flex_1().truncate().child(
                                    self.i18n.t(public_mcp_tool_group_label_key(tool_group)),
                                ),
                            )
                            .child(div().flex_none().child(control)),
                    );
            }
            families = families.child(card);
        }

        let body_content = div()
            .w_full()
            .flex_none()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_start()
                    .gap(px(8.0))
                    .child(field)
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.mcp_rename"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                disabled: !valid || name == client.label,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        self.press(McpSettingsRequest::Rename(id.clone(), name)),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.mcp_copy_permissions"),
                        Some(render_icon(
                            "lucide/copy.svg",
                            SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                            rgb(self.tokens.ui.text),
                        )),
                        ToolbarButtonOptions::default(),
                        arm(McpClientAction::CopyPermissions),
                    ))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.mcp_rotate"),
                        Some(render_icon(
                            "lucide/refresh-cw.svg",
                            SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                            rgb(self.tokens.ui.warning),
                        )),
                        ToolbarButtonOptions {
                            text_color: Some(rgb(self.tokens.ui.warning)),
                            ..Default::default()
                        },
                        arm(McpClientAction::RotateCredential),
                    )),
            )
            .child(self.card_separator())
            .child(self.setting_row(
                "settings_view.network.mcp_approval_mode",
                "settings_view.network.mcp_approval_mode_hint",
                editor_mode_picker,
                cx,
            ))
            .child(self.card_separator())
            .child(self.terminal_scope_row(
                "mcp-edit-include-user-terminals",
                client.include_user_terminals,
                self.press(McpSettingsRequest::SetIncludeUserTerminals(
                    client.client_ref.clone(),
                    !client.include_user_terminals,
                )),
                cx,
            ))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.network.mcp_group_basic")),
            )
            .child(families);

        let dialog = dialog
            .child(header.child(dialog_description(
                &self.tokens,
                self.i18n.t("settings_view.network.external_clients_hint"),
            )))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        oxideterm_gpui_ui::modal::modal_body(&self.tokens)
                            .id("public-mcp-client-editor-body")
                            .flex_1()
                            .min_h(px(0.0))
                            .min_w(px(0.0))
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(self.scroll)
                            .child(body_content),
                    )
                    .vertical_scrollbar(self.scroll),
            )
            .child(
                dialog_footer(&self.tokens)
                    .border_color(oxideterm_gpui_ui::control_border_color(&self.tokens))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t(toggle_key),
                        None,
                        ToolbarButtonOptions::default(),
                        self.press(McpSettingsRequest::SetEnabled(
                            client_ref_for_toggle,
                            next_enabled,
                        )),
                    ))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.network.revoke_client"),
                        Some(render_icon(
                            "lucide/trash-2.svg",
                            SETTINGS_PUBLIC_MCP_ACTION_ICON_SIZE,
                            rgb(self.tokens.ui.error),
                        )),
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Ghost,
                                ..Default::default()
                            },
                            text_color: Some(rgb(self.tokens.ui.error)),
                            ..Default::default()
                        },
                        arm(McpClientAction::Remove),
                    ))
                    .child(div().flex_1())
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.terminal.command_specs_close"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Default,
                                ..ButtonOptions::default()
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        self.press(McpSettingsRequest::CloseEditor),
                    )),
            );
        Some(self.client_dialog(dialog))
    }

    fn client_dialog(&self, dialog: Div) -> AnyElement {
        dismissible_dialog_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                self.press(McpSettingsRequest::CloseEditor),
            )
            .child(oxideterm_gpui_ui::modal::dialog_enter(
                &self.tokens,
                "settings-mcp-client-dialog",
                oxideterm_gpui_ui::modal::overlay_content_boundary(dialog),
            ))
            .into_any_element()
    }
}

pub struct McpClientDialog {
    body: Rc<dyn Fn(&App) -> Option<AnyElement>>,
    _changed: Subscription,
}

impl McpClientDialog {
    pub fn new(
        state: &Entity<SettingsWorkspaceEntity>,
        body: Rc<dyn Fn(&App) -> Option<AnyElement>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.observe(state, |_, state, cx| {
            if state.read(cx).public_mcp_client_editor.is_some() {
                cx.notify();
            }
        });
        Self {
            body,
            _changed: changed,
        }
    }
}

impl Render for McpClientDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.body)(cx).unwrap_or_else(|| div().into_any_element())
    }
}

mod stdio;
pub use stdio::public_mcp_stdio_json;
