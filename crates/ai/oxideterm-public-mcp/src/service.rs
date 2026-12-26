use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, LazyLock},
};

use base64::Engine;
use http::{header::AUTHORIZATION, request::Parts};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::{
        CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, CustomRequest,
        CustomResult, ErrorCode, Implementation, InitializeResult, JsonObject, ListToolsResult,
        PaginatedRequestParams, ProtocolVersion, ServerCapabilities, Tool, ToolAnnotations,
    },
    service::RequestContext,
};
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{
    approval::ApprovalStore,
    artifact::ArtifactStore,
    audit::{AuditAuthorization, AuditStore},
    auth::{ClientApprovalMode, ClientProjection, ClientRegistry, ToolGroup},
    broker::{BrokerError, DomainBroker},
    calls::{
        AddonsInstallArgs, AddonsListArgs, AddonsRemoveArgs, AddonsSetEnabledArgs, AuditSearchArgs,
        BrowseConnectionsArgs, CancelCommandArgs, CancelOperationArgs, CommandOutputArgs,
        CommandStateArgs, ConnectNodeArgs, CredentialStatusArgs, DescribeConnectionArgs,
        DesktopActArgs, DesktopButtonState, DesktopClipboardImageFormat, DesktopClipboardPayload,
        DesktopFrameArgs, DesktopGesture, DesktopHandleArgs, DesktopInputArgs, DesktopInputEvent,
        DisconnectNodeArgs, FilesCloseArgs, FilesCompareArgs, FilesListArgs, FilesMoveArgs,
        FilesOpenArgs, FilesReadArgs, FilesRemoveArgs, FilesStatArgs, FilesWriteArgs,
        ForgetCredentialArgs, ForwardHandleArgs, ForwardKind, ForwardsChangeArgs,
        ForwardsDiscoverPortsArgs, ForwardsListArgs, ForwardsOpenArgs, ForwardsRemoveArgs,
        HostToolsCaptureArgs, HostToolsCatalogArgs, HostToolsOperateArgs, InspectNodeArgs,
        OpenDesktopArgs, OpenTerminalArgs, OperationStateArgs, PublicCredentialSlot,
        PublicDesktopMouseButton, PublicToolCall, QuickCommandsDescribeArgs, QuickCommandsListArgs,
        QuickCommandsRemoveArgs, QuickCommandsRunArgs, QuickCommandsSaveArgs, ReadArtifactArgs,
        ReadDesktopClipboardArgs, ReadTerminalArgs, RecordingsControlArgs, RecordingsExportArgs,
        RecordingsSearchArgs, RecordingsStatusArgs, ReleaseNodeArgs, RemovePublicConnectionArgs,
        RequestAccessArgs, ResizeDesktopArgs, ResizeTerminalArgs, RevertArgs, RevokeAccessArgs,
        SavePublicConnectionArgs, StageArtifactArgs, StartCommandArgs, StartTransferArgs,
        StoreCredentialArgs, SubmitTerminalArgs, SyncApplyPlanArgs, SyncPublishPreviewArgs,
        SyncPullPreviewArgs, SyncRestoreArgs, SyncStatusArgs, TerminalHandleArgs, ToolEnvelope,
        ToolOutcome, TransferHandleArgs, WorkspaceApplyEditsArgs, WorkspaceCloseArgs,
        WorkspaceFileEdits, WorkspaceMountArgs, WorkspaceReadArgs, WorkspaceSearchArgs,
        WorkspaceTextEdit, WorkspaceTreeArgs, WriteDesktopClipboardArgs,
    },
    handles::{ApprovalRef, ClientRef, ConnectionRef, NodeRef, TerminalRef, WorkspaceRef},
};

const TOOL_LIST_CACHE_TTL_MS: u64 = 1_000;
const COMMAND_TEXT_LIMIT_BYTES: usize = 64 * 1024;
const WORKING_DIRECTORY_LIMIT_BYTES: usize = 16 * 1024;
const ARTIFACT_STAGE_LIMIT_BYTES: usize = 16 * 1024 * 1024;
const QUICK_COMMAND_NAME_LIMIT_BYTES: usize = 160;
const QUICK_COMMAND_BODY_LIMIT_BYTES: usize = 4 * 1024;
const QUICK_COMMAND_DESCRIPTION_LIMIT_BYTES: usize = 1024;
const QUICK_COMMAND_ARGUMENT_LIMIT: usize = 32;
const QUICK_COMMAND_ARGUMENT_NAME_LIMIT_BYTES: usize = 64;
const QUICK_COMMAND_ARGUMENT_VALUE_LIMIT_BYTES: usize = 8 * 1024;
const QUICK_COMMAND_ARGUMENT_TOTAL_LIMIT_BYTES: usize = 64 * 1024;
const QUICK_COMMAND_PARAMETER_DEFAULT_LIMIT_BYTES: usize = 1024;
const QUICK_COMMAND_PARAMETER_CHOICE_LIMIT: usize = 64;
const QUICK_COMMAND_HOST_PATTERN_LIMIT: usize = 32;
const QUICK_COMMAND_HOST_PATTERN_LIMIT_BYTES: usize = 256;
const ADDON_ID_LIMIT_BYTES: usize = 255;
const FORWARD_ENDPOINT_LIMIT_BYTES: usize = 255;
const FORWARD_DESCRIPTION_LIMIT_BYTES: usize = 512;
const FORWARD_REVISION_LIMIT_BYTES: usize = 80;
const REMOTE_PATH_LIMIT_BYTES: usize = 16 * 1024;
const FILE_LIST_LIMIT_MAXIMUM: u32 = 500;
const FILE_READ_LIMIT_MAXIMUM: u32 = 4 * 1024 * 1024;
const WORKSPACE_EDIT_FILE_LIMIT: usize = 16;
const WORKSPACE_EDIT_COUNT_LIMIT: usize = 512;
const WORKSPACE_EDIT_REPLACEMENT_LIMIT_BYTES: usize = 4 * 1024 * 1024;
const WORKSPACE_SEARCH_PATTERN_LIMIT_BYTES: usize = 8 * 1024;
const WORKSPACE_SEARCH_RESULT_LIMIT: u32 = 500;
const TERMINAL_INPUT_LIMIT_BYTES: usize = 256 * 1024;
const TERMINAL_QUERY_LIMIT_BYTES: usize = 4 * 1024;
const TERMINAL_LINE_LIMIT_MAXIMUM: u32 = 1_000;
const TERMINAL_MATCH_LIMIT_MAXIMUM: u32 = 500;
const TERMINAL_DIMENSION_MAXIMUM: u16 = 1_000;
const TERMINAL_TITLE_LIMIT_BYTES: usize = 256;
const RECORDING_TITLE_LIMIT_BYTES: usize = 256;
const RECORDING_QUERY_LIMIT_BYTES: usize = 4 * 1024;
const RECORDING_SEARCH_LIMIT_MAXIMUM: u32 = 50;
const DESKTOP_MIN_WIDTH: u32 = 200;
const DESKTOP_MIN_HEIGHT: u32 = 120;
const DESKTOP_MAX_DIMENSION: u32 = 8_192;
const DESKTOP_KEY_CODE_LIMIT_BYTES: usize = 128;
const DESKTOP_KEY_TEXT_LIMIT_BYTES: usize = 4 * 1024;
const DESKTOP_TEXT_INPUT_LIMIT_BYTES: usize = 256 * 1024;
const DESKTOP_CLIPBOARD_TEXT_LIMIT_BYTES: usize = 1024 * 1024;
const DESKTOP_WHEEL_DELTA_LIMIT: f32 = 10_000.0;
const CREDENTIAL_SECRET_LIMIT_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
pub struct PublicMcpService {
    state: Arc<PublicMcpState>,
}

