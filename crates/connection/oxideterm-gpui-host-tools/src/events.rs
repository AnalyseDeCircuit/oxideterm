use super::*;
use gpui::EventEmitter;
use std::sync::{Arc, Mutex};

/// Typed requests that cross from HostToolsEntity into workspace runtime services.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostToolsEvent {
    ShowNotice(HostToolsNotice),
    ToolSelected,
}

/// Moves a Host Tools request across GPUI's cloneable action boundary exactly once.
#[derive(gpui::Action)]
#[action(no_json, no_register)]
pub struct HostToolsWindowRequest {
    intent: Arc<Mutex<Option<HostToolsWindowIntent>>>,
}

impl HostToolsWindowRequest {
    pub fn new(intent: HostToolsWindowIntent) -> Self {
        Self {
            intent: Arc::new(Mutex::new(Some(intent))),
        }
    }

    pub fn take(&self) -> Option<HostToolsWindowIntent> {
        self.intent.lock().ok()?.take()
    }
}

impl Clone for HostToolsWindowRequest {
    fn clone(&self) -> Self {
        Self {
            intent: Arc::clone(&self.intent),
        }
    }
}

impl PartialEq for HostToolsWindowRequest {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.intent, &other.intent)
    }
}

/// Carries terminal data without exposing it through cloning or debug formatting.
pub enum HostToolsWindowIntent {
    OpenLocalMultiplexer {
        command: String,
        title: String,
        opened_notice: String,
        missing_notice: String,
    },
    OpenExistingNodeTerminal {
        connection_id: String,
        command: String,
        title: String,
        opened_notice: String,
        missing_notice: String,
    },
    BeginPlainTextImeSelection {
        input: HostToolsTextInput,
        event: MouseDownEvent,
    },
    BeginRedisPasswordSelection(MouseDownEvent),
    /// Gives the workspace focus to a secret-capable tmux input without moving its value.
    PrepareTmuxInputDialog,
    /// Resets the shared confirmation focus before showing an Entity-owned tmux action.
    PrepareTmuxConfirm,
    /// Gives the workspace focus to a secret-capable multiplexer input without
    /// moving its value.
    PrepareMuxInputDialog,
    /// Resets the shared confirmation focus before showing an Entity-owned
    /// multiplexer action, so a stale keyboard focus cannot confirm it.
    PrepareMuxConfirm,
    /// A delayed menu action must never be applied to a different connection or owner.
    UpdatePreference {
        connection_id: String,
        config_id: Option<String>,
        tool: ContextSidebarTool,
        change: oxideterm_settings::HostToolChange,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HostToolRefreshState {
    pub busy: bool,
    pub failures: u32,
    pub retry_after_secs: u64,
    pub stopped: bool,
    pub partial_stop: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScheduleActionNoticeKind {
    RunNow,
    Enable,
    Disable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostToolsNotice {
    ActionOutcomeUnknown,
    RedisKeyCopied {
        key: String,
    },
    RedisValueCopied {
        key: String,
    },
    RedisValueCopyFailed {
        key: String,
    },
    RedisKeyDeleted {
        key: String,
    },
    RedisKeyRenamed {
        key: String,
    },
    RedisValueSet {
        key: String,
    },
    RedisTtlUpdated {
        key: String,
    },
    RedisKeyCreated {
        key: String,
    },
    RedisKeyActionFailed {
        message: String,
    },
    /// A subtree delete was refused because the loaded key list is not the
    /// complete set under that prefix.
    RedisPrefixDeleteIncomplete,
    /// A collection read hit its row cap, so a wholesale rewrite would drop the
    /// entries the panel never saw.
    RedisValueEditCapped,
    /// The read could not represent every byte exactly (empty members, embedded
    /// separators, non-UTF-8), so a rewrite could not preserve the value.
    RedisValueEditUnsupported,
    ProcessActionAlreadyRunning,
    ProcessInvalidNice,
    ProcessConnectionMissing,
    ProcessPartialSupport {
        os_type: String,
    },
    ProcessActionFailed,
    ProcessActionFinished {
        pid: String,
        succeeded: bool,
    },
    DockerActionAlreadyRunning,
    DockerConnectionMissing,
    DockerActionFailed,
    DockerActionFinished {
        container_name: String,
        succeeded: bool,
    },
    ContainerCopied {
        label: String,
    },
    ContainerActionFinished {
        description: String,
        succeeded: bool,
    },
    ContainerActionAlreadyRunning,
    ContainerConnectionMissing,
    ContainerActionFailed,
    ContainerCaptureFailed,
    ServiceActionAlreadyRunning,
    ServiceLogsAlreadyRunning,
    ServiceConnectionMissing,
    ServicePartialSupport {
        os_type: String,
    },
    ServiceActionFailed,
    ServiceLogsFailed,
    ServiceActionFinished {
        description: String,
        succeeded: bool,
    },
    TmuxSnapshotAlreadyRunning,
    TmuxConnectionMissing,
    TmuxSnapshotLoaded {
        count: usize,
    },
    TmuxUnavailable,
    TmuxSnapshotFailed,
    TmuxActionAlreadyRunning,
    TmuxInputRequired,
    TmuxActionFailed,
    TmuxActionFinished {
        target_label: String,
        succeeded: bool,
    },
    MuxSnapshotAlreadyRunning,
    MuxConnectionMissing,
    MuxActionAlreadyRunning,
    MuxActionFailed,
    MuxActionSucceeded {
        target_label: String,
    },
    MuxReadAlreadyRunning,
    MuxReadFailed,
    LogSnapshotAlreadyRunning,
    LogConnectionMissing,
    LogPartialSupport {
        os_type: String,
    },
    LogSnapshotLoaded {
        count: usize,
    },
    LogUnavailable,
    LogSnapshotFailed,
    PortSnapshotAlreadyRunning,
    PortConnectionMissing,
    PortPartialSupport {
        os_type: String,
    },
    PortSnapshotLoaded {
        count: usize,
    },
    PortUnavailable,
    PortSnapshotFailed,
    /// Reports the force-stop command the user copied for one port owner.
    PortKillCommandCopied {
        command: String,
    },
    /// Reports the endpoint that the user explicitly copied from the port table.
    PortEndpointCopied {
        endpoint: String,
    },
    FilesystemSnapshotAlreadyRunning,
    FilesystemConnectionMissing,
    FilesystemPartialSupport {
        os_type: String,
    },
    FilesystemSnapshotLoaded {
        count: usize,
    },
    FilesystemUnavailable,
    FilesystemSnapshotFailed,
    /// Reports the path that the user explicitly copied from the filesystem table.
    FilesystemPathCopied {
        path: String,
    },
    PackageSnapshotAlreadyRunning,
    PackageConnectionMissing,
    PackageSnapshotLoaded {
        count: usize,
    },
    PackageUnavailable,
    PackageSnapshotFailed,
    /// Reports the package manager whose inspect command is not supported.
    PackageInspectUnsupported {
        manager: String,
    },
    /// Reports the package name that the user explicitly copied from the package table.
    PackageNameCopied {
        package_name: String,
    },
    /// Reports the package identifier that the user explicitly copied.
    PackageIdCopied {
        package_id: String,
    },
    /// Reports the package manager whose upgrade command is not available.
    PackageUninstallUnsupported {
        manager: String,
    },
    PackageUpgradeUnsupported {
        manager: String,
    },
    ScheduleSnapshotAlreadyRunning,
    ScheduleConnectionMissing,
    SchedulePartialSupport {
        os_type: String,
    },
    ScheduleSnapshotLoaded {
        count: usize,
    },
    ScheduleUnavailable,
    ScheduleSnapshotFailed,
    ScheduleLogsAlreadyRunning,
    ScheduleLogsFailed,
    ScheduleActionAlreadyRunning,
    ScheduleActionFailed,
    ScheduleActionFinished {
        kind: ScheduleActionNoticeKind,
        task_name: String,
        succeeded: bool,
    },
}

impl EventEmitter<HostToolsEvent> for HostToolsEntity {}

impl HostToolsEntity {
    // Call only after matching the submitted action and releasing its slot.
    // A lost response cannot tell us whether the remote command took effect.
    pub(crate) fn confirmed_action_outcome<T>(
        result: Result<T, ()>,
        cx: &mut Context<Self>,
    ) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(()) => {
                cx.emit(HostToolsEvent::ShowNotice(
                    HostToolsNotice::ActionOutcomeUnknown,
                ));
                cx.notify();
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal_request(command: &str) -> HostToolsWindowRequest {
        HostToolsWindowRequest::new(HostToolsWindowIntent::OpenExistingNodeTerminal {
            connection_id: "connection-1".to_string(),
            command: command.to_string(),
            title: "Service logs".to_string(),
            opened_notice: "Opened".to_string(),
            missing_notice: "Missing".to_string(),
        })
    }

    #[test]
    fn window_request_clones_share_one_consumable_intent() {
        let request = terminal_request("journalctl --follow");
        let cloned = request.clone();
        let independent = terminal_request("journalctl --follow");

        assert!(request == cloned);
        assert!(request != independent);
        match cloned.take() {
            Some(HostToolsWindowIntent::OpenExistingNodeTerminal { command, .. }) => {
                assert_eq!(command, "journalctl --follow");
            }
            Some(_) => panic!("cloned request retained the wrong intent kind"),
            None => panic!("cloned request should retain the shared intent"),
        }
        assert!(request.take().is_none());
        assert!(
            matches!(independent.take(), Some(HostToolsWindowIntent::OpenExistingNodeTerminal { command, .. }) if command == "journalctl --follow")
        );
    }
}
