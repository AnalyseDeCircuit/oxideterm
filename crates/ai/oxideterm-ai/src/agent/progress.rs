use crate::{AiExecutedToolResult, AiToolCall};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const MAX_PARALLEL_READS: usize = 4;

pub fn parallel_read_call(call: &AiToolCall) -> bool {
    super::ToolExecutionDescription::for_call(call).read_only
}

#[derive(Default)]
pub struct ProgressGuard {
    repeated: HashMap<[u8; 32], (u32, [u8; 32])>,
    stalled: bool,
}

impl ProgressGuard {
    pub fn reset(&mut self) {
        self.repeated.clear();
        self.stalled = false;
    }

    pub fn stalled(&self) -> bool {
        self.stalled
    }

    pub fn observe(&mut self, call: &AiToolCall, result: &AiExecutedToolResult) -> bool {
        self.observe_call(call, result, None, None)
    }

    pub(crate) fn observe_call(
        &mut self,
        call: &AiToolCall,
        result: &AiExecutedToolResult,
        description: Option<&super::ToolExecutionDescription>,
        arguments: Option<&serde_json::Value>,
    ) -> bool {
        let code = result
            .envelope
            .pointer("/error/code")
            .and_then(serde_json::Value::as_str);
        if code == Some("dependency_failed") || (call.name == "list_targets" && result.success) {
            return false;
        }
        let observation = &result.envelope["terminalObservation"];
        let polling = matches!(
            call.name.as_str(),
            "observe_terminal" | "wait_terminal_output" | "get_terminal_command_status"
        );
        let waiting = polling
            && (code == Some("terminal_wait_timeout")
                || result
                    .envelope
                    .pointer("/data/commands/0/status")
                    .and_then(serde_json::Value::as_str)
                    == Some("running")
                || (result.success
                    && observation["canRunCommand"] == false
                    && observation["conditionSatisfied"] != true
                    && observation["commandId"].is_string()));
        // Healthy polls without an outstanding command are not a failure. New
        // output or completion breaks a sequence of otherwise identical waits.
        if polling
            && (observation["outputChanged"] == true
                || observation["conditionSatisfied"] == true
                || (observation["canRunCommand"] == true && result.success))
        {
            self.reset();
            return false;
        }
        if polling && !waiting && result.success {
            return false;
        }
        // Hashes retain no command, credential, or file content.
        if result.success && call.name != "read_resource" && !waiting {
            if !description.map_or_else(|| parallel_read_call(call), |d| d.read_only) {
                self.reset();
            }
            return false;
        }
        let mut key = Sha256::new();
        key.update(call.name.as_bytes());
        let args = zeroize::Zeroizing::new(if let Some(value) = arguments.filter(|_| !waiting) {
            value.to_string()
        } else {
            arguments
                .cloned()
                .or_else(|| serde_json::from_str(&call.arguments).ok())
                .map(|mut value| {
                    if waiting && let Some(args) = value.as_object_mut() {
                        args.remove("timeout_secs");
                        args.remove("max_chars");
                    }
                    value.to_string()
                })
                .unwrap_or_else(|| call.arguments.clone())
        });
        key.update(args.as_bytes());
        let key = key.finalize().into();
        let mut evidence = Sha256::new();
        if waiting || code == Some("terminal_command_pending") {
            // Ignore changing deadlines, but keep different commands separate.
            for field in ["commandId", "state"] {
                if let Some(value) = observation[field].as_str() {
                    evidence.update(value.as_bytes());
                }
                evidence.update([0]);
            }
        }
        if result.success {
            evidence.update(result.output.as_bytes());
        } else if waiting {
            evidence.update(b"timeout");
        } else {
            let error = zeroize::Zeroizing::new(result.envelope["error"].to_string());
            evidence.update(error.as_bytes());
        }
        let result_key: [u8; 32] = evidence.finalize().into();
        if result.success
            && !waiting
            && self
                .repeated
                .get(&key)
                .is_none_or(|entry| entry.1 != result_key)
        {
            self.reset();
            self.repeated.insert(key, (1, result_key));
            return false;
        }
        let entry = self.repeated.entry(key).or_insert((0, result_key));
        if entry.1 != result_key {
            *entry = (0, result_key);
        }
        entry.0 += 1;
        self.stalled |= (!result.success || waiting) && entry.0 >= 5;
        entry.0 == 3
    }
}
