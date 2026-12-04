use std::{collections::HashMap, sync::OnceLock};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiPolicyDecisionKind {
    Allow,
    RequireApproval,
    Deny,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiActionRisk {
    Read,
    Write,
    Execute,
    Interactive,
    Destructive,
    Credential,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum AiPolicySafetyMode {
    #[default]
    Default,
    ReadOnly,
    Auto,
    Bypass,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPolicyDecision {
    pub decision: AiPolicyDecisionKind,
    pub risk: AiActionRisk,
    pub reason_code: String,
    pub reason_text_key: String,
    pub matched_policy_key: String,
    pub approval_mode: AiPolicySafetyMode,
    #[serde(default)]
    pub profile_id: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AiToolUsePolicy {
    pub enabled: bool,
    pub auto_approve_tools: HashMap<String, bool>,
    pub disabled_tools: Vec<String>,
    pub max_rounds: Option<i64>,
    pub max_calls_per_round: Option<i64>,
}

pub const ORCHESTRATOR_TOOL_NAMES: &[&str] = &[
    "search_web",
    "read_web_page",
    "list_targets",
    "select_target",
    "connect_target",
    "run_command",
    "observe_terminal",
    "send_terminal_input",
    "wait_terminal_output",
    "get_terminal_command_status",
    "read_resource",
    "write_resource",
    "transfer_resource",
    "open_app_surface",
    "get_state",
    "remember_preference",
    "recall_preferences",
    "load_skill",
    "read_skill_resource",
    "create_background_task",
    "list_background_tasks",
    "get_background_task",
    "cancel_background_task",
    "inspect_host_tools",
    "control_host_tool",
    "list_forwards",
    "manage_forward",
    "list_plugins",
    "manage_plugin",
    "list_transport_profiles",
    "open_transport_profile",
    "get_transport_session_state",
    "manage_serial_session",
    "manage_telnet_session",
    "list_remote_desktop_sessions",
    "manage_remote_desktop_session",
    "get_cloud_sync_state",
    "configure_cloud_sync",
    "manage_cloud_sync",
    "list_credentials",
    "manage_credential",
    "list_memory_entries",
    "manage_memory_entry",
    "read_conversation_transcript",
    "read_other_conversation",
    "send_conversation_message",
];

pub fn resolve_ai_policy_decision(
    tool_name: &str,
    args: Option<&Value>,
    tool_use: &AiToolUsePolicy,
    safety_mode: AiPolicySafetyMode,
    profile_id: Option<&str>,
) -> AiPolicyDecision {
    let risk = if is_orchestrator_tool_name(tool_name) {
        orchestrator_risk_for_tool(tool_name, args)
    } else {
        // Tauri's core orchestrator policy treats every non-orchestrator tool
        // name as write-risk, even when another subsystem knows about it.
        AiActionRisk::Write
    };
    let matched_policy_key = if is_orchestrator_tool_name(tool_name) {
        orchestrator_approval_key_for_tool(tool_name, args)
    } else {
        tool_name.to_string()
    };

    let disabled = tool_use
        .disabled_tools
        .iter()
        .any(|tool| tool == tool_name || tool == &matched_policy_key);
    if disabled {
        return policy_decision(
            AiPolicyDecisionKind::Deny,
            risk,
            "tool_disabled",
            "ai.tool_use.policy_reason_tool_disabled",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if tool_name == "read_other_conversation" {
        // A read can cross the chat's privacy boundary without mutating either chat.
        let (decision, code, key) = if safety_mode == AiPolicySafetyMode::Bypass {
            (
                AiPolicyDecisionKind::Allow,
                "bypass_allowed",
                "ai.tool_use.policy_reason_bypass",
            )
        } else if tool_use
            .auto_approve_tools
            .get(&matched_policy_key)
            .copied()
            == Some(true)
        {
            (
                AiPolicyDecisionKind::Allow,
                "auto_approved",
                "ai.tool_use.policy_reason_auto_approved",
            )
        } else {
            (
                AiPolicyDecisionKind::RequireApproval,
                "policy_requires_approval",
                "ai.tool_use.policy_reason_requires_approval",
            )
        };
        return policy_decision(
            decision,
            risk,
            code,
            key,
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if risk == AiActionRisk::Read {
        return policy_decision(
            AiPolicyDecisionKind::Allow,
            risk,
            "read_only_auto_allowed",
            "ai.tool_use.policy_reason_read_only",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if safety_mode == AiPolicySafetyMode::ReadOnly {
        // Read-only mode is a hard boundary: policy auto-approval and explicit
        // approval cannot promote a mutating action into an allowed action.
        return policy_decision(
            AiPolicyDecisionKind::Deny,
            risk,
            "read_only_mode_denied",
            "ai.tool_use.policy_reason_read_only_mode",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if risk == AiActionRisk::Credential {
        return policy_decision(
            AiPolicyDecisionKind::RequireApproval,
            risk,
            "credential_requires_user",
            "ai.tool_use.policy_reason_credential",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if safety_mode == AiPolicySafetyMode::Bypass {
        // Bypass mode skips per-action approval for every enabled non-credential
        // tool in the current conversation; disabled tools and credentials are
        // already intercepted above.
        let reason_code = if risk == AiActionRisk::Destructive {
            "bypass_destructive_allowed"
        } else {
            "bypass_allowed"
        };
        return policy_decision(
            AiPolicyDecisionKind::Allow,
            risk,
            reason_code,
            "ai.tool_use.policy_reason_bypass",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if risk == AiActionRisk::Destructive {
        return policy_decision(
            AiPolicyDecisionKind::RequireApproval,
            risk,
            "destructive_requires_approval",
            "ai.tool_use.policy_reason_destructive",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    if safety_mode == AiPolicySafetyMode::Auto
        && tool_name == "run_command"
        && risk == AiActionRisk::Execute
        && args
            .and_then(|value| value.get("command"))
            .and_then(Value::as_str)
            .is_some_and(crate::auto_policy::is_safe_read_only_shell_command)
    {
        // Fast-path unambiguously read-only shell commands locally in Auto mode
        // with zero extra model latency or tokens.
        return policy_decision(
            AiPolicyDecisionKind::Allow,
            risk,
            "auto_read_only_command_allowed",
            "ai.tool_use.policy_reason_auto_allowed",
            matched_policy_key,
            safety_mode,
            profile_id,
        );
    }

    policy_decision(
        AiPolicyDecisionKind::RequireApproval,
        risk,
        "policy_requires_approval",
        "ai.tool_use.policy_reason_requires_approval",
        matched_policy_key,
        safety_mode,
        profile_id,
    )
}

pub fn is_orchestrator_tool_name(name: &str) -> bool {
    ORCHESTRATOR_TOOL_NAMES.contains(&name)
}

pub fn orchestrator_risk_for_tool(name: &str, args: Option<&Value>) -> AiActionRisk {
    if name == "run_command" {
        return if has_denied_commands(name, args) {
            AiActionRisk::Destructive
        } else {
            AiActionRisk::Execute
        };
    }

    match name {
        "send_terminal_input" | "manage_serial_session" | "manage_telnet_session" => {
            AiActionRisk::Interactive
        }
        "read_conversation_transcript" | "read_other_conversation" => AiActionRisk::Read,
        "write_resource" | "transfer_resource" | "send_conversation_message" => AiActionRisk::Write,
        "connect_target"
        | "open_app_surface"
        | "open_transport_profile"
        | "manage_remote_desktop_session"
        | "configure_cloud_sync"
        | "remember_preference"
        | "manage_memory_entry"
        | "create_background_task"
        | "cancel_background_task" => AiActionRisk::Write,
        "control_host_tool" => {
            let action = args
                .and_then(|args| args.get("action"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if matches!(
                action,
                "signal" | "kill_session" | "kill_window" | "kill_pane"
            ) {
                AiActionRisk::Destructive
            } else {
                AiActionRisk::Execute
            }
        }
        "manage_forward" => {
            let action = args
                .and_then(|args| args.get("action"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if action == "delete" {
                AiActionRisk::Destructive
            } else {
                AiActionRisk::Write
            }
        }
        "manage_plugin" => {
            let action = args
                .and_then(|args| args.get("action"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if action == "uninstall" {
                AiActionRisk::Destructive
            } else {
                AiActionRisk::Write
            }
        }
        "manage_cloud_sync" | "manage_credential" => {
            let action = args
                .and_then(|args| args.get("action"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name == "manage_credential" && action == "delete" {
                AiActionRisk::Destructive
            } else {
                AiActionRisk::Write
            }
        }
        _ => AiActionRisk::Read,
    }
}

pub fn orchestrator_approval_key_for_tool(name: &str, args: Option<&Value>) -> String {
    if name == "write_resource" {
        let resource = args
            .and_then(|args| args.get("resource"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        return match resource {
            "settings" | "file" => format!("write_resource:{resource}"),
            "" => "write_resource:unsupported".to_string(),
            other => format!("write_resource:{other}"),
        };
    }

    if matches!(
        name,
        "control_host_tool"
            | "manage_forward"
            | "manage_plugin"
            | "manage_remote_desktop_session"
            | "manage_cloud_sync"
            | "manage_credential"
    ) {
        let action = args
            .and_then(|args| args.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("unsupported");
        return format!("{name}:{action}");
    }

    name.to_string()
}

pub fn has_denied_commands(tool_name: &str, args: Option<&Value>) -> bool {
    !denied_commands(tool_name, args).is_empty()
}

pub fn denied_commands(tool_name: &str, args: Option<&Value>) -> Vec<String> {
    let Some(args) = args else {
        return Vec::new();
    };
    if matches!(tool_name, "terminal_exec" | "local_exec" | "run_command")
        && let Some(command) = args.get("command").and_then(Value::as_str)
    {
        return is_command_denied(command)
            .then(|| command.to_string())
            .into_iter()
            .collect();
    }
    if tool_name == "batch_exec"
        && let Some(commands) = args.get("commands").and_then(Value::as_array)
    {
        return commands
            .iter()
            .filter_map(Value::as_str)
            .filter(|command| is_command_denied(command))
            .map(str::to_string)
            .collect();
    }
    Vec::new()
}

pub fn is_command_denied(command: &str) -> bool {
    command_deny_list()
        .iter()
        .any(|pattern| pattern.is_match(command))
}

fn policy_decision(
    decision: AiPolicyDecisionKind,
    risk: AiActionRisk,
    reason_code: &str,
    reason_text_key: &str,
    matched_policy_key: String,
    approval_mode: AiPolicySafetyMode,
    profile_id: Option<&str>,
) -> AiPolicyDecision {
    AiPolicyDecision {
        decision,
        risk,
        reason_code: reason_code.to_string(),
        reason_text_key: reason_text_key.to_string(),
        matched_policy_key,
        approval_mode,
        profile_id: profile_id.map(str::to_owned),
    }
}

fn command_deny_list() -> &'static [Regex] {
    static COMMAND_DENY_LIST: OnceLock<Vec<Regex>> = OnceLock::new();
    COMMAND_DENY_LIST
        .get_or_init(|| {
            // Source: Tauri `lib/ai/tools/toolDefinitions.ts` COMMAND_DENY_LIST.
            [
                r"\brm\s+.*\s+/(\s|$|\*)",
                r"\brm\s+(-[a-zA-Z]*)*\s*--no-preserve-root",
                r"\brm\s+-[^\n]*[rf][^\n]*\s+",
                r"\bmkfs\b",
                r"\bdd\s+if=",
                r"\bfdisk\b",
                r"\bchmod\s+777\s+/",
                r"\bchmod\s+-[^\n]*R[^\n]*\s+",
                r"\bchown\s+-R\s+.*\s+/",
                r"\bchown\s+-[^\n]*R[^\n]*\s+",
                r"\bgit\s+clean\s+-[^\n]*[fd][^\n]*[dx]?[^\n]*",
                r"\bsudo\b",
                r"\bdoas\b",
                r"\bpkexec\b",
                r"\brunuser\b",
                r"\brun0\b",
                r"\bsu\s+-?c\b",
                r"\bsu\s+-\s*$",
                r"\bsudo\s+-i\b",
                r"\bshutdown\b",
                r"\breboot\b",
                r"\bhalt\b",
                r"\bpoweroff\b",
                r"\bsystemctl\s+(disable|mask)\b",
                r"\bsystemctl\s+(?:restart|stop|kill|reload|try-restart|isolate)\b",
                r"\bservice\s+\S+\s+(?:restart|stop|reload)\b",
                r"\bdocker\s+(?:rm|rmi)\b",
                r"\bdocker\s+(?:container|image|volume|network)\s+rm\b",
                r"\bdocker\s+(?:system|container|image|volume|network)\s+prune\b",
                r"\bdocker\s+compose\s+down\b[^\n]*\s-v\b",
                r"\bkubectl\s+delete\b",
                r"\bkubectl\s+drain\b",
                r"\bkubectl\s+scale\b[^\n]*--replicas\s*=\s*0\b",
                r":\(\)\s*\{\s*:\s*\|\s*:\s*&\s*\}\s*;?\s*:",
                r"\biptables\s+-F\b",
                r"\b(?:curl|wget)\b[^\n]*\|\s*(?:sh|bash|zsh)\b",
                r"\b(?:curl|wget)\b[^\n]*-[oO]\s*[^\s]+.*;\s*(?:sh|bash|zsh)\b",
                r"\bbase64\b[^\n]*\|\s*(?:sh|bash|zsh)\b",
                r"\bprintf\b[^\n]*\|\s*(?:sh|bash|zsh)\b",
                r"\becho\b[^\n]*\|\s*(?:sh|bash|zsh)\b",
                r"\$\([^)]*\)\s*\|\s*(?:sh|bash|zsh)\b",
                r"`[^`]*`\s*\|\s*(?:sh|bash|zsh)\b",
                r">>?\s*~?/?\.ssh/authorized_keys",
                r">>?\s*~?/?\.ssh/config",
                r"\bcrontab\b",
                r"/etc/cron",
                r"\bunset\s+HISTFILE\b",
                r"\bhistory\s+-c\b",
                r"\bHISTSIZE=0\b",
                r"\bnc\s+.*-[elp]",
                r"(?i)\bsocat\b.*TCP-LISTEN",
                r"/dev/tcp/",
                r"\beval\b",
                r"(?:^|[;&|]\s*)exec\s",
                r"\bsource\s",
            ]
            .into_iter()
            .map(|pattern| Regex::new(pattern).expect("valid Tauri AI command deny pattern"))
            .collect()
        })
        .as_slice()
}