pub struct PublicMcpState {
    pub clients: Arc<ClientRegistry>,
    pub approvals: Arc<ApprovalStore>,
    pub audit: Arc<AuditStore>,
    pub artifacts: Arc<ArtifactStore>,
    pub broker: Arc<DomainBroker>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct CommitActionArgs {
    approval_ref: ApprovalRef,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
struct StartCommandSchema {
    node_ref: NodeRef,
    command: String,
    #[serde(default)]
    working_directory: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct StartCommandMetadata {
    node_ref: NodeRef,
    #[serde(default)]
    working_directory: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
struct SubmitTerminalSchema {
    input_state: Option<crate::TerminalInputState>,
    terminal_ref: TerminalRef,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    bytes_base64: Option<String>,
    #[serde(default)]
    append_enter: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkspaceTextEditSchema {
    start_byte: u32,
    end_byte: u32,
    replacement: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkspaceFileEditsSchema {
    path: String,
    expected_revision: String,
    edits: Vec<WorkspaceTextEditSchema>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkspaceApplyEditsSchema {
    workspace_ref: WorkspaceRef,
    files: Vec<WorkspaceFileEditsSchema>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitTerminalMetadata {
    input_state: Option<crate::TerminalInputState>,
    terminal_ref: TerminalRef,
    #[serde(default)]
    append_enter: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
#[serde(deny_unknown_fields)]
struct StoreCredentialSchema {
    connection_ref: ConnectionRef,
    slot: PublicCredentialSlot,
    new_secret: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreCredentialMetadata {
    connection_ref: ConnectionRef,
    slot: PublicCredentialSlot,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum DesktopInputEventSchema {
    MouseMove {
        x: u32,
        y: u32,
    },
    MouseButton {
        x: u32,
        y: u32,
        button: PublicDesktopMouseButton,
        state: DesktopButtonState,
    },
    Wheel {
        x: u32,
        y: u32,
        delta_x: f32,
        delta_y: f32,
    },
    Key {
        code: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        meta: bool,
        state: DesktopButtonState,
    },
    Text {
        text: String,
    },
    ReleaseAll,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
#[serde(deny_unknown_fields)]
struct DesktopInputSchema {
    desktop_ref: crate::DesktopRef,
    graphics_epoch: u64,
    event: DesktopInputEventSchema,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum DesktopClipboardPayloadSchema {
    Text {
        text: String,
    },
    Image {
        artifact_ref: crate::ArtifactRef,
        format: DesktopClipboardImageFormat,
    },
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
#[serde(deny_unknown_fields)]
struct WriteDesktopClipboardSchema {
    desktop_ref: crate::DesktopRef,
    payload: DesktopClipboardPayloadSchema,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
struct StageArtifactSchema {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    bytes_base64: Option<String>,
    #[serde(default)]
    media_type: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct StageArtifactMetadata {
    #[serde(default)]
    media_type: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
struct QuickCommandsSaveSchema {
    #[serde(default)]
    quickcommand_ref: Option<crate::QuickCommandRef>,
    name: String,
    command: String,
    category: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    host_pattern: Option<String>,
    #[serde(default)]
    host_patterns: Option<Vec<String>>,
    #[serde(default)]
    parameters: Option<Vec<crate::PublicQuickCommandParameter>>,
    #[serde(default)]
    protocols: Option<Vec<crate::PublicQuickCommandTargetProtocol>>,
    #[serde(default)]
    confirmation: Option<crate::PublicQuickCommandConfirmationPolicy>,
    expected_revision: u64,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuickCommandsSaveMetadata {
    #[serde(default)]
    quickcommand_ref: Option<crate::QuickCommandRef>,
    name: String,
    category: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    host_pattern: Option<String>,
    #[serde(default)]
    host_patterns: Option<Vec<String>>,
    #[serde(default)]
    parameters: Option<Vec<crate::PublicQuickCommandParameter>>,
    #[serde(default)]
    protocols: Option<Vec<crate::PublicQuickCommandTargetProtocol>>,
    #[serde(default)]
    confirmation: Option<crate::PublicQuickCommandConfirmationPolicy>,
    expected_revision: u64,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "this type exists only to generate the public tool schema"
)]
struct QuickCommandsRunSchema {
    quickcommand_ref: crate::QuickCommandRef,
    node_ref: NodeRef,
    expected_revision: u64,
    #[serde(default)]
    arguments: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuickCommandsRunMetadata {
    quickcommand_ref: crate::QuickCommandRef,
    node_ref: NodeRef,
    expected_revision: u64,
}

#[derive(Debug, Clone, Serialize)]
struct CatalogEntry {
    name: &'static str,
    tool_group: ToolGroup,
    additional_tool_groups: &'static [ToolGroup],
    requires_approval: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    always_confirm_for: Option<&'static str>,
}

impl PublicMcpService {
    pub fn new(state: Arc<PublicMcpState>) -> Self {
        Self { state }
    }

    fn resolve_client(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> Result<ClientProjection, McpError> {
        let authorization = context
            .extensions
            .get::<Parts>()
            .and_then(|parts| parts.headers.get(AUTHORIZATION))
            .and_then(|value| value.to_str().ok())
            .ok_or_else(unauthorized_error)?;
        self.state
            .clients
            .authenticate_bearer(authorization)
            .ok_or_else(unauthorized_error)
    }

    fn visible_tools(&self, client: &ClientProjection) -> Vec<Tool> {
        tool_definitions()
            .iter()
            .filter(|definition| definition.is_visible_to(client))
            .map(|definition| definition.tool.clone())
            .collect()
    }

    async fn execute_call(
        &self,
        client: &ClientProjection,
        mut call: PublicToolCall,
    ) -> CallToolResult {
        if !client.tool_groups.contains(&call.required_group())
            || call
                .additional_required_groups()
                .iter()
                .any(|group| !client.tool_groups.contains(group))
        {
            if let Some(mut context) = oxideterm_audit::AuditContext::current_request()
                .or_else(oxideterm_audit::AuditContext::current)
            {
                context.source = oxideterm_audit::AuditSource::Mcp;
                context.agent_id = Some(oxideterm_audit::redact(client.client_ref.as_str()));
                let mut audit = context.operation(
                    oxideterm_audit::AuditCategory::Automation,
                    "mcp_call",
                    Some(call.tool_name()),
                );
                audit.authorization(
                    oxideterm_audit::AuditAuthorization::Denied,
                    Some("mcp_tool_group_disabled"),
                );
                audit.finish(
                    oxideterm_audit::AuditOutcome::Denied,
                    oxideterm_audit::AuditEvidence::Request,
                    None,
                    None,
                );
            }
            return tool_error(
                "tool_group_disabled",
                "This tool group is disabled for the client",
            );
        }

        if client.approval_mode == ClientApprovalMode::Unattended
            && matches!(&call, PublicToolCall::RequestAccess(_))
        {
            return tool_error(
                "tool_group_disabled",
                "Enable additional tool groups in OxideTerm settings",
            );
        }
        let input_check = match &call {
            PublicToolCall::SubmitTerminal(args) => {
                Some((&args.terminal_ref, &args.input_state, None))
            }
            PublicToolCall::ControlTerminal(args) => {
                Some((&args.terminal_ref, &args.input_state, Some(args.action)))
            }
            _ => None,
        };
        let confirm_target = if let Some((id, state, control)) = input_check {
            let check = PublicToolCall::CheckTerminalInput {
                terminal_ref: id.clone(),
                input_state: state.clone(),
                control,
            };
            match self
                .state
                .broker
                .execute(
                    &self.state.clients,
                    client.approval_mode,
                    client.client_ref.clone(),
                    check,
                    None,
                )
                .await
            {
                Ok(result) if matches!(result.outcome, ToolOutcome::Failed) => {
                    return envelope_result(result);
                }
                Ok(result) => match result.data.as_ref().and_then(serde_json::Value::as_bool) {
                    Some(required) => {
                        let Some(backend) = result.terminal_backend else {
                            return tool_error(
                                "terminal_unavailable",
                                "The terminal backend is unavailable",
                            );
                        };
                        match &mut call {
                            PublicToolCall::SubmitTerminal(args) => {
                                args.checked_backend = Some(backend)
                            }
                            PublicToolCall::ControlTerminal(args) => {
                                args.checked_backend = Some(backend)
                            }
                            _ => unreachable!(),
                        }
                        required
                    }
                    None => {
                        return tool_error(
                            "terminal_unavailable",
                            "Could not verify the terminal input target",
                        );
                    }
                },
                Err(error) => return tool_error("workspace_unavailable", error.to_string()),
            }
        } else if let PublicToolCall::OpenTerminal(args) = &call
            && let crate::TerminalOpenSource::Discovery { target_ref } = &args.source
        {
            let check = PublicToolCall::CheckDiscoveryTarget {
                target_ref: target_ref.clone(),
            };
            match self
                .state
                .broker
                .execute(
                    &self.state.clients,
                    client.approval_mode,
                    client.client_ref.clone(),
                    check,
                    None,
                )
                .await
            {
                Ok(result) if matches!(result.outcome, ToolOutcome::Completed) => true,
                Ok(result) => return envelope_result(result),
                Err(error) => return tool_error("workspace_unavailable", error.to_string()),
            }
        } else {
            false
        };
        let (call, confirm_saved_command) = if call.requires_domain_preparation()
            && client.approval_mode == ClientApprovalMode::Standard
        {
            // Expand saved commands on the host before showing the exact payload to the user.
            match self
                .state
                .broker
                .execute(
                    &self.state.clients,
                    client.approval_mode,
                    client.client_ref.clone(),
                    call,
                    oxideterm_audit::AuditContext::current_request(),
                )
                .await
            {
                Ok(mut result) => match result.prepared_quick_command.take() {
                    Some((args, confirm)) => {
                        (PublicToolCall::PreparedQuickCommandRun(args), confirm)
                    }
                    None => return envelope_result(result),
                },
                Err(error) => return tool_error("workspace_unavailable", error.to_string()),
            }
        } else {
            (call, false)
        };
        if confirm_target
            || ((call.requires_approval() || confirm_saved_command)
                && client.approval_mode == ClientApprovalMode::Standard)
        {
            let tool_name = call.tool_name();
            let target = call.target_summary();
            let backend = call.checked_terminal_backend().cloned();
            let approval = match self.state.approvals.stage_waiting(
                &self.state.broker,
                client.client_ref.clone(),
                call,
            ) {
                Ok(approval) => approval,
                Err(error) => return tool_error("approval_unavailable", error.to_string()),
            };
            self.state.audit.record_fields(
                client.client_ref.clone(),
                tool_name,
                &target,
                AuditAuthorization::AppApproval,
                ToolOutcome::Accepted,
            );
            let decision = if let Some(backend) = backend {
                tokio::select! {
                    biased;
                    _ = backend.cancelled() => Err(crate::ApprovalError::Rejected),
                    decision = approval.wait() => decision,
                }
            } else {
                approval.wait().await
            };
            return match decision {
                Ok((call, audit)) => self.dispatch_after_approval(client, call, audit).await,
                Err(error) => tool_error("approval_unavailable", error.to_string()),
            };
        }

        let authorization =
            if call.requires_approval() && client.approval_mode == ClientApprovalMode::Unattended {
                AuditAuthorization::Unattended
            } else {
                AuditAuthorization::NotRequired
            };
        self.execute_approved_call(
            client.client_ref.clone(),
            client.approval_mode,
            call,
            authorization,
            None,
        )
        .await
    }

    async fn execute_approved_call(
        &self,
        client_ref: ClientRef,
        expected_approval_mode: ClientApprovalMode,
        call: PublicToolCall,
        authorization: AuditAuthorization,
        parent_id: Option<String>,
    ) -> CallToolResult {
        let tool_name = call.tool_name().to_owned();
        let target = call.target_summary();
        let audit_context = oxideterm_audit::AuditContext::current_request()
            .or_else(oxideterm_audit::AuditContext::current)
            .map(|mut context| {
                context.source = oxideterm_audit::AuditSource::Mcp;
                context.agent_id = Some(oxideterm_audit::redact(client_ref.as_str()));
                context.parent_id = parent_id;
                context
            });
        let mut audit = audit_context.as_ref().map(|context| {
            context.operation(
                oxideterm_audit::AuditCategory::Automation,
                "mcp_call",
                Some(&tool_name),
            )
        });
        if let Some(audit) = audit.as_mut() {
            let decision = match authorization {
                AuditAuthorization::AppApproval | AuditAuthorization::Unattended => {
                    oxideterm_audit::AuditAuthorization::Approved
                }
                AuditAuthorization::NotRequired => oxideterm_audit::AuditAuthorization::NotRequired,
            };
            let policy_ref = match authorization {
                AuditAuthorization::AppApproval => Some("mcp_app_approval"),
                AuditAuthorization::Unattended => Some("mcp_unattended"),
                AuditAuthorization::NotRequired => None,
            };
            audit.authorization(decision, policy_ref);
        }
        let request_context = audit_context.map(|mut context| {
            context.parent_id = audit
                .as_ref()
                .and_then(|operation| operation.id().map(str::to_owned));
            context
        });
        let response = self
            .state
            .broker
            .dispatch(
                &self.state.clients,
                expected_approval_mode,
                client_ref.clone(),
                call,
                request_context,
                matches!(authorization, AuditAuthorization::AppApproval),
            )
            .await;
        if matches!(&response, Err(BrokerError::AuthorizationChanged)) {
            if let Some(audit) = audit.as_mut() {
                audit.authorization(
                    oxideterm_audit::AuditAuthorization::Denied,
                    Some("mcp_client_policy_changed"),
                );
            }
        }
        if let Some(audit) = audit {
            let outcome = match &response {
                Ok(envelope) => match &envelope.outcome {
                    ToolOutcome::Completed => oxideterm_audit::AuditOutcome::Succeeded,
                    ToolOutcome::Accepted => oxideterm_audit::AuditOutcome::Sent,
                    ToolOutcome::Failed => oxideterm_audit::AuditOutcome::Failed,
                },
                Err(BrokerError::AuthorizationChanged) => oxideterm_audit::AuditOutcome::Denied,
                Err(BrokerError::TimedOut) => oxideterm_audit::AuditOutcome::Unknown,
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            };
            audit.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        }
        match response {
            Ok(envelope) => {
                self.state.audit.record_fields(
                    client_ref,
                    tool_name,
                    &target,
                    authorization,
                    envelope.outcome.clone(),
                );
                envelope_result(envelope)
            }
            Err(error) => {
                self.state.audit.record_fields(
                    client_ref,
                    tool_name,
                    &target,
                    authorization,
                    ToolOutcome::Failed,
                );
                let error_code = match error {
                    BrokerError::AuthorizationChanged => "authorization_changed",
                    _ => "workspace_unavailable",
                };
                tool_error(error_code, error.to_string())
            }
        }
    }

    async fn commit_action(
        &self,
        client: &ClientProjection,
        arguments: JsonObject,
    ) -> CallToolResult {
        let args = match parse_arguments::<CommitActionArgs>(arguments) {
            Ok(args) => args,
            Err(error) => return *error,
        };
        let (call, approval_audit) = match self
            .state
            .approvals
            .take_approved_with_audit(&client.client_ref, &args.approval_ref)
        {
            Ok(call) => call,
            Err(error) => return tool_error("approval_unavailable", error.to_string()),
        };
        self.dispatch_after_approval(client, call, approval_audit)
            .await
    }

    async fn dispatch_after_approval(
        &self,
        client: &ClientProjection,
        call: PublicToolCall,
        approval_audit: Option<oxideterm_audit::AuditOperation>,
    ) -> CallToolResult {
        if !client.tool_groups.contains(&call.required_group())
            || call
                .additional_required_groups()
                .iter()
                .any(|group| !client.tool_groups.contains(group))
        {
            if let Some(mut audit) = approval_audit {
                audit.authorization(
                    oxideterm_audit::AuditAuthorization::Denied,
                    Some("mcp_group_revoked"),
                );
                audit.finish(
                    oxideterm_audit::AuditOutcome::Denied,
                    oxideterm_audit::AuditEvidence::Request,
                    None,
                    None,
                );
            }
            return tool_error(
                "tool_group_disabled",
                "The required tool group was disabled before commit",
            );
        }
        let parent_id = approval_audit
            .as_ref()
            .and_then(|operation| operation.id().map(str::to_owned));
        if let Some(audit) = approval_audit {
            audit.finish(
                oxideterm_audit::AuditOutcome::Sent,
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
        }
        self.execute_approved_call(
            client.client_ref.clone(),
            client.approval_mode,
            call,
            AuditAuthorization::AppApproval,
            parent_id,
        )
        .await
    }
}

impl ServerHandler for PublicMcpService {
    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
            .with_server_info(
                Implementation::new("oxideterm-public-mcp", oxideterm_environment::app_version())
                    .with_title("OxideTerm Public MCP")
                    .with_description("Authorized automation for the active OxideTerm workspace"),
            )
            .with_instructions(
                "Use only opaque public references. When a call needs approval, it waits for the user in OxideTerm and returns its result directly.",
            )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let client = self.resolve_client(&context)?;
        Ok(ListToolsResult::with_all_items(self.visible_tools(&client))
            .with_ttl_ms(TOOL_LIST_CACHE_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        static BY_NAME: LazyLock<HashMap<&str, &Tool>> = LazyLock::new(|| {
            tool_definitions()
                .iter()
                .map(|definition| (definition.tool.name.as_ref(), &definition.tool))
                .collect()
        });
        BY_NAME.get(name).copied().cloned()
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<CustomResult, McpError> {
        if request.method != "tools/call" {
            return Err(McpError::new(
                ErrorCode::METHOD_NOT_FOUND,
                request.method,
                None,
            ));
        }
        self.resolve_client(&context)?;
        // rmcp's untagged request enum falls through to CustomRequest when typed decoding fails.
        // Diagnose only this fallback; valid calls retain the SDK's normal dispatch path.
        Err(tools_call_dispatch_error(request.params.as_ref()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let client = self.resolve_client(&context)?;
        tokio::select! {
            biased;
            _ = context.ct.cancelled() => Ok(tool_error("request_cancelled", "The request was cancelled").into()),
            result = self.dispatch_tool(request, client) => result,
        }
    }
}

impl PublicMcpService {
    async fn dispatch_tool(
        &self,
        request: CallToolRequestParams,
        client: ClientProjection,
    ) -> Result<CallToolResponse, McpError> {
        let arguments = request.arguments.unwrap_or_default();
        let result = match request.name.as_ref() {
            "mcp_overview" => {
                let approval_policy = match client.approval_mode {
                    ClientApprovalMode::Standard => "in_app_approval",
                    ClientApprovalMode::Unattended => "unattended_for_enabled_groups",
                };
                CallToolResult::structured(json!({
                    "server": "OxideTerm Public MCP",
                    "protocol": ProtocolVersion::V_2026_07_28.to_string(),
                    "approval_policy": approval_policy,
                    "enabled_tool_groups": client.tool_groups,
                    "available_tool_groups": ToolGroup::selectable(),
                    "security": "Discovery opens and input to borrowed or discovery terminals require in-app confirmation in every mode. Client grants and app lock still apply.",
                }))
            }
            "mcp_catalog" => {
                let tools = tool_definitions()
                    .iter()
                    .filter(|definition| definition.is_visible_to(&client))
                    .map(|definition| CatalogEntry {
                        always_confirm_for: match definition.tool.name.as_ref() {
                            "terminals_open" => Some("discovery targets"),
                            "terminals_submit" | "terminals_control" => {
                                Some("borrowed or discovery terminals")
                            }
                            _ => None,
                        },
                        name: definition.tool.name.as_ref(),
                        tool_group: definition.group,
                        additional_tool_groups: definition.additional_groups,
                        requires_approval: definition.requires_approval
                            && client.approval_mode == ClientApprovalMode::Standard,
                    })
                    .collect::<Vec<_>>();
                let tool_groups = ToolGroup::selectable()
                    .iter()
                    .map(|group| {
                        json!({
                            "group": group,
                            "enabled": client.tool_groups.contains(group),
                        })
                    })
                    .collect::<Vec<_>>();
                CallToolResult::structured(json!({
                    "tools": tools,
                    "tool_groups": tool_groups,
                }))
            }
            "mcp_access_state" => {
                let access_requests = self
                    .state
                    .approvals
                    .list()
                    .into_iter()
                    .filter(|approval| {
                        approval.client_ref == client.client_ref
                            && approval.tool_name == "mcp_request_access"
                    })
                    .collect::<Vec<_>>();
                CallToolResult::structured(json!({
                    "client": client,
                    "selectable_groups": ToolGroup::selectable(),
                    "access_requests": access_requests,
                }))
            }
            "mcp_request_access" => match parse_arguments::<RequestAccessArgs>(arguments) {
                Ok(mut args) if access_groups_are_valid(&args.groups) => {
                    let requested_groups = args.groups.into_iter().collect::<BTreeSet<_>>();
                    args.groups = requested_groups
                        .into_iter()
                        .filter(|group| !client.tool_groups.contains(group))
                        .collect();
                    if args.groups.is_empty() {
                        CallToolResult::structured(json!({
                            "outcome": "already_granted",
                            "client": client,
                        }))
                    } else {
                        self.execute_call(&client, PublicToolCall::RequestAccess(args))
                            .await
                    }
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "Select one or more non-basic Public MCP tool groups",
                ),
                Err(error) => *error,
            },
            "mcp_revoke_access" => match parse_arguments::<RevokeAccessArgs>(arguments) {
                Ok(args) if access_groups_are_valid(&args.groups) => {
                    let groups = args
                        .groups
                        .into_iter()
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    self.execute_call(
                        &client,
                        PublicToolCall::RevokeAccess(RevokeAccessArgs { groups }),
                    )
                    .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "Select one or more non-basic Public MCP tool groups",
                ),
                Err(error) => *error,
            },
            "mcp_operation" => match parse_arguments::<OperationStateArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::OperationState(args))
                        .await
                }
                Err(error) => *error,
            },
            "mcp_cancel_operation" => match parse_arguments::<CancelOperationArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CancelOperation(args))
                        .await
                }
                Err(error) => *error,
            },
            "mcp_revert" => match parse_arguments::<RevertArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::Revert(args))
                        .await
                }
                Err(error) => *error,
            },
            "mcp_commit_action" => self.commit_action(&client, arguments).await,
            "connections_browse" => match parse_arguments::<BrowseConnectionsArgs>(arguments) {
                Ok(args)
                    if (args.origin.is_some()
                        || (args.limit.is_none() && args.cursor.is_none()))
                        && args.limit.is_none_or(|limit| (1..=500).contains(&limit)) =>
                {
                    self.execute_call(&client, PublicToolCall::BrowseConnections(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "Directory pagination requires origin and a page size between 1 and 500",
                ),
                Err(error) => *error,
            },
            "connections_describe" => match parse_arguments::<DescribeConnectionArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::DescribeConnection(args))
                        .await
                }
                Err(error) => *error,
            },
            "connections_save" => match parse_arguments::<SavePublicConnectionArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SaveConnection(Box::new(args)))
                        .await
                }
                Err(error) => *error,
            },
            "connections_remove" => {
                match parse_arguments::<RemovePublicConnectionArgs>(arguments) {
                    Ok(args) => {
                        self.execute_call(&client, PublicToolCall::RemoveConnection(args))
                            .await
                    }
                    Err(error) => *error,
                }
            }
            "credentials_status" => match parse_arguments::<CredentialStatusArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CredentialStatus(args))
                        .await
                }
                Err(error) => *error,
            },
            "credentials_store" => match parse_store_credential(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::StoreCredential(args))
                        .await
                }
                Err(error) => *error,
            },
            "credentials_forget" => match parse_arguments::<ForgetCredentialArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ForgetCredential(args))
                        .await
                }
                Err(error) => *error,
            },
            "sync_status" => match parse_arguments::<SyncStatusArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SyncStatus(args))
                        .await
                }
                Err(error) => *error,
            },
            "sync_pull_preview" => match parse_arguments::<SyncPullPreviewArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SyncPullPreview(args))
                        .await
                }
                Err(error) => *error,
            },
            "sync_publish_preview" => match parse_arguments::<SyncPublishPreviewArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SyncPublishPreview(args))
                        .await
                }
                Err(error) => *error,
            },
            "sync_apply_plan" => match parse_arguments::<SyncApplyPlanArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SyncApplyPlan(args))
                        .await
                }
                Err(error) => *error,
            },
            "sync_restore" => match parse_arguments::<SyncRestoreArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SyncRestore(args))
                        .await
                }
                Err(error) => *error,
            },
            "nodes_connect" => match parse_arguments::<ConnectNodeArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ConnectNode(args))
                        .await
                }
                Err(error) => *error,
            },
            "nodes_inspect" => match parse_arguments::<InspectNodeArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::InspectNode(args))
                        .await
                }
                Err(error) => *error,
            },
            "nodes_release" => match parse_arguments::<ReleaseNodeArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ReleaseNode(args))
                        .await
                }
                Err(error) => *error,
            },
            "nodes_disconnect" => match parse_arguments::<DisconnectNodeArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::DisconnectNode(args))
                        .await
                }
                Err(error) => *error,
            },
            "terminals_open" => match parse_arguments::<OpenTerminalArgs>(arguments) {
                Ok(args)
                    if terminal_dimensions_are_valid(args.cols, args.rows)
                        && args.title.as_deref().is_none_or(terminal_title_is_valid) =>
                {
                    self.execute_call(&client, PublicToolCall::OpenTerminal(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "Terminal dimensions must be between 2 and 1000 cells",
                ),
                Err(error) => *error,
            },
            "terminals_browse" => {
                match parse_arguments::<crate::calls::BrowseTerminalsArgs>(arguments) {
                    Ok(args)
                        if args.query.as_ref().is_none_or(|q| q.len() <= 1024)
                            && args.limit.is_none_or(|limit| (1..=500).contains(&limit)) =>
                    {
                        self.execute_call(&client, PublicToolCall::BrowseTerminals(args))
                            .await
                    }
                    Ok(_) => tool_error(
                        "invalid_arguments",
                        "Invalid terminal directory query or page size",
                    ),
                    Err(error) => *error,
                }
            }
            "terminals_release" => match parse_arguments::<TerminalHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ReleaseTerminal(args))
                        .await
                }
                Err(error) => *error,
            },
            "terminals_state" => match parse_arguments::<TerminalHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::TerminalState(args))
                        .await
                }
                Err(error) => *error,
            },
            "terminals_read" => match parse_arguments::<ReadTerminalArgs>(arguments) {
                Ok(args)
                    if args.line_limit > 0 && args.line_limit <= TERMINAL_LINE_LIMIT_MAXIMUM =>
                {
                    self.execute_call(&client, PublicToolCall::ReadTerminal(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The terminal line limit must be between 1 and 1000",
                ),
                Err(error) => *error,
            },
            "terminals_history" => {
                match parse_arguments::<crate::history::HistoryArgs>(arguments) {
                    Ok(args) if args.validate() => {
                        self.execute_call(&client, PublicToolCall::TerminalHistory(args))
                            .await
                    }
                    Ok(_) => tool_error(
                        "invalid_arguments",
                        "The terminal history request is invalid",
                    ),
                    Err(error) => *error,
                }
            }
            "terminals_find" => {
                match parse_arguments::<crate::calls::FindTerminalArgs>(arguments) {
                    Ok(args)
                        if !args.query.trim().is_empty()
                            && args.query.len() <= TERMINAL_QUERY_LIMIT_BYTES
                            && args.context_lines.is_none_or(|lines| lines <= 8)
                            && args.limit > 0
                            && args.limit <= TERMINAL_MATCH_LIMIT_MAXIMUM =>
                    {
                        self.execute_call(&client, PublicToolCall::FindTerminal(args))
                            .await
                    }
                    Ok(_) => tool_error(
                        "invalid_arguments",
                        "The terminal query, match limit, or context size is invalid (0–8 context lines per side)",
                    ),
                    Err(error) => *error,
                }
            }
            "terminals_submit" => match parse_terminal_submit(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::SubmitTerminal(args))
                        .await
                }
                Err(error) => *error,
            },
            "terminals_resize" => match parse_arguments::<ResizeTerminalArgs>(arguments) {
                Ok(args) if terminal_dimensions_are_valid(args.cols, args.rows) => {
                    self.execute_call(&client, PublicToolCall::ResizeTerminal(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "Terminal dimensions must be between 2 and 1000 cells",
                ),
                Err(error) => *error,
            },
            "terminals_control" => {
                match parse_arguments::<crate::calls::ControlTerminalArgs>(arguments) {
                    Ok(args) => {
                        self.execute_call(&client, PublicToolCall::ControlTerminal(args))
                            .await
                    }
                    Err(error) => *error,
                }
            }
            "terminals_close" => match parse_arguments::<TerminalHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CloseTerminal(args))
                        .await
                }
                Err(error) => *error,
            },
            "recordings_control" => match parse_arguments::<RecordingsControlArgs>(arguments) {
                Ok(args) if recording_control_is_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::RecordingsControl(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "Terminal recording input capture is unavailable or the title is invalid",
                ),
                Err(error) => *error,
            },
            "recordings_status" => match parse_arguments::<RecordingsStatusArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::RecordingsStatus(args))
                        .await
                }
                Err(error) => *error,
            },
            "recordings_search" => match parse_arguments::<RecordingsSearchArgs>(arguments) {
                Ok(args)
                    if !args.query.trim().is_empty()
                        && args.query.len() <= RECORDING_QUERY_LIMIT_BYTES
                        && args.limit > 0
                        && args.limit <= RECORDING_SEARCH_LIMIT_MAXIMUM =>
                {
                    self.execute_call(&client, PublicToolCall::RecordingsSearch(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The recording query or result limit is invalid",
                ),
                Err(error) => *error,
            },
            "recordings_export" => match parse_arguments::<RecordingsExportArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::RecordingsExport(args))
                        .await
                }
                Err(error) => *error,
            },
            "desktops_open" => match parse_arguments::<OpenDesktopArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::OpenDesktop(args))
                        .await
                }
                Err(error) => *error,
            },
            "desktops_state" => match parse_arguments::<DesktopHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::DesktopState(args))
                        .await
                }
                Err(error) => *error,
            },
            "desktops_frame" => match parse_arguments::<DesktopFrameArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::DesktopFrame(args))
                        .await
                }
                Err(error) => *error,
            },
            "desktops_act" => match parse_arguments::<DesktopActArgs>(arguments) {
                Ok(args)
                    if !matches!(&args.action, DesktopGesture::KeyChord { code, .. }
                    if code.trim().is_empty() || code.len() > DESKTOP_KEY_CODE_LIMIT_BYTES) =>
                {
                    self.execute_call(&client, PublicToolCall::DesktopAct(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "Supply a bounded remote key code"),
                Err(error) => *error,
            },
            "desktops_input" => match parse_arguments::<DesktopInputArgs>(arguments) {
                Ok(args) if desktop_input_is_valid(&args.event) => {
                    self.execute_call(&client, PublicToolCall::DesktopInput(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The remote desktop input event exceeds the supported bounds",
                ),
                Err(error) => *error,
            },
            "desktops_resize" => match parse_arguments::<ResizeDesktopArgs>(arguments) {
                Ok(args) if desktop_dimensions_are_valid(args.width, args.height) => {
                    self.execute_call(&client, PublicToolCall::ResizeDesktop(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The remote desktop dimensions are outside the supported range",
                ),
                Err(error) => *error,
            },
            "desktops_clipboard_read" => {
                match parse_arguments::<ReadDesktopClipboardArgs>(arguments) {
                    Ok(args) => {
                        self.execute_call(&client, PublicToolCall::ReadDesktopClipboard(args))
                            .await
                    }
                    Err(error) => *error,
                }
            }
            "desktops_clipboard_write" => {
                match parse_arguments::<WriteDesktopClipboardArgs>(arguments) {
                    Ok(args) if desktop_clipboard_payload_is_valid(&args.payload) => {
                        self.execute_call(&client, PublicToolCall::WriteDesktopClipboard(args))
                            .await
                    }
                    Ok(_) => tool_error(
                        "invalid_arguments",
                        "The remote desktop clipboard payload exceeds the supported bounds",
                    ),
                    Err(error) => *error,
                }
            }
            "desktops_reconnect" => match parse_arguments::<DesktopHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ReconnectDesktop(args))
                        .await
                }
                Err(error) => *error,
            },
            "desktops_close" => match parse_arguments::<DesktopHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CloseDesktop(args))
                        .await
                }
                Err(error) => *error,
            },
            "commands_start" => match parse_start_command(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::StartCommand(args))
                        .await
                }
                Err(error) => *error,
            },
            "commands_state" => match parse_arguments::<CommandStateArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CommandState(args))
                        .await
                }
                Err(error) => *error,
            },
            "commands_output" => match parse_arguments::<CommandOutputArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CommandOutput(args))
                        .await
                }
                Err(error) => *error,
            },
            "commands_cancel" => match parse_arguments::<CancelCommandArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::CancelCommand(args))
                        .await
                }
                Err(error) => *error,
            },
            "artifacts_stage" => match parse_stage_artifact(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::StageArtifact(args))
                        .await
                }
                Err(error) => *error,
            },
            "artifacts_read" => match parse_arguments::<ReadArtifactArgs>(arguments) {
                Ok(args) if args.length > 0 && args.length <= 256 * 1024 => {
                    self.execute_call(&client, PublicToolCall::ReadArtifact(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The artifact read length must be between 1 and 262144 bytes",
                ),
                Err(error) => *error,
            },
            "transfers_start" => match parse_arguments::<StartTransferArgs>(arguments) {
                Ok(args) => match validate_start_transfer_args(&args) {
                    Ok(()) => {
                        self.execute_call(&client, PublicToolCall::TransferStart(args))
                            .await
                    }
                    Err(message) => tool_error("invalid_arguments", message),
                },
                Err(error) => *error,
            },
            "transfers_status" => match parse_arguments::<TransferHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::TransferStatus(args))
                        .await
                }
                Err(error) => *error,
            },
            "transfers_cancel" => match parse_arguments::<TransferHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::TransferCancel(args))
                        .await
                }
                Err(error) => *error,
            },
            "workspaces_mount" => match parse_arguments::<WorkspaceMountArgs>(arguments) {
                Ok(args) if args.root.as_deref().is_none_or(remote_path_is_valid) => {
                    self.execute_call(&client, PublicToolCall::WorkspaceMount(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The workspace root is invalid"),
                Err(error) => *error,
            },
            "workspaces_tree" => match parse_arguments::<WorkspaceTreeArgs>(arguments) {
                Ok(args) if workspace_tree_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::WorkspaceTree(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The workspace tree request is invalid"),
                Err(error) => *error,
            },
            "workspaces_read" => match parse_arguments::<WorkspaceReadArgs>(arguments) {
                Ok(args) if remote_path_is_valid(&args.path) => {
                    self.execute_call(&client, PublicToolCall::WorkspaceRead(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The workspace path is invalid"),
                Err(error) => *error,
            },
            "workspaces_apply_edits" => match parse_workspace_apply_edits(arguments) {
                Ok(args) if workspace_apply_edits_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::WorkspaceApplyEdits(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The structured workspace edit exceeds the supported bounds",
                ),
                Err(error) => *error,
            },
            "workspaces_search" => match parse_arguments::<WorkspaceSearchArgs>(arguments) {
                Ok(args) if workspace_search_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::WorkspaceSearch(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The workspace search request is invalid",
                ),
                Err(error) => *error,
            },
            "workspaces_close" => match parse_arguments::<WorkspaceCloseArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::WorkspaceClose(args))
                        .await
                }
                Err(error) => *error,
            },
            "mcp_audit_search" => match parse_arguments::<AuditSearchArgs>(arguments) {
                Ok(args) if args.limit > 0 && args.limit <= 200 => {
                    self.execute_call(&client, PublicToolCall::AuditSearch(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The audit result limit must be between 1 and 200",
                ),
                Err(error) => *error,
            },
            "hosttools_catalog" => match parse_arguments::<HostToolsCatalogArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::HostToolsCatalog(args))
                        .await
                }
                Err(error) => *error,
            },
            "hosttools_capture" => match parse_arguments::<HostToolsCaptureArgs>(arguments) {
                Ok(args) if args.limit > 0 && args.limit <= 500 => {
                    self.execute_call(&client, PublicToolCall::HostToolsCapture(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The Host Tools row limit must be between 1 and 500",
                ),
                Err(error) => *error,
            },
            "hosttools_operate" => match parse_arguments::<HostToolsOperateArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::HostToolsOperate(Box::new(args)))
                        .await
                }
                Err(error) => *error,
            },
            "quickcommands_list" => match parse_arguments::<QuickCommandsListArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::QuickCommandsList(args))
                        .await
                }
                Err(error) => *error,
            },
            "quickcommands_describe" => {
                match parse_arguments::<QuickCommandsDescribeArgs>(arguments) {
                    Ok(args) => {
                        self.execute_call(&client, PublicToolCall::QuickCommandsDescribe(args))
                            .await
                    }
                    Err(error) => *error,
                }
            }
            "quickcommands_save" => match parse_quick_commands_save(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::QuickCommandsSave(Box::new(args)))
                        .await
                }
                Err(error) => *error,
            },
            "quickcommands_remove" => match parse_arguments::<QuickCommandsRemoveArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::QuickCommandsRemove(args))
                        .await
                }
                Err(error) => *error,
            },
            "quickcommands_run" => match parse_quick_commands_run(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::QuickCommandsRun(args))
                        .await
                }
                Err(error) => *error,
            },
            "addons_list" => match parse_arguments::<AddonsListArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::AddonsList(args))
                        .await
                }
                Err(error) => *error,
            },
            "addons_install" => match parse_arguments::<AddonsInstallArgs>(arguments) {
                Ok(args) if managed_addon_install_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::AddonsInstall(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The expected identity and SHA-256 checksum must be valid",
                ),
                Err(error) => *error,
            },
            "addons_set_enabled" => match parse_arguments::<AddonsSetEnabledArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::AddonsSetEnabled(args))
                        .await
                }
                Err(error) => *error,
            },
            "addons_remove" => match parse_arguments::<AddonsRemoveArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::AddonsRemove(args))
                        .await
                }
                Err(error) => *error,
            },
            "forwards_list" => match parse_arguments::<ForwardsListArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsList(args))
                        .await
                }
                Err(error) => *error,
            },
            "forwards_open" => match parse_arguments::<ForwardsOpenArgs>(arguments) {
                Ok(args) if forwards_open_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsOpen(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The forward bind and target definition is invalid",
                ),
                Err(error) => *error,
            },
            "forwards_change" => match parse_arguments::<ForwardsChangeArgs>(arguments) {
                Ok(args) if forward_patch_is_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsChange(args))
                        .await
                }
                Ok(_) => tool_error(
                    "invalid_arguments",
                    "The forward patch and expected revision are required",
                ),
                Err(error) => *error,
            },
            "forwards_stop" => match parse_arguments::<ForwardHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsStop(args))
                        .await
                }
                Err(error) => *error,
            },
            "forwards_restart" => match parse_arguments::<ForwardHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsRestart(args))
                        .await
                }
                Err(error) => *error,
            },
            "forwards_remove" => match parse_arguments::<ForwardsRemoveArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsRemove(args))
                        .await
                }
                Err(error) => *error,
            },
            "forwards_metrics" => match parse_arguments::<ForwardHandleArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::ForwardsMetrics(args))
                        .await
                }
                Err(error) => *error,
            },
            "forwards_discover_ports" => {
                match parse_arguments::<ForwardsDiscoverPortsArgs>(arguments) {
                    Ok(args) => {
                        self.execute_call(&client, PublicToolCall::ForwardsDiscoverPorts(args))
                            .await
                    }
                    Err(error) => *error,
                }
            }
            "files_open" => match parse_arguments::<FilesOpenArgs>(arguments) {
                Ok(args) if files_open_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::FilesOpen(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The SFTP root path is invalid"),
                Err(error) => *error,
            },
            "files_close" => match parse_arguments::<FilesCloseArgs>(arguments) {
                Ok(args) => {
                    self.execute_call(&client, PublicToolCall::FilesClose(args))
                        .await
                }
                Err(error) => *error,
            },
            "files_list" => match parse_arguments::<FilesListArgs>(arguments) {
                Ok(args) if files_list_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::FilesList(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The file listing request is invalid"),
                Err(error) => *error,
            },
            "files_stat" => match parse_arguments::<FilesStatArgs>(arguments) {
                Ok(args) if remote_path_is_valid(&args.path) => {
                    self.execute_call(&client, PublicToolCall::FilesStat(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The remote path is invalid"),
                Err(error) => *error,
            },
            "files_read" => match parse_arguments::<FilesReadArgs>(arguments) {
                Ok(args) if files_read_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::FilesRead(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The file read request is invalid"),
                Err(error) => *error,
            },
            "files_compare" => match parse_arguments::<FilesCompareArgs>(arguments) {
                Ok(args) if remote_path_is_valid(&args.path) => {
                    self.execute_call(&client, PublicToolCall::FilesCompare(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The remote path is invalid"),
                Err(error) => *error,
            },
            "files_write" => match parse_arguments::<FilesWriteArgs>(arguments) {
                Ok(args) if files_write_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::FilesWrite(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The file write request is invalid"),
                Err(error) => *error,
            },
            "files_move" => match parse_arguments::<FilesMoveArgs>(arguments) {
                Ok(args) if files_move_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::FilesMove(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The file move request is invalid"),
                Err(error) => *error,
            },
            "files_remove" => match parse_arguments::<FilesRemoveArgs>(arguments) {
                Ok(args) if files_remove_args_are_valid(&args) => {
                    self.execute_call(&client, PublicToolCall::FilesRemove(args))
                        .await
                }
                Ok(_) => tool_error("invalid_arguments", "The file removal request is invalid"),
                Err(error) => *error,
            },
            _ => tool_error("unknown_tool", "The requested tool is not implemented"),
        };
        Ok(result.into())
    }
}

struct ToolDefinition {
    tool: Tool,
    group: ToolGroup,
    additional_groups: &'static [ToolGroup],
    requires_approval: bool,
}

impl ToolDefinition {
    fn with_additional_groups(mut self, additional_groups: &'static [ToolGroup]) -> Self {
        self.additional_groups = additional_groups;
        self
    }

    fn is_visible_to(&self, client: &ClientProjection) -> bool {
        client.tool_groups.contains(&self.group)
            && self
                .additional_groups
                .iter()
                .all(|group| client.tool_groups.contains(group))
    }
}

fn tool_definitions() -> &'static [ToolDefinition] {
    // Only schemas and declarations are shared. Visibility and approval depend on the caller.
    static DEFINITIONS: LazyLock<Vec<ToolDefinition>> = LazyLock::new(build_tool_definitions);
    &DEFINITIONS
}

fn build_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        define_tool::<EmptyArgs>(
            "mcp_overview",
            "Describe the OxideTerm public MCP endpoint and its authorization model.",
            ToolGroup::Basic,
            true,
            false,
        ),
        define_tool::<EmptyArgs>(
            "mcp_catalog",
            "List the tool groups visible to the current authorized client.",
            ToolGroup::Basic,
            true,
            false,
        ),
        define_tool::<EmptyArgs>(
            "mcp_access_state",
            "Show the current client's enabled tool groups without returning its credential.",
            ToolGroup::Basic,
            true,
            false,
        ),
        define_tool::<RequestAccessArgs>(
            "mcp_request_access",
            "Request additional tool groups in on-demand mode. In unattended mode, configure new groups in OxideTerm settings.",
            ToolGroup::Basic,
            false, true,
        ),
        define_tool::<RevokeAccessArgs>(
            "mcp_revoke_access",
            "Immediately disable selected tool groups for this client and release their capabilities.",
            ToolGroup::Basic,
            false,
            false,
        ),
        define_tool::<OperationStateArgs>(
            "mcp_operation",
            "Read redacted state and progress for a client-owned background operation.",
            ToolGroup::Basic,
            true,
            false,
        ),
        define_tool::<CancelOperationArgs>(
            "mcp_cancel_operation",
            "Request cancellation of a client-owned background operation without claiming rollback.",
            ToolGroup::Basic,
            false,
            false,
        ),
        define_tool::<RevertArgs>(
            "mcp_revert",
            "Apply the exact inverse retained for a client-owned Cloud Sync undo handle.",
            ToolGroup::Basic,
            false,
            true,
        ),
        define_tool::<BrowseConnectionsArgs>(
            "connections_browse",
            "Browse saved connections. Set origin to saved, discovered or all for bounded pages. Dynamic targets have no known transport before opening and do not match connection_types filters.",
            ToolGroup::ConnectionDirectory,
            true,
            false,
        ),
        define_tool::<DescribeConnectionArgs>(
            "connections_describe",
            "Read one saved connection projection without secret values.",
            ToolGroup::ConnectionRead,
            true,
            false,
        ),
        define_tool::<SavePublicConnectionArgs>(
            "connections_save",
            "Create or update a typed saved connection profile without secret values.",
            ToolGroup::ConnectionManage,
            false,
            true,
        ),
        define_tool::<RemovePublicConnectionArgs>(
            "connections_remove",
            "Remove a saved connection with explicit protected-credential handling.",
            ToolGroup::ConnectionManage,
            false,
            true,
        ),
        define_tool::<CredentialStatusArgs>(
            "credentials_status",
            "Report configured protected credential slots without returning values or storage references.",
            ToolGroup::CredentialManage,
            true,
            false,
        ),
        define_tool::<StoreCredentialSchema>(
            "credentials_store",
            "Store a new credential directly in OxideTerm's protected backend without exposing existing values.",
            ToolGroup::CredentialManage,
            false,
            true,
        ),
        define_tool::<ForgetCredentialArgs>(
            "credentials_forget",
            "Forget one protected credential slot without returning its previous value.",
            ToolGroup::CredentialManage,
            false,
            true,
        ),
        define_tool::<SyncStatusArgs>(
            "sync_status",
            "Read Cloud Sync state and configured capability without locations, tokens, or protected references.",
            ToolGroup::CloudSync,
            true,
            false,
        ),
        define_tool::<SyncPullPreviewArgs>(
            "sync_pull_preview",
            "Prepare a bounded causal Cloud Sync merge plan without applying or publishing it. Concurrent values remain unresolved until explicitly chosen.",
            ToolGroup::CloudSync,
            true,
            false,
        ),
        define_tool::<SyncPublishPreviewArgs>(
            "sync_publish_preview",
            "Prepare a bounded causal Cloud Sync merge and publication plan. Force selects this device's candidate where available; secrets are never returned.",
            ToolGroup::CloudSync,
            true,
            false,
        ),
        define_tool::<SyncApplyPlanArgs>(
            "sync_apply_plan",
            "Apply one prepared causal sync plan on the live configuration owner, then publish an immutable encrypted snapshot. Unresolved conflicts keep local values.",
            ToolGroup::CloudSync,
            false,
            true,
        ),
        define_tool::<SyncRestoreArgs>(
            "sync_restore",
            "Restore an exact local checkpoint returned by a prior Cloud Sync apply.",
            ToolGroup::CloudSync,
            false,
            true,
        ),
        define_tool::<ConnectNodeArgs>(
            "nodes_connect",
            "Connect or acquire an SSH node. Use background=true for batches or MFA. Returns node_ref when ready, otherwise poll the returned operation_ref with mcp_operation. Omit background to wait up to 30 seconds.",
            ToolGroup::NodeSession,
            false,
            true,
        ),
        define_tool::<InspectNodeArgs>(
            "nodes_inspect",
            "Inspect the public state of an acquired node.",
            ToolGroup::NodeSession,
            true,
            false,
        ),
        define_tool::<ReleaseNodeArgs>(
            "nodes_release",
            "Release this MCP client's node consumer without disconnecting the physical node.",
            ToolGroup::NodeSession,
            false,
            false,
        ),
        define_tool::<DisconnectNodeArgs>(
            "nodes_disconnect",
            "Explicitly disconnect the physical node after user approval.",
            ToolGroup::NodeSession,
            false,
            true,
        ),
        define_tool::<OpenTerminalArgs>(
            "terminals_open",
            "Open a visible terminal from a node, saved connection, local shell, or discovery target. Discovery returns an operation_ref after in-app confirmation. Poll mcp_operation for the new terminal_ref.",
            ToolGroup::TerminalSession,
            false,
            true,
        ),
        define_tool::<crate::calls::BrowseTerminalsArgs>(
            "terminals_browse", "List accessible terminal panes and their positions without reading screen contents.", ToolGroup::TerminalObserve, true, false,
        ),
        define_tool::<TerminalHandleArgs>(
            "terminals_release", "Release this client's borrowed terminal reference without closing the pane.", ToolGroup::TerminalObserve, true, false,
        ),
        define_tool::<TerminalHandleArgs>(
            "terminals_state",
            "Read terminal lifecycle, dimensions, transport, and capabilities without content.",
            ToolGroup::TerminalObserve,
            true,
            false,
        ),
        define_tool::<ReadTerminalArgs>(
            "terminals_read",
            "Read the visible viewport with a generation cursor. A live viewport can issue input_state for a borrowed pane. Use terminals_history for output independent of user scrolling.",
            ToolGroup::TerminalObserve,
            true,
            false,
        ),
        define_tool::<crate::history::HistoryArgs>(
            "terminals_history",
            "Read frozen primary or alternate terminal history independent of user scrolling. Select all or screen, page using next_cursor, and release when done. Snapshot replaces the selected client slot (0 or 1); serialize each slot. release_slot abandons a lost snapshot under memory pressure. unchanged is not command completion.",
            ToolGroup::TerminalObserve,
            true,
            false,
        ),
        define_tool::<crate::calls::FindTerminalArgs>(
            "terminals_find",
            "Search literal text in the active or primary terminal buffer. Omit context_lines for coordinates in reading order. Set it to 0–8 to return the newest matches and their surrounding physical rows, within a shared 256 KiB text limit.",
            ToolGroup::TerminalObserve,
            true,
            false,
        ),
        define_tool::<SubmitTerminalSchema>(
            "terminals_submit",
            "Submit exact text or bytes. Borrowed panes require input_state from a recent live viewport. Borrowed and discovery terminals require in-app confirmation.",
            ToolGroup::TerminalInput,
            false,
            true,
        ),
        define_tool::<ResizeTerminalArgs>(
            "terminals_resize",
            "Resize the live terminal grid using its current cell metrics. Measured panes limit the requested dimensions to their viewport capacity; the response reports the accepted dimensions.",
            ToolGroup::TerminalSession,
            false,
            false,
        ),
        define_tool::<crate::calls::ControlTerminalArgs>(
            "terminals_control",
            "Apply one typed control supported by the terminal's actual transport.",
            ToolGroup::TerminalInput,
            false,
            true,
        ),
        define_tool::<TerminalHandleArgs>(
            "terminals_close",
            "Close this client-owned terminal without disconnecting a shared physical SSH node.",
            ToolGroup::TerminalSession,
            false,
            false,
        ),
        define_tool::<RecordingsControlArgs>(
            "recordings_control",
            "Start, pause, resume, or stop an output-only recording on a client-owned terminal.",
            ToolGroup::RecordingControl,
            false,
            true,
        ),
        define_tool::<RecordingsStatusArgs>(
            "recordings_status",
            "Read recording state and bounded metadata without returning terminal content.",
            ToolGroup::RecordingControl,
            true,
            false,
        ),
        define_tool::<RecordingsSearchArgs>(
            "recordings_search",
            "Search bounded snippets in one stopped client-owned terminal recording.",
            ToolGroup::RecordingContent,
            true,
            false,
        ),
        define_tool::<RecordingsExportArgs>(
            "recordings_export",
            "Export one stopped terminal recording to a client-scoped temporary artifact.",
            ToolGroup::RecordingContent,
            false,
            true,
        )
        .with_additional_groups(&[ToolGroup::ArtifactTransfer]),
        define_tool::<OpenDesktopArgs>(
            "desktops_open",
            "Open a real saved RDP or VNC profile in a visible OxideTerm tab.",
            ToolGroup::DesktopSession,
            false,
            true,
        ),
        define_tool::<DesktopHandleArgs>(
            "desktops_state",
            "Read the session, security, framebuffer, input, and clipboard capability state.",
            ToolGroup::DesktopObserve,
            true,
            false,
        ),
        define_tool::<DesktopFrameArgs>(
            "desktops_frame",
            "Encode the latest bounded framebuffer as a client-scoped PNG artifact.",
            ToolGroup::DesktopObserve,
            true,
            false,
        )
        .with_additional_groups(&[ToolGroup::ArtifactTransfer]),
        define_tool::<DesktopActArgs>(
            "desktops_act",
            "Click, drag, or press a key chord in framebuffer pixel coordinates; returns the resulting desktop as a PNG image. Local input interrupts the gesture.",
            ToolGroup::DesktopInput, false, true,
        ).with_additional_groups(&[ToolGroup::DesktopObserve, ToolGroup::ArtifactTransfer]),
        define_tool::<DesktopInputSchema>(
            "desktops_input",
            "Send one strict mouse, wheel, key, text, or release-all event for the current framebuffer epoch.",
            ToolGroup::DesktopInput,
            false,
            true,
        ),
        define_tool::<ResizeDesktopArgs>(
            "desktops_resize",
            "Request a bounded remote framebuffer resize when the provider supports it.",
            ToolGroup::DesktopInput,
            false,
            false,
        ),
        define_tool::<ReadDesktopClipboardArgs>(
            "desktops_clipboard_read",
            "Read the latest remote clipboard value; image content also requires artifact transfer.",
            ToolGroup::DesktopClipboard,
            true,
            false,
        ),
        define_tool::<WriteDesktopClipboardSchema>(
            "desktops_clipboard_write",
            "Write exact text or a bounded image artifact; images also require artifact transfer.",
            ToolGroup::DesktopClipboard,
            false,
            true,
        ),
        define_tool::<DesktopHandleArgs>(
            "desktops_reconnect",
            "Reconnect the existing client-owned remote desktop session using its retained profile.",
            ToolGroup::DesktopSession,
            false,
            true,
        ),
        define_tool::<DesktopHandleArgs>(
            "desktops_close",
            "Release all remote inputs and close the client-owned desktop helper and tab.",
            ToolGroup::DesktopSession,
            false,
            false,
        ),
        define_tool::<StartCommandSchema>(
            "commands_start",
            "Start a command on an acquired SSH node and return a command handle.",
            ToolGroup::CommandExecute,
            false,
            true,
        ),
        define_tool::<CommandStateArgs>(
            "commands_state",
            "Read the state and exit status of a command handle.",
            ToolGroup::CommandObserve,
            true,
            false,
        ),
        define_tool::<CommandOutputArgs>(
            "commands_output",
            "Read a bounded output range from a command handle.",
            ToolGroup::CommandObserve,
            true,
            false,
        ),
        define_tool::<CancelCommandArgs>(
            "commands_cancel",
            "Cancel a running command owned by this client.",
            ToolGroup::CommandExecute,
            false,
            false,
        ),
        define_tool::<StageArtifactSchema>(
            "artifacts_stage",
            "Stage bounded content in OxideTerm's client-scoped temporary artifact store.",
            ToolGroup::ArtifactTransfer,
            false,
            false,
        ),
        define_tool::<ReadArtifactArgs>(
            "artifacts_read",
            "Read a bounded range from a temporary artifact owned by this client.",
            ToolGroup::ArtifactTransfer,
            true,
            false,
        ),
        define_tool::<StartTransferArgs>(
            "transfers_start",
            "Start a background SFTP upload or download between an authorized remote path and either client-owned artifact storage (bounded files) or an absolute local file or directory path (unbounded size; directories auto-stream via tar archive with recursive fallback).",
            ToolGroup::ArtifactTransfer,
            false,
            true,
        ),
        define_tool::<TransferHandleArgs>(
            "transfers_status",
            "Read transfer progress, strategy, and completed artifact or item count for one client-owned transfer.",
            ToolGroup::ArtifactTransfer,
            true,
            false,
        ),
        define_tool::<TransferHandleArgs>(
            "transfers_cancel",
            "Cancel one client-owned background transfer without disconnecting its SSH node.",
            ToolGroup::ArtifactTransfer,
            false,
            false,
        ),
        define_tool::<WorkspaceMountArgs>(
            "workspaces_mount",
            "Mount a client-scoped remote IDE workspace beneath an authorized SFTP root.",
            ToolGroup::WorkspaceRead,
            false,
            false,
        ),
        define_tool::<WorkspaceTreeArgs>(
            "workspaces_tree",
            "List one bounded page from a mounted remote IDE workspace tree.",
            ToolGroup::WorkspaceRead,
            true,
            false,
        ),
        define_tool::<WorkspaceReadArgs>(
            "workspaces_read",
            "Read one bounded editable text file and its conflict-detection revision.",
            ToolGroup::WorkspaceRead,
            true,
            false,
        ),
        define_tool::<WorkspaceApplyEditsSchema>(
            "workspaces_apply_edits",
            "Apply bounded byte-range text edits after checking every observed file revision.",
            ToolGroup::WorkspaceEdit,
            false,
            true,
        ),
        define_tool::<WorkspaceSearchArgs>(
            "workspaces_search",
            "Search a mounted workspace through the node agent or bounded remote fallback.",
            ToolGroup::WorkspaceRead,
            true,
            false,
        ),
        define_tool::<WorkspaceCloseArgs>(
            "workspaces_close",
            "Release one IDE workspace consumer without disconnecting the physical SSH node.",
            ToolGroup::WorkspaceRead,
            false,
            false,
        ),
        define_tool::<AuditSearchArgs>(
            "mcp_audit_search",
            "Search this client's own redacted Public MCP audit records.",
            ToolGroup::AuditRead,
            true,
            false,
        ),
        define_tool::<HostToolsCatalogArgs>(
            "hosttools_catalog",
            "List the fixed typed Host Tools resources available for an acquired SSH node.",
            ToolGroup::HostToolsObserve,
            true,
            false,
        ),
        define_tool::<HostToolsCaptureArgs>(
            "hosttools_capture",
            "Capture one bounded typed Host Tools snapshot without accepting shell text.",
            ToolGroup::HostToolsObserve,
            true,
            false,
        ),
        define_tool::<HostToolsOperateArgs>(
            "hosttools_operate",
            "Run one fixed typed Host Tools action without accepting shell or plugin calls.",
            ToolGroup::HostToolsOperate,
            false,
            true,
        ),
        define_tool::<QuickCommandsListArgs>(
            "quickcommands_list",
            "List saved Quick Command metadata without returning command bodies.",
            ToolGroup::QuickCommandRead,
            true,
            false,
        ),
        define_tool::<QuickCommandsDescribeArgs>(
            "quickcommands_describe",
            "Read one saved Quick Command body under its separate content grant.",
            ToolGroup::QuickCommandContentRead,
            true,
            false,
        ),
        define_tool::<QuickCommandsSaveSchema>(
            "quickcommands_save",
            "Create or update one saved Quick Command at an expected store revision.",
            ToolGroup::QuickCommandManage,
            false,
            true,
        ),
        define_tool::<QuickCommandsRemoveArgs>(
            "quickcommands_remove",
            "Remove one saved Quick Command at an expected store revision.",
            ToolGroup::QuickCommandManage,
            false,
            true,
        ),
        define_tool::<QuickCommandsRunSchema>(
            "quickcommands_run",
            "Expand and execute one saved Quick Command on an acquired SSH node.",
            ToolGroup::QuickCommandExecute,
            false,
            true,
        ),
        define_tool::<AddonsListArgs>(
            "addons_list",
            "List installed addon metadata without exposing local paths or plugin call surfaces.",
            ToolGroup::AddonRead,
            true,
            false,
        ),
        define_tool::<AddonsInstallArgs>(
            "addons_install",
            "Install a checksum-verified addon package from a client-owned temporary artifact.",
            ToolGroup::AddonManage,
            false,
            true,
        )
        .with_additional_groups(&[ToolGroup::ArtifactTransfer]),
        define_tool::<AddonsSetEnabledArgs>(
            "addons_set_enabled",
            "Enable or disable an installed addon through OxideTerm's managed lifecycle.",
            ToolGroup::AddonManage,
            false,
            true,
        ),
        define_tool::<AddonsRemoveArgs>(
            "addons_remove",
            "Remove an installed addon while explicitly choosing whether to retain its settings.",
            ToolGroup::AddonManage,
            false,
            true,
        ),
        define_tool::<ForwardsListArgs>(
            "forwards_list",
            "List bounded port-forward projections without exposing internal rule identities.",
            ToolGroup::ForwardRead,
            true,
            false,
        ),
        define_tool::<ForwardsOpenArgs>(
            "forwards_open",
            "Open one typed local, remote, or dynamic forward on an acquired SSH node.",
            ToolGroup::ForwardManage,
            false,
            true,
        ),
        define_tool::<ForwardsChangeArgs>(
            "forwards_change",
            "Change one owned or explicitly listed forward at an expected revision.",
            ToolGroup::ForwardManage,
            false,
            true,
        ),
        define_tool::<ForwardHandleArgs>(
            "forwards_stop",
            "Stop one forward without releasing the MCP node or other forward consumers.",
            ToolGroup::ForwardManage,
            false,
            true,
        ),
        define_tool::<ForwardHandleArgs>(
            "forwards_restart",
            "Restart one stopped forward using its existing typed definition.",
            ToolGroup::ForwardManage,
            false,
            true,
        ),
        define_tool::<ForwardsRemoveArgs>(
            "forwards_remove",
            "Remove one runtime forward and optionally its saved definition.",
            ToolGroup::ForwardManage,
            false,
            true,
        ),
        define_tool::<ForwardHandleArgs>(
            "forwards_metrics",
            "Read connection and byte counters for one forward.",
            ToolGroup::ForwardRead,
            true,
            false,
        ),
        define_tool::<ForwardsDiscoverPortsArgs>(
            "forwards_discover_ports",
            "Run one bounded typed remote listening-port scan without starting a profiler.",
            ToolGroup::ForwardRead,
            true,
            false,
        ),
        define_tool::<FilesOpenArgs>(
            "files_open",
            "Open a client-scoped SFTP capability rooted at a canonical remote directory.",
            ToolGroup::FileRead,
            false,
            false,
        ),
        define_tool::<FilesCloseArgs>(
            "files_close",
            "Release one SFTP capability without disconnecting its shared SSH node.",
            ToolGroup::FileRead,
            false,
            false,
        ),
        define_tool::<FilesListArgs>(
            "files_list",
            "List one bounded page of entries beneath an authorized SFTP root.",
            ToolGroup::FileRead,
            true,
            false,
        ),
        define_tool::<FilesStatArgs>(
            "files_stat",
            "Read public metadata and a revision for one authorized remote path.",
            ToolGroup::FileRead,
            true,
            false,
        ),
        define_tool::<FilesReadArgs>(
            "files_read",
            "Read one bounded remote file range into a client-owned temporary artifact.",
            ToolGroup::FileRead,
            true,
            false,
        )
        .with_additional_groups(&[ToolGroup::ArtifactTransfer]),
        define_tool::<FilesCompareArgs>(
            "files_compare",
            "Compare one bounded remote file with a client-owned artifact without changing it.",
            ToolGroup::FileRead,
            true,
            false,
        )
        .with_additional_groups(&[ToolGroup::ArtifactTransfer]),
        define_tool::<FilesWriteArgs>(
            "files_write",
            "Write one client-owned artifact to an authorized remote path.",
            ToolGroup::FileWrite,
            false,
            true,
        )
        .with_additional_groups(&[ToolGroup::ArtifactTransfer]),
        define_tool::<FilesMoveArgs>(
            "files_move",
            "Move one authorized remote path within the same SFTP root.",
            ToolGroup::FileWrite,
            false,
            true,
        ),
        define_tool::<FilesRemoveArgs>(
            "files_remove",
            "Remove one authorized remote path with explicit recursive intent.",
            ToolGroup::FileWrite,
            false,
            true,
        ),
    ]
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
struct EmptyArgs {}

fn define_tool<T: JsonSchema>(
    name: &'static str,
    description: &'static str,
    group: ToolGroup,
    read_only: bool,
    requires_approval: bool,
) -> ToolDefinition {
    let annotations = ToolAnnotations::new()
        .read_only(read_only)
        .destructive(requires_approval)
        .open_world(!read_only);
    ToolDefinition {
        tool: Tool::new(name, description, schema_object::<T>()).with_annotations(annotations),
        group,
        additional_groups: &[],
        requires_approval,
    }
}

fn schema_object<T: JsonSchema>() -> JsonObject {
    let mut schema = serde_json::to_value(schema_for!(T))
        .ok()
        .and_then(|value| match value {
            Value::Object(object) => Some(object),
            _ => None,
        })
        .unwrap_or_default();

    // MCP tool arguments cross the protocol as JSON objects, even when the schema uses oneOf.
    schema.insert("type".to_owned(), Value::String("object".to_owned()));
    schema
}

fn parse_arguments<T: DeserializeOwned>(arguments: JsonObject) -> Result<T, Box<CallToolResult>> {
    serde_json::from_value(Value::Object(arguments)).map_err(|error| {
        Box::new(tool_error(
            "invalid_arguments",
            format!("The tool arguments are invalid: {error}"),
        ))
    })
}

fn access_groups_are_valid(groups: &[ToolGroup]) -> bool {
    !groups.is_empty()
        && groups.len() <= ToolGroup::selectable().len()
        && groups
            .iter()
            .all(|group| ToolGroup::selectable().contains(group))
}

fn parse_start_command(mut arguments: JsonObject) -> Result<StartCommandArgs, Box<CallToolResult>> {
    let command = match arguments.remove("command") {
        Some(Value::String(command))
            if !command.trim().is_empty() && command.len() <= COMMAND_TEXT_LIMIT_BYTES =>
        {
            Zeroizing::new(command)
        }
        _ => {
            return Err(Box::new(tool_error(
                "invalid_arguments",
                "The command must be a non-empty string within the supported size limit",
            )));
        }
    };
    let metadata = parse_arguments::<StartCommandMetadata>(arguments)?;
    if metadata
        .working_directory
        .as_ref()
        .is_some_and(|directory| directory.len() > WORKING_DIRECTORY_LIMIT_BYTES)
    {
        return Err(Box::new(tool_error(
            "invalid_arguments",
            "The working directory exceeds the supported size limit",
        )));
    }
    Ok(StartCommandArgs {
        node_ref: metadata.node_ref,
        command,
        working_directory: metadata.working_directory.map(Zeroizing::new),
    })
}

fn parse_workspace_apply_edits(
    arguments: JsonObject,
) -> Result<WorkspaceApplyEditsArgs, Box<CallToolResult>> {
    let schema = parse_arguments::<WorkspaceApplyEditsSchema>(arguments)?;
    Ok(WorkspaceApplyEditsArgs {
        workspace_ref: schema.workspace_ref,
        files: schema
            .files
            .into_iter()
            .map(|file| WorkspaceFileEdits {
                path: file.path,
                expected_revision: file.expected_revision,
                edits: file
                    .edits
                    .into_iter()
                    .map(|edit| WorkspaceTextEdit {
                        start_byte: edit.start_byte,
                        end_byte: edit.end_byte,
                        replacement: Zeroizing::new(edit.replacement),
                    })
                    .collect(),
            })
            .collect(),
    })
}

fn parse_store_credential(
    mut arguments: JsonObject,
) -> Result<StoreCredentialArgs, Box<CallToolResult>> {
    // Move the incoming secret into a zeroizing owner before parsing non-secret metadata.
    let new_secret = match arguments.remove("new_secret") {
        Some(Value::String(secret))
            if !secret.is_empty() && secret.len() <= CREDENTIAL_SECRET_LIMIT_BYTES =>
        {
            Zeroizing::new(secret)
        }
        _ => {
            return Err(Box::new(tool_error(
                "invalid_arguments",
                "The new credential must be non-empty and within the supported size limit",
            )));
        }
    };
    let metadata = parse_arguments::<StoreCredentialMetadata>(arguments)?;
    Ok(StoreCredentialArgs {
        connection_ref: metadata.connection_ref,
        slot: metadata.slot,
        new_secret,
    })
}

fn parse_terminal_submit(
    mut arguments: JsonObject,
) -> Result<SubmitTerminalArgs, Box<CallToolResult>> {
    let text = arguments.remove("text");
    let bytes_base64 = arguments.remove("bytes_base64");
    let (input, is_text) = match (text, bytes_base64) {
        (Some(Value::String(text)), None) if text.len() <= TERMINAL_INPUT_LIMIT_BYTES => {
            (Zeroizing::new(text.into_bytes()), true)
        }
        (None, Some(Value::String(encoded))) => {
            let encoded = Zeroizing::new(encoded);
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(encoded.as_bytes())
                .map_err(|_| {
                    Box::new(tool_error(
                        "invalid_arguments",
                        "bytes_base64 must contain valid base64",
                    ))
                })?;
            if decoded.len() > TERMINAL_INPUT_LIMIT_BYTES {
                return Err(Box::new(tool_error(
                    "input_too_large",
                    "Terminal input exceeds the 262144-byte limit",
                )));
            }
            (Zeroizing::new(decoded), false)
        }
        _ => {
            return Err(Box::new(tool_error(
                "invalid_arguments",
                "Provide exactly one of text or bytes_base64 within the supported limit",
            )));
        }
    };
    let metadata = parse_arguments::<SubmitTerminalMetadata>(arguments)?;
    if input.is_empty() && !metadata.append_enter {
        return Err(Box::new(tool_error(
            "invalid_arguments",
            "Terminal input cannot be empty unless append_enter is true",
        )));
    }
    Ok(SubmitTerminalArgs {
        checked_backend: None,
        input_state: metadata.input_state,
        terminal_ref: metadata.terminal_ref,
        input,
        append_enter: metadata.append_enter,
        is_text,
    })
}

fn terminal_dimensions_are_valid(cols: u16, rows: u16) -> bool {
    (2..=TERMINAL_DIMENSION_MAXIMUM).contains(&cols)
        && (2..=TERMINAL_DIMENSION_MAXIMUM).contains(&rows)
}

fn terminal_title_is_valid(title: &str) -> bool {
    !title.trim().is_empty()
        && title.len() <= TERMINAL_TITLE_LIMIT_BYTES
        && !title.chars().any(char::is_control)
}

fn recording_control_is_valid(args: &RecordingsControlArgs) -> bool {
    match args {
        RecordingsControlArgs::Start {
            title,
            capture_input,
            ..
        } => {
            !capture_input
                && title.as_deref().is_none_or(|title| {
                    !title.trim().is_empty()
                        && title.len() <= RECORDING_TITLE_LIMIT_BYTES
                        && !title.chars().any(char::is_control)
                })
        }
        RecordingsControlArgs::Pause { .. }
        | RecordingsControlArgs::Resume { .. }
        | RecordingsControlArgs::Stop { .. } => true,
    }
}

fn desktop_dimensions_are_valid(width: u32, height: u32) -> bool {
    (DESKTOP_MIN_WIDTH..=DESKTOP_MAX_DIMENSION).contains(&width)
        && (DESKTOP_MIN_HEIGHT..=DESKTOP_MAX_DIMENSION).contains(&height)
}

fn desktop_input_is_valid(event: &DesktopInputEvent) -> bool {
    match event {
        DesktopInputEvent::MouseMove { .. } | DesktopInputEvent::MouseButton { .. } => true,
        DesktopInputEvent::Wheel {
            delta_x, delta_y, ..
        } => {
            delta_x.is_finite()
                && delta_y.is_finite()
                && delta_x.abs() <= DESKTOP_WHEEL_DELTA_LIMIT
                && delta_y.abs() <= DESKTOP_WHEEL_DELTA_LIMIT
                && (delta_x.abs() > f32::EPSILON || delta_y.abs() > f32::EPSILON)
        }
        DesktopInputEvent::Key { code, text, .. } => {
            !code.trim().is_empty()
                && code.len() <= DESKTOP_KEY_CODE_LIMIT_BYTES
                && !code.chars().any(char::is_control)
                && text
                    .as_deref()
                    .is_none_or(|text| text.len() <= DESKTOP_KEY_TEXT_LIMIT_BYTES)
        }
        DesktopInputEvent::Text { text } => {
            !text.is_empty() && text.len() <= DESKTOP_TEXT_INPUT_LIMIT_BYTES
        }
        DesktopInputEvent::ReleaseAll => true,
    }
}

fn desktop_clipboard_payload_is_valid(payload: &DesktopClipboardPayload) -> bool {
    match payload {
        DesktopClipboardPayload::Text { text } => {
            !text.is_empty() && text.len() <= DESKTOP_CLIPBOARD_TEXT_LIMIT_BYTES
        }
        DesktopClipboardPayload::Image { .. } => true,
    }
}

fn parse_stage_artifact(
    mut arguments: JsonObject,
) -> Result<StageArtifactArgs, Box<CallToolResult>> {
    let content = arguments.remove("content");
    let bytes_base64 = arguments.remove("bytes_base64");
    let (bytes, default_media_type) = match (content, bytes_base64) {
        (Some(Value::String(content)), None) if content.len() <= ARTIFACT_STAGE_LIMIT_BYTES => (
            Zeroizing::new(content.into_bytes()),
            "text/plain; charset=utf-8",
        ),
        (None, Some(Value::String(encoded))) => {
            let encoded = Zeroizing::new(encoded);
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(encoded.as_bytes())
                .map_err(|_| {
                    Box::new(tool_error(
                        "invalid_arguments",
                        "bytes_base64 must contain valid standard Base64",
                    ))
                })?;
            if decoded.len() > ARTIFACT_STAGE_LIMIT_BYTES {
                return Err(Box::new(tool_error(
                    "invalid_arguments",
                    "The decoded artifact exceeds the supported staging limit",
                )));
            }
            (Zeroizing::new(decoded), "application/octet-stream")
        }
        _ => {
            return Err(Box::new(tool_error(
                "invalid_arguments",
                "Provide exactly one bounded content or bytes_base64 value",
            )));
        }
    };
    let metadata = parse_arguments::<StageArtifactMetadata>(arguments)?;
    Ok(StageArtifactArgs {
        bytes,
        media_type: metadata
            .media_type
            .unwrap_or_else(|| default_media_type.to_owned()),
        name: metadata.name,
    })
}

fn parse_quick_commands_save(
    mut arguments: JsonObject,
) -> Result<QuickCommandsSaveArgs, Box<CallToolResult>> {
    let command = match arguments.remove("command") {
        Some(Value::String(command))
            if !command.trim().is_empty() && command.len() <= QUICK_COMMAND_BODY_LIMIT_BYTES =>
        {
            Zeroizing::new(command)
        }
        _ => {
            return Err(Box::new(tool_error(
                "invalid_arguments",
                "The Quick Command body must be non-empty and at most 4096 bytes",
            )));
        }
    };
    let metadata = parse_arguments::<QuickCommandsSaveMetadata>(arguments)?;
    if metadata.name.trim().is_empty() || metadata.name.len() > QUICK_COMMAND_NAME_LIMIT_BYTES {
        return Err(Box::new(tool_error(
            "invalid_arguments",
            "The Quick Command name must be non-empty and at most 160 bytes",
        )));
    }
    if metadata.host_pattern.is_some() && metadata.host_patterns.is_some() {
        return Err(Box::new(tool_error(
            "invalid_arguments",
            "Provide host_pattern or host_patterns, not both",
        )));
    }
    if !quick_commands_save_metadata_is_bounded(&metadata) {
        return Err(Box::new(tool_error(
            "invalid_arguments",
            "The Quick Command definition exceeds its supported limits",
        )));
    }
    Ok(QuickCommandsSaveArgs {
        quickcommand_ref: metadata.quickcommand_ref,
        name: metadata.name,
        command,
        category: metadata.category,
        description: metadata.description,
        host_pattern: metadata.host_pattern,
        host_patterns: metadata.host_patterns,
        parameters: metadata.parameters,
        protocols: metadata.protocols,
        confirmation: metadata.confirmation,
        expected_revision: metadata.expected_revision,
    })
}

fn parse_quick_commands_run(
    mut arguments: JsonObject,
) -> Result<QuickCommandsRunArgs, Box<CallToolResult>> {
    let parameter_values = match arguments.remove("arguments") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(values)) => {
            if values.len() > QUICK_COMMAND_ARGUMENT_LIMIT {
                return Err(Box::new(tool_error(
                    "invalid_arguments",
                    "Too many Quick Command arguments were provided",
                )));
            }
            let mut total_bytes = 0usize;
            values
                .into_iter()
                .map(|(name, value)| match value {
                    Value::String(value)
                        if name.len() <= QUICK_COMMAND_ARGUMENT_NAME_LIMIT_BYTES
                            && value.len() <= QUICK_COMMAND_ARGUMENT_VALUE_LIMIT_BYTES
                            && total_bytes.saturating_add(value.len())
                                <= QUICK_COMMAND_ARGUMENT_TOTAL_LIMIT_BYTES =>
                    {
                        total_bytes = total_bytes.saturating_add(value.len());
                        Ok((name, Zeroizing::new(value)))
                    }
                    Value::String(_) => Err(Box::new(tool_error(
                        "invalid_arguments",
                        "Quick Command arguments exceed their supported limits",
                    ))),
                    _ => Err(Box::new(tool_error(
                        "invalid_arguments",
                        "Quick Command argument values must be strings",
                    ))),
                })
                .collect::<Result<_, _>>()?
        }
        Some(_) => {
            return Err(Box::new(tool_error(
                "invalid_arguments",
                "Quick Command arguments must be an object",
            )));
        }
    };
    let metadata = parse_arguments::<QuickCommandsRunMetadata>(arguments)?;
    Ok(QuickCommandsRunArgs {
        quickcommand_ref: metadata.quickcommand_ref,
        node_ref: metadata.node_ref,
        expected_revision: metadata.expected_revision,
        arguments: parameter_values,
    })
}

fn quick_commands_save_metadata_is_bounded(metadata: &QuickCommandsSaveMetadata) -> bool {
    if metadata.category.trim().is_empty()
        || metadata.category.len() > 128
        || metadata
            .description
            .as_ref()
            .is_some_and(|value| value.len() > QUICK_COMMAND_DESCRIPTION_LIMIT_BYTES)
        || metadata
            .protocols
            .as_ref()
            .is_some_and(|protocols| protocols.len() > 6)
    {
        return false;
    }
    let host_patterns = metadata.host_patterns.as_deref().unwrap_or_default();
    if host_patterns.len() > QUICK_COMMAND_HOST_PATTERN_LIMIT
        || host_patterns
            .iter()
            .any(|pattern| pattern.len() > QUICK_COMMAND_HOST_PATTERN_LIMIT_BYTES)
        || metadata
            .host_pattern
            .as_ref()
            .is_some_and(|pattern| pattern.len() > QUICK_COMMAND_HOST_PATTERN_LIMIT_BYTES)
    {
        return false;
    }
    let parameters = metadata.parameters.as_deref().unwrap_or_default();
    if parameters.len() > QUICK_COMMAND_ARGUMENT_LIMIT {
        return false;
    }
    let mut total_bytes = metadata.description.as_ref().map_or(0, String::len)
        + metadata.host_pattern.as_ref().map_or(0, String::len)
        + host_patterns.iter().map(String::len).sum::<usize>();
    for parameter in parameters {
        if parameter.name.len() > QUICK_COMMAND_ARGUMENT_NAME_LIMIT_BYTES
            || parameter.label.len() > QUICK_COMMAND_NAME_LIMIT_BYTES
            || parameter
                .default_value
                .as_ref()
                .is_some_and(|value| value.len() > QUICK_COMMAND_PARAMETER_DEFAULT_LIMIT_BYTES)
            || parameter.choices.len() > QUICK_COMMAND_PARAMETER_CHOICE_LIMIT
            || parameter
                .choices
                .iter()
                .any(|choice| choice.len() > QUICK_COMMAND_PARAMETER_DEFAULT_LIMIT_BYTES)
        {
            return false;
        }
        if matches!(
            parameter.kind,
            crate::PublicQuickCommandParameterKind::Secret
        ) && (parameter.default_value.is_some() || !parameter.choices.is_empty())
        {
            return false;
        }
        total_bytes = total_bytes
            .saturating_add(parameter.name.len())
            .saturating_add(parameter.label.len())
            .saturating_add(parameter.default_value.as_ref().map_or(0, String::len))
            .saturating_add(parameter.choices.iter().map(String::len).sum::<usize>());
    }
    total_bytes <= QUICK_COMMAND_ARGUMENT_TOTAL_LIMIT_BYTES
}

fn managed_addon_install_args_are_valid(args: &AddonsInstallArgs) -> bool {
    let expected_identity = args.expected_identity.trim();
    let checksum = args
        .checksum
        .strip_prefix("sha256:")
        .unwrap_or(&args.checksum);
    !expected_identity.is_empty()
        && expected_identity.len() <= ADDON_ID_LIMIT_BYTES
        && !expected_identity.chars().any(char::is_control)
        && checksum.len() == 64
        && checksum.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn forwards_open_args_are_valid(args: &ForwardsOpenArgs) -> bool {
    if !forward_text_is_valid(&args.bind_address, FORWARD_ENDPOINT_LIMIT_BYTES)
        || args
            .description
            .as_deref()
            .is_some_and(|description| !forward_description_is_valid(description))
    {
        return false;
    }
    match args.kind {
        ForwardKind::Local | ForwardKind::Remote => {
            args.target_host
                .as_deref()
                .is_some_and(|host| forward_text_is_valid(host, FORWARD_ENDPOINT_LIMIT_BYTES))
                && args.target_port.is_some_and(|port| port > 0)
        }
        ForwardKind::Dynamic => {
            args.target_host.as_deref().is_none_or(str::is_empty)
                && args.target_port.is_none_or(|port| port == 0)
        }
    }
}

fn forward_patch_is_valid(args: &ForwardsChangeArgs) -> bool {
    let patch = &args.patch;
    forward_text_is_valid(&args.expected_revision, FORWARD_REVISION_LIMIT_BYTES)
        && (patch.kind.is_some()
            || patch.bind_address.is_some()
            || patch.bind_port.is_some()
            || patch.target_host.is_some()
            || patch.target_port.is_some()
            || patch.description.is_some())
        && patch
            .bind_address
            .as_deref()
            .is_none_or(|address| forward_text_is_valid(address, FORWARD_ENDPOINT_LIMIT_BYTES))
        && patch
            .target_host
            .as_deref()
            .is_none_or(|host| forward_text_is_valid(host, FORWARD_ENDPOINT_LIMIT_BYTES))
        && patch
            .description
            .as_deref()
            .is_none_or(forward_description_is_valid)
}

fn forward_text_is_valid(value: &str, maximum_bytes: usize) -> bool {
    !value.trim().is_empty() && value.len() <= maximum_bytes && !value.chars().any(char::is_control)
}

fn forward_description_is_valid(value: &str) -> bool {
    value.len() <= FORWARD_DESCRIPTION_LIMIT_BYTES && !value.chars().any(char::is_control)
}

fn files_open_args_are_valid(args: &FilesOpenArgs) -> bool {
    args.root.as_deref().is_none_or(remote_path_is_valid)
}

fn files_list_args_are_valid(args: &FilesListArgs) -> bool {
    args.path.as_deref().is_none_or(remote_path_is_valid)
        && args
            .limit
            .is_none_or(|limit| limit > 0 && limit <= FILE_LIST_LIMIT_MAXIMUM)
        && args.pattern.as_deref().is_none_or(|pattern| {
            pattern.len() <= FORWARD_ENDPOINT_LIMIT_BYTES && !pattern.chars().any(char::is_control)
        })
}

fn files_read_args_are_valid(args: &FilesReadArgs) -> bool {
    remote_path_is_valid(&args.path)
        && args
            .maximum_bytes
            .is_none_or(|limit| limit > 0 && limit <= FILE_READ_LIMIT_MAXIMUM)
}

fn files_write_args_are_valid(args: &FilesWriteArgs) -> bool {
    remote_path_is_valid(&args.path)
        && optional_revision_is_valid(args.expected_revision.as_deref())
}

fn files_move_args_are_valid(args: &FilesMoveArgs) -> bool {
    remote_path_is_valid(&args.source_path)
        && remote_path_is_valid(&args.destination_path)
        && args.source_path != args.destination_path
        && optional_revision_is_valid(args.expected_revision.as_deref())
}

fn files_remove_args_are_valid(args: &FilesRemoveArgs) -> bool {
    remote_path_is_valid(&args.path)
        && optional_revision_is_valid(args.expected_revision.as_deref())
}

fn workspace_tree_args_are_valid(args: &WorkspaceTreeArgs) -> bool {
    args.path.as_deref().is_none_or(remote_path_is_valid)
        && args
            .limit
            .is_none_or(|limit| limit > 0 && limit <= FILE_LIST_LIMIT_MAXIMUM)
}

fn workspace_apply_edits_args_are_valid(args: &WorkspaceApplyEditsArgs) -> bool {
    !args.files.is_empty()
        && args.files.len() <= WORKSPACE_EDIT_FILE_LIMIT
        && args.files.iter().all(|file| {
            remote_path_is_valid(&file.path)
                && forward_text_is_valid(&file.expected_revision, FORWARD_REVISION_LIMIT_BYTES)
                && !file.edits.is_empty()
                && file.edits.len() <= WORKSPACE_EDIT_COUNT_LIMIT
                && file.edits.iter().all(|edit| {
                    edit.start_byte <= edit.end_byte
                        && edit.replacement.len() <= WORKSPACE_EDIT_REPLACEMENT_LIMIT_BYTES
                })
        })
}

fn workspace_search_args_are_valid(args: &WorkspaceSearchArgs) -> bool {
    !args.pattern.is_empty()
        && args.pattern.len() <= WORKSPACE_SEARCH_PATTERN_LIMIT_BYTES
        && !args.pattern.chars().any(char::is_control)
        && args.root.as_deref().is_none_or(remote_path_is_valid)
        && args
            .maximum_results
            .is_none_or(|limit| limit > 0 && limit <= WORKSPACE_SEARCH_RESULT_LIMIT)
}

fn optional_revision_is_valid(revision: Option<&str>) -> bool {
    revision.is_none_or(|revision| forward_text_is_valid(revision, FORWARD_REVISION_LIMIT_BYTES))
}

fn remote_path_is_valid(path: &str) -> bool {
    !path.trim().is_empty()
        && path.len() <= REMOTE_PATH_LIMIT_BYTES
        && !path.chars().any(char::is_control)
}

fn local_path_is_valid(path: &str) -> bool {
    !path.trim().is_empty()
        && path.len() <= REMOTE_PATH_LIMIT_BYTES
        && !path.chars().any(char::is_control)
        && std::path::Path::new(path).is_absolute()
}

fn validate_start_transfer_args(args: &StartTransferArgs) -> Result<(), &'static str> {
    if !remote_path_is_valid(args.remote_path()) {
        return Err("The remote transfer path exceeds the supported bounds");
    }
    if let StartTransferArgs::Upload {
        artifact_ref,
        local_path,
        ..
    } = args
        && artifact_ref.is_some() == local_path.is_some()
    {
        return Err("Provide exactly one of artifact_ref or local_path for upload");
    }
    if let Some(local_path) = args.local_path()
        && !local_path_is_valid(local_path)
    {
        return Err("The local transfer path must be a valid absolute path");
    }
    Ok(())
}

fn envelope_result(envelope: ToolEnvelope) -> CallToolResult {
    match envelope.outcome {
        ToolOutcome::Failed => {
            let mut result = json!({ "outcome": envelope.outcome, "error": envelope.error });
            if let Some(data) = envelope.data {
                result["data"] = data;
            }
            CallToolResult::structured_error(result)
        }
        ToolOutcome::Accepted => CallToolResult::structured(
            envelope
                .data
                .unwrap_or_else(|| json!({ "outcome": "accepted" })),
        ),
        ToolOutcome::Completed => {
            let mut result = CallToolResult::structured(json!({
            "outcome": envelope.outcome,
            "data": envelope.data,
            }));
            if let Some(image) = envelope.inline_png {
                result.content.push(rmcp::model::ContentBlock::image(
                    base64::engine::general_purpose::STANDARD.encode(&*image.0),
                    "image/png",
                ));
            }
            result
        }
    }
}

fn tool_error(code: &'static str, message: impl Into<String>) -> CallToolResult {
    CallToolResult::structured_error(json!({
        "error_code": code,
        "message": message.into(),
    }))
}

fn tools_call_dispatch_error(params: Option<&Value>) -> McpError {
    fn value_type(value: Option<&Value>) -> &'static str {
        match value {
            None => "missing",
            Some(Value::Null) => "null",
            Some(Value::Bool(_)) => "boolean",
            Some(Value::Number(_)) => "number",
            Some(Value::String(_)) => "string",
            Some(Value::Array(_)) => "array",
            Some(Value::Object(_)) => "object",
        }
    }

    let invalid_field = |field, expected, actual| {
        McpError::invalid_params(
            "Invalid tools/call parameters",
            Some(json!({
                "stage": "tools_call_dispatch",
                "reason": "parameter_type_mismatch",
                "field": field,
                "expected": expected,
                "actual": actual,
            })),
        )
    };
    let Some(Value::Object(params)) = params else {
        return invalid_field("params", "object", value_type(params));
    };

    // Inspect only the SDK's fixed parameter names and JSON types. Tool arguments, arbitrary
    // keys, and serde error messages can contain credentials and must not enter diagnostics.
    // CustomRequest has already extracted and decoded _meta into its extensions.
    for (name, expected, optional) in [
        ("name", "string", false),
        ("arguments", "object", true),
        ("inputResponses", "object", true),
        ("requestState", "string", true),
    ] {
        let actual = value_type(params.get(name));
        if actual != expected && !(optional && matches!(actual, "missing" | "null")) {
            return invalid_field(&format!("params.{name}"), expected, actual);
        }
    }

    McpError::internal_error(
        "tools/call reached the unknown-method handler without a parameter type mismatch",
        Some(json!({
            "stage": "tools_call_dispatch",
            "reason": "unexpected_custom_request",
        })),
    )
}

fn unauthorized_error() -> McpError {
    McpError::invalid_request("Unauthorized MCP client", None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DomainMessage;

    #[test]
    fn unclassified_tool_call_with_valid_field_types_reports_dispatch_failure() {
        let params = json!({
            "name": "secret-tool-name",
            "arguments": {"password": "secret-argument"},
            "inputResponses": null,
            "requestState": "secret-request-state",
        });
        let error = tools_call_dispatch_error(Some(&params));
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({
                "code": -32603,
                "message": "tools/call reached the unknown-method handler without a parameter type mismatch",
                "data": {"stage": "tools_call_dispatch", "reason": "unexpected_custom_request"},
            })
        );
    }

    struct AuditKeys;

    impl oxideterm_audit::AuditKeyProvider for AuditKeys {
        fn load(
            &self,
            _: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![8; 32]))
        }

        fn create(
            &self,
            id: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[tokio::test]
    async fn concurrent_clients_keep_their_own_audit_context_through_domain_queue() {
        let dir = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&dir.path().join("audit.db"), &AuditKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let audit_service = oxideterm_audit::AuditService::with_key_provider(
            dir.path().join("audit.db"),
            AuditKeys,
        )
        .unwrap();
        let clients = Arc::new(ClientRegistry::default());
        let client_a = clients
            .register(
                "a",
                ClientApprovalMode::Unattended,
                false,
                [ToolGroup::CloudSync],
            )
            .unwrap()
            .projection;
        let client_b = clients
            .register(
                "b",
                ClientApprovalMode::Unattended,
                false,
                [ToolGroup::CloudSync],
            )
            .unwrap()
            .projection;
        let (broker, mut receiver) = DomainBroker::channel(2);
        let service = PublicMcpService::new(Arc::new(PublicMcpState {
            clients,
            approvals: Arc::default(),
            audit: Arc::new(AuditStore::new(16)),
            artifacts: Arc::default(),
            broker,
        }));
        let context = oxideterm_audit::AuditContext::new(
            audit_service.client(),
            oxideterm_audit::AuditSource::Mcp,
        );
        let service_a = service.clone();
        let service_b = service.clone();
        let client_a_for_task = client_a.clone();
        let client_b_for_task = client_b.clone();
        let context_a = context.clone();
        let first = tokio::spawn(async move {
            context_a
                .scope(async move {
                    service_a
                        .execute_call(
                            &client_a_for_task,
                            PublicToolCall::SyncStatus(SyncStatusArgs {}),
                        )
                        .await
                })
                .await
        });
        let second = tokio::spawn(async move {
            context
                .scope(async move {
                    service_b
                        .execute_call(
                            &client_b_for_task,
                            PublicToolCall::SyncStatus(SyncStatusArgs {}),
                        )
                        .await
                })
                .await
        });
        let mut seen = std::collections::HashMap::new();
        for _ in 0..2 {
            let Some(DomainMessage::Request(request)) = receiver.recv().await else {
                panic!("domain request missing");
            };
            let audit = request.audit_context.as_ref().expect("MCP request context");
            seen.insert(
                request.client_ref.to_string(),
                (
                    audit.agent_id.as_ref().map(|id| id.to_string()),
                    audit.parent_id.clone(),
                ),
            );
            request.finish(ToolEnvelope::completed(json!({"ready": true})).unwrap());
        }
        first.await.unwrap();
        second.await.unwrap();
        for client in [&client_a, &client_b] {
            let (agent, parent) = seen.get(&client.client_ref.to_string()).unwrap();
            assert_eq!(agent.as_deref(), Some(client.client_ref.as_str()));
            assert!(parent.as_deref().is_some_and(|id| !id.is_empty()));
        }
        assert_ne!(
            seen[&client_a.client_ref.to_string()].1,
            seen[&client_b.client_ref.to_string()].1
        );
    }

    #[test]
    fn public_tool_input_schemas_have_object_roots() {
        // MCP tool arguments must expose an object at the schema root, including tagged enums.
        for definition in tool_definitions() {
            assert_eq!(
                definition
                    .tool
                    .input_schema
                    .get("type")
                    .and_then(Value::as_str),
                Some("object"),
                "tool {} must expose an object input schema",
                definition.tool.name
            );
        }

        let connect = schema_object::<ConnectNodeArgs>();
        assert_eq!(connect["properties"]["background"]["type"], "boolean");
        assert_eq!(connect["required"], json!(["connection_ref"]));
        let legacy: ConnectNodeArgs = serde_json::from_value(json!({
            "connection_ref": crate::ConnectionRef::new()
        }))
        .unwrap();
        assert!(!legacy.background);

        for schema in [
            schema_object::<RecordingsControlArgs>(),
            schema_object::<StartTransferArgs>(),
        ] {
            assert!(
                schema
                    .get("oneOf")
                    .and_then(Value::as_array)
                    .is_some_and(|variants| !variants.is_empty()),
                "tagged enum alternatives must be preserved"
            );
        }
    }

    #[test]
    fn quick_command_run_preserves_redacted_values_and_rejects_oversized_input() {
        for (name, values, expected) in [
            (
                "secret value",
                json!({ "token": "sensitive-token" }),
                Some("sensitive-token"),
            ),
            (
                "oversized value",
                json!({ "value": "x".repeat(QUICK_COMMAND_ARGUMENT_VALUE_LIMIT_BYTES + 1) }),
                None,
            ),
        ] {
            let arguments = json!({
                "quickcommand_ref": crate::QuickCommandRef::new(),
                "node_ref": NodeRef::new(),
                "expected_revision": 7,
                "arguments": values,
            })
            .as_object()
            .cloned()
            .unwrap();

            let parsed = parse_quick_commands_run(arguments);
            if let Some(secret_value) = expected {
                let parsed = parsed.unwrap();
                assert_eq!(parsed.arguments["token"].as_str(), secret_value, "{name}");
                assert!(!format!("{parsed:?}").contains(secret_value), "{name}");
            } else {
                assert!(parsed.is_err(), "{name}");
            }
        }
    }

    #[test]
    fn quick_command_save_preserves_advanced_fields_and_rejects_secret_defaults() {
        let secret_default = "sensitive-default";
        let mut arguments = json!({
            "name": "Deploy",
            "command": "deploy {{param.service}}",
            "category": "custom",
            "expected_revision": 7,
            "host_patterns": ["*.prod", "bastion.*"],
            "protocols": ["ssh", "mosh", "et"],
            "confirmation": "always",
            "parameters": [{
                "name": "service",
                "label": "Service",
                "kind": "choice",
                "default_value": secret_default,
                "choices": [secret_default, "worker"],
                "required": true
            }]
        })
        .as_object()
        .cloned()
        .unwrap();

        let parsed = parse_quick_commands_save(arguments.clone()).unwrap();

        assert_eq!(
            parsed.host_patterns.as_deref(),
            Some(["*.prod".to_string(), "bastion.*".to_string()].as_slice())
        );
        assert!(matches!(
            parsed.protocols.as_deref(),
            Some([
                crate::PublicQuickCommandTargetProtocol::Ssh,
                crate::PublicQuickCommandTargetProtocol::Mosh,
                crate::PublicQuickCommandTargetProtocol::Et,
            ])
        ));
        let parameters = parsed.parameters.as_deref().unwrap();
        assert_eq!(parameters.len(), 1);
        assert_eq!(parameters[0].name, "service");
        assert_eq!(parameters[0].default_value.as_deref(), Some(secret_default));
        assert_eq!(parameters[0].choices, [secret_default, "worker"]);
        assert!(!format!("{parsed:?}").contains(secret_default));

        let parameter = &mut arguments.get_mut("parameters").unwrap()[0];
        parameter["kind"] = json!("secret");
        parameter["choices"] = json!([]);

        assert!(parse_quick_commands_save(arguments).is_err());
    }

    #[tokio::test]
    async fn standard_quick_command_run_reaches_domain_preparation_before_approval() {
        let clients = Arc::new(ClientRegistry::default());
        let mut tool_groups = ToolGroup::selectable()
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        tool_groups.insert(ToolGroup::Basic);
        let registered = clients
            .register(
                "test client".to_string(),
                ClientApprovalMode::Standard,
                false,
                tool_groups,
            )
            .unwrap();
        let client = clients.get(&registered.projection.client_ref).unwrap();
        let (broker, mut receiver) = DomainBroker::channel(4);
        let state = Arc::new(PublicMcpState {
            clients,
            approvals: Arc::default(),
            audit: Arc::new(AuditStore::new(16)),
            artifacts: Arc::default(),
            broker,
        });
        let service = PublicMcpService::new(state.clone());
        let call = PublicToolCall::QuickCommandsRun(QuickCommandsRunArgs {
            quickcommand_ref: crate::QuickCommandRef::new(),
            node_ref: NodeRef::new(),
            expected_revision: 1,
            arguments: BTreeMap::new(),
        });

        let execution = tokio::spawn(async move { service.execute_call(&client, call).await });
        let Some(DomainMessage::Request(request)) = receiver.recv().await else {
            panic!("Quick Command run must reach workspace preparation");
        };
        let PublicToolCall::QuickCommandsRun(args) = &request.call else {
            panic!("expected preparation");
        };
        assert!(state.approvals.list().is_empty());
        let mut prepared = ToolEnvelope::completed(()).unwrap();
        prepared.prepared_quick_command = Some((
            crate::PreparedQuickCommandRunArgs {
                quickcommand_ref: args.quickcommand_ref.clone(),
                node_ref: args.node_ref.clone(),
                command: Zeroizing::new("uptime".into()),
            },
            true,
        ));
        request.finish(prepared);
        assert!(matches!(
            receiver.recv().await,
            Some(DomainMessage::StateChanged)
        ));
        let review = state.approvals.list().pop().unwrap();
        assert_eq!(review.review.command(), Some("uptime"));
        state
            .approvals
            .set_status(&review.approval_ref, crate::ApprovalStatus::Approved)
            .unwrap();
        let request = loop {
            match receiver.recv().await.unwrap() {
                DomainMessage::Request(request) => break request,
                DomainMessage::StateChanged => continue,
            }
        };
        assert!(
            matches!(&request.call, PublicToolCall::PreparedQuickCommandRun(args) if args.command.as_str() == "uptime")
        );
        let command_ref = crate::CommandRef::new();
        request.finish(ToolEnvelope::completed(json!({"command_ref":command_ref})).unwrap());
        assert_eq!(
            execution.await.unwrap().structured_content.unwrap()["data"]["command_ref"],
            command_ref.as_str()
        );
    }

    #[tokio::test]
    async fn unattended_terminal_input_waits_for_app_approval_only_on_a_borrowed_terminal() {
        const INPUT: &str = "fixture-sensitive-input";
        let clients = Arc::new(ClientRegistry::default());
        let client = clients
            .register(
                "terminal client",
                ClientApprovalMode::Unattended,
                true,
                [ToolGroup::TerminalInput, ToolGroup::TerminalObserve],
            )
            .unwrap()
            .projection;
        let (broker, mut receiver) = DomainBroker::channel(4);
        let state = Arc::new(PublicMcpState {
            clients,
            approvals: Arc::default(),
            audit: Arc::new(AuditStore::new(16)),
            artifacts: Arc::default(),
            broker,
        });
        let service = PublicMcpService::new(state.clone());
        for (borrowed, replace_backend) in [(false, false), (true, false), (true, true)] {
            let terminal = TerminalRef::new();
            let stamp = borrowed.then(crate::TerminalInputState::new);
            let args = parse_terminal_submit(
                json!({"terminal_ref": terminal, "text": INPUT, "append_enter": false, "input_state": stamp})
                    .as_object().unwrap().clone(),
            ).unwrap();
            let execution = tokio::spawn({
                let service = service.clone();
                let client = client.clone();
                async move {
                    service
                        .execute_call(&client, PublicToolCall::SubmitTerminal(args))
                        .await
                }
            });
            let Some(DomainMessage::Request(check)) = receiver.recv().await else {
                panic!("terminal input must resolve its target before delivery");
            };
            assert!(matches!(
                &check.call,
                PublicToolCall::CheckTerminalInput { terminal_ref, input_state, control: None }
                    if terminal_ref == &terminal && input_state == &stamp
            ));
            let mut checked = ToolEnvelope::completed(borrowed).unwrap();
            let backend = tokio_util::sync::CancellationToken::new();
            checked.terminal_backend = Some(backend.clone());
            check.finish(checked);
            if borrowed {
                assert!(matches!(
                    receiver.recv().await,
                    Some(DomainMessage::StateChanged)
                ));
                let approval = state.approvals.list().pop().unwrap();
                assert_eq!(approval.status, crate::ApprovalStatus::Pending);
                assert_eq!(approval.tool_name, "terminals_submit");
                assert!(approval.target.contains(terminal.as_str()));
                assert!(!approval.target.contains(INPUT));
                assert!(approval.review.command().is_none());
                let input = approval
                    .review
                    .terminal_input()
                    .expect("local terminal review");
                assert_eq!(approval.review_target(), terminal.as_str());
                assert_eq!(input.preview.as_str(), r#""fixture-sensitive-input""#);
                assert!(input.is_text && !input.append_enter);
                assert!(!format!("{approval:?}").contains(INPUT));
                assert!(!serde_json::to_string(&approval).unwrap().contains(INPUT));
                if replace_backend {
                    backend.cancel();
                    assert_eq!(execution.await.unwrap().is_error, Some(true));
                    assert!(state.approvals.list().is_empty());
                    assert!(matches!(
                        receiver.recv().await,
                        Some(DomainMessage::StateChanged)
                    ));
                    continue;
                }
                tokio::select! {
                    biased;
                    _ = receiver.recv() => panic!("input reached the workspace before approval"),
                    () = std::future::ready(()) => {},
                }
                state
                    .approvals
                    .set_status(&approval.approval_ref, crate::ApprovalStatus::Approved)
                    .unwrap();
            }
            let request = loop {
                match receiver.recv().await.unwrap() {
                    DomainMessage::Request(request) => break request,
                    DomainMessage::StateChanged if borrowed => continue,
                    DomainMessage::StateChanged => {
                        panic!("client-owned input unexpectedly requested approval")
                    }
                }
            };
            assert_eq!(request.was_approved_in_app(), borrowed);
            let PublicToolCall::SubmitTerminal(args) = &request.call else {
                panic!("expected terminal input");
            };
            assert_eq!(args.terminal_ref, terminal);
            assert_eq!(args.input_state, stamp);
            assert_eq!(args.input.as_slice(), INPUT.as_bytes());
            assert!(args.is_text && !args.append_enter);
            request.finish(ToolEnvelope::completed(json!({"accepted": true})).unwrap());
            assert_eq!(
                execution.await.unwrap().structured_content.unwrap()["data"]["accepted"],
                true
            );
            let records = state.audit.list();
            let completed = records.last().unwrap();
            assert_eq!(completed.tool_name, "terminals_submit");
            assert!(matches!(
                (borrowed, completed.authorization),
                (true, AuditAuthorization::AppApproval) | (false, AuditAuthorization::Unattended)
            ));
            assert!(!serde_json::to_string(&records).unwrap().contains(INPUT));
        }
    }

    #[test]
    fn transfers_start_validates_local_path_and_approval_rules() {
        let session = crate::FileSessionRef::new();
        let artifact = crate::ArtifactRef::new();
        let abs_local = std::env::temp_dir().join("oxideterm-mcp-transfer-test.bin");
        let abs_local_str = abs_local.to_string_lossy().into_owned();

        // Upload must provide exactly one of artifact_ref or local_path.
        let both = StartTransferArgs::Upload {
            file_session_ref: session.clone(),
            remote_path: "/srv/app.bin".into(),
            artifact_ref: Some(artifact.clone()),
            local_path: Some(abs_local_str.clone()),
            overwrite: false,
            resume: false,
        };
        assert!(validate_start_transfer_args(&both).is_err());

        let neither = StartTransferArgs::Upload {
            file_session_ref: session.clone(),
            remote_path: "/srv/app.bin".into(),
            artifact_ref: None,
            local_path: None,
            overwrite: false,
            resume: false,
        };
        assert!(validate_start_transfer_args(&neither).is_err());

        // Relative local paths must be rejected for both directions.
        let rel_upload = StartTransferArgs::Upload {
            file_session_ref: session.clone(),
            remote_path: "/srv/app.bin".into(),
            artifact_ref: None,
            local_path: Some("relative/app.bin".into()),
            overwrite: false,
            resume: false,
        };
        assert!(validate_start_transfer_args(&rel_upload).is_err());

        let rel_download = StartTransferArgs::Download {
            file_session_ref: session.clone(),
            remote_path: "/srv/app.bin".into(),
            local_path: Some("relative/out.bin".into()),
            overwrite: false,
            resume: false,
        };
        assert!(validate_start_transfer_args(&rel_download).is_err());

        // Valid local-path upload & download both require approval and show local+remote paths.
        let local_upload = StartTransferArgs::Upload {
            file_session_ref: session.clone(),
            remote_path: "/srv/release".into(),
            artifact_ref: None,
            local_path: Some(abs_local_str.clone()),
            overwrite: true,
            resume: false,
        };
        assert!(validate_start_transfer_args(&local_upload).is_ok());
        let upload_call = PublicToolCall::TransferStart(local_upload);
        assert!(upload_call.requires_approval());
        assert!(upload_call.target_summary().contains(&abs_local_str));
        assert!(upload_call.target_summary().contains("/srv/release"));

        let local_download = StartTransferArgs::Download {
            file_session_ref: session.clone(),
            remote_path: "/srv/release".into(),
            local_path: Some(abs_local_str.clone()),
            overwrite: false,
            resume: false,
        };
        assert!(validate_start_transfer_args(&local_download).is_ok());
        let download_call = PublicToolCall::TransferStart(local_download);
        assert!(download_call.requires_approval());
        assert!(download_call.target_summary().contains(&abs_local_str));
        assert!(download_call.target_summary().contains("/srv/release"));

        // Artifact-backed download stays read-only without approval.
        let artifact_download = StartTransferArgs::Download {
            file_session_ref: session,
            remote_path: "/srv/release".into(),
            local_path: None,
            overwrite: false,
            resume: false,
        };
        assert!(validate_start_transfer_args(&artifact_download).is_ok());
        assert!(!PublicToolCall::TransferStart(artifact_download).requires_approval());
    }
}
