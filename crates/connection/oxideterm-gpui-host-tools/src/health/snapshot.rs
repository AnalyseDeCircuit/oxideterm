use super::*;
use gpui::StatefulInteractiveElement;
use oxideterm_connection_monitor::PackageQueryFailure;
use oxideterm_gpui_ui::button::{ButtonOptions, ButtonSize, ButtonVariant, button_with};
use zeroize::Zeroize;

// Each inventory keeps one view. The weak source cannot keep a replaced host
// snapshot alive; virtual rows capture the exact Arc their indices refer to.
#[derive(Default)]
pub(crate) struct InventoryView<S> {
    source: Option<std::sync::Weak<S>>,
    connection: String,
    query: zeroize::Zeroizing<String>,
    filter: u8,
    expanded: Option<usize>,
    keys: Vec<u64>,
    indices: Arc<Vec<usize>>,
}

impl<S> InventoryView<S> {
    pub(super) fn rows(
        &mut self,
        snapshot: Option<&Arc<S>>,
        (connection, query, filter): (&str, &str, u8),
        expanded: Option<usize>,
        select: impl FnOnce(&S) -> Vec<usize>,
        keys: impl FnOnce(&S) -> Vec<u64>,
        sync: impl FnOnce(&str, &[u64]),
    ) -> Arc<Vec<usize>> {
        let changed = match (&self.source, snapshot) {
            (Some(old), Some(new)) => old.as_ptr() != Arc::as_ptr(new),
            (None, None) => false,
            _ => true,
        };
        let filtered =
            self.connection != connection || self.query.as_str() != query || self.filter != filter;
        if !changed && !filtered && self.expanded == expanded {
            return self.indices.clone();
        }
        if changed {
            self.source = snapshot.map(Arc::downgrade);
            self.keys = snapshot.map(|s| keys(s)).unwrap_or_default();
        }
        if filtered {
            self.connection.clear();
            self.connection.push_str(connection);
            self.query.zeroize();
            self.query.push_str(query);
            self.filter = filter;
        }
        if changed || filtered {
            self.indices = Arc::new(snapshot.map(|s| select(s)).unwrap_or_default());
        }
        // Expansion changes row geometry, not the scroll identity. Reuse the
        // snapshot keys even for log rows whose message spans many kilobytes.
        self.expanded = expanded;
        let signatures: Vec<_> = self
            .indices
            .iter()
            .enumerate()
            .map(|(row, &i)| expandable_row_signature(self.keys[i], expanded == Some(row)))
            .collect();
        let identity = zeroize::Zeroizing::new(format!(
            "{}:{connection}:{filter}:{query}",
            connection.len()
        ));
        sync(&identity, &signatures);
        self.indices.clone()
    }
}

#[derive(Default)]
pub(crate) struct SnapshotDetails {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) ssh: oxideterm_ssh::SshSnapshotDiagnostics,
    issue: Option<SnapshotIssue>,
    expanded: bool,
}

enum SnapshotIssue {
    Exit(i32),
    Parse(&'static str),
    Package(PackageQueryFailure),
    Command {
        program: Option<&'static str>,
        reason: &'static str,
    },
}

impl SnapshotDetails {
    pub(crate) fn record_status(&mut self, status: Option<Option<i32>>) {
        self.issue = match status {
            Some(Some(code)) if code != 0 => Some(SnapshotIssue::Exit(code)),
            None => Some(SnapshotIssue::Command {
                program: None,
                reason: "profiler.probe.query_failed",
            }),
            _ => None,
        };
    }

    pub(crate) fn failed(&self) -> bool {
        self.issue.is_some()
    }

    pub(crate) fn unrecognized(&mut self) {
        self.issue
            .get_or_insert(SnapshotIssue::Parse("profiler.probe.unrecognized"));
    }

    pub(crate) fn output_limit(&mut self) {
        self.issue
            .get_or_insert(SnapshotIssue::Parse("profiler.probe.output_limit"));
    }

    pub(crate) fn verify_inventory(
        &mut self,
        result: &mut Result<HostCommandOutput, ()>,
        name: &str,
        error: &str,
    ) {
        self.record_status(result.as_ref().ok().map(|output| output.exit_code));
        let Ok(output) = result else {
            return;
        };
        if self.failed() {
            return;
        }
        let start = format!("==={name}===");
        let end = format!("==={name}_END===");
        let mut lines = output.stdout.lines();
        if lines.any(|line| line.trim() == start) {
            for line in lines {
                if line.trim() == end {
                    return;
                }
                if !error.is_empty()
                    && let Some(message) = line.strip_prefix(error)
                {
                    let issue = if name == "PACKAGES"
                        && let Some(failure) = PackageQueryFailure::from_marker(message)
                    {
                        SnapshotIssue::Package(failure)
                    } else {
                        Self::command_failure(message.to_owned(), "")
                    };
                    self.issue = Some(issue);
                    break;
                }
            }
        }
        self.issue
            .get_or_insert(SnapshotIssue::Parse(if output.truncated {
                "profiler.probe.output_limit"
            } else if output.stdout.trim().is_empty() {
                "profiler.probe.no_output"
            } else {
                "profiler.probe.unrecognized"
            }));
        zeroize_host_snapshot_output(output);
        *result = Err(());
    }

    // Inventory rows can contain command lines, usernames or credentials.
    // Keep only known tool names and failure categories, never their raw text.
    pub(super) fn parse<T>(
        &mut self,
        result: Result<HostCommandOutput, ()>,
        start: &str,
        end: &str,
        parse: impl FnOnce(&str) -> Result<T, String>,
    ) -> Option<T> {
        let mut output = result.ok()?;
        let mut snapshot = None;
        self.issue = if let Some(code) = output.exit_code.filter(|code| *code != 0) {
            Some(SnapshotIssue::Exit(code))
        } else if let Some((section, _)) = output
            .stdout
            .split_once(start)
            .and_then(|(_, rest)| rest.split_once(end))
        {
            match parse(&output.stdout) {
                Ok(value) => {
                    snapshot = Some(value);
                    None
                }
                Err(message) => Some(Self::command_failure(message, section)),
            }
        } else if output.truncated {
            Some(SnapshotIssue::Parse("profiler.probe.output_limit"))
        } else if output.stdout.trim().is_empty() {
            Some(SnapshotIssue::Parse("profiler.probe.no_output"))
        } else {
            Some(SnapshotIssue::Parse("profiler.probe.unrecognized"))
        };
        zeroize_host_snapshot_output(&mut output);
        snapshot
    }

    pub(super) fn record_warning(&mut self, message: String) {
        self.issue = Some(Self::command_failure(message, ""));
    }

    fn command_failure(mut message: String, section: &str) -> SnapshotIssue {
        let program = section.lines().find_map(|line| match line.trim_end() {
            "__OXIDE_PORT_CAPABILITY__\tfull\tlinux_ss" => Some("ss"),
            "__OXIDE_PORT_CAPABILITY__\tpartial\tlinux_netstat"
            | "__OXIDE_PORT_CAPABILITY__\tpartial\tbsd_netstat" => Some("netstat"),
            "__OXIDE_PORT_CAPABILITY__\tpartial\tbsd_sockstat" => Some("sockstat"),
            "__OXIDE_PORT_CAPABILITY__\tpartial\tlinux_lsof"
            | "__OXIDE_PORT_CAPABILITY__\tpartial\tmacos_lsof" => Some("lsof"),
            "__OXIDE_SCHEDULE_CAPABILITY__\tfull\tlinux_systemd" => Some("systemctl"),
            _ => None,
        });
        message.make_ascii_lowercase();
        let reason = if message.contains("permission denied")
            || message.contains("operation not permitted")
        {
            "profiler.probe.permission_denied"
        } else if [
            "invalid option",
            "unknown option",
            "unrecognized option",
            "illegal option",
        ]
        .iter()
        .any(|part| message.contains(*part))
        {
            "profiler.probe.unsupported_option"
        } else if message.contains("not been booted with systemd")
            || message.contains("failed to connect to bus")
        {
            "profiler.probe.systemd_unavailable"
        } else {
            "profiler.probe.query_failed"
        };
        message.zeroize();
        SnapshotIssue::Command { program, reason }
    }

    pub(super) fn replace(&mut self, mut next: Self, failed: bool) {
        if failed {
            next.expanded = self.expanded;
            *self = next;
        } else {
            *self = Self::default();
        }
    }

    fn reason(&self, i18n: &I18n, fallback: &str) -> String {
        #[cfg(not(target_family = "wasm"))]
        if self.ssh.input_unverified {
            return i18n.t("profiler.probe.input_unverified");
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(failure) = self
            .ssh
            .attempts
            .last()
            .map(|(_, probe)| probe.failure)
            .or(self.ssh.failure)
        {
            return super::monitor::probe_reason(i18n, failure);
        }
        match &self.issue {
            Some(SnapshotIssue::Parse(reason) | SnapshotIssue::Command { reason, .. }) => {
                i18n.t(reason)
            }
            Some(SnapshotIssue::Package(failure)) => i18n.t(failure.hint_key),
            Some(SnapshotIssue::Exit(code)) => i18n
                .t("profiler.probe.exit")
                .replace("{{code}}", &code.to_string()),
            None => fallback.to_owned(),
        }
    }

    pub(crate) fn description(&self, i18n: &I18n) -> String {
        let mut parts = Vec::new();
        #[cfg(not(target_family = "wasm"))]
        {
            use oxideterm_ssh::SshCommandChannel::*;
            let label = |kind| match kind {
                Exec => "profiler.probe.exec",
                Shell => "profiler.probe.shell",
                PtyShell => "profiler.probe.pty_shell",
            };
            if !self.ssh.attempts.is_empty() {
                return self
                    .ssh
                    .attempts
                    .iter()
                    .map(|(kind, attempt)| {
                        super::monitor::probe_description(i18n, label(*kind), attempt)
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
            }
            if let Some(channel) = self.ssh.channel {
                parts.push(i18n.t(label(channel)));
            }
            if self.ssh.input_unverified {
                parts.push(i18n.t("profiler.probe.input_unverified"));
                return parts.join(" · ");
            }
            if let Some(failure) = self.ssh.failure {
                parts.push(i18n.t(if self.ssh.channel.is_some() {
                    "profiler.probe.run_query"
                } else {
                    "profiler.probe.connect"
                }));
                parts.push(super::monitor::probe_reason(i18n, failure));
                return parts.join(" · ");
            }
        }
        match &self.issue {
            Some(SnapshotIssue::Parse(_)) => parts.push(i18n.t("profiler.probe.parse_result")),
            Some(SnapshotIssue::Package(failure)) => {
                parts.push(i18n.t("profiler.probe.run_query"));
                if let Some(code) = failure.exit_code {
                    parts.push(
                        i18n.t("profiler.probe.exit")
                            .replace("{{code}}", &code.to_string()),
                    );
                }
                return format!("{}\n{}", failure.command, parts.join(" · "));
            }
            Some(SnapshotIssue::Command { program, .. }) => {
                parts.push(i18n.t("profiler.probe.run_query"));
                if let Some(program) = program {
                    parts.push((*program).to_owned());
                }
            }
            Some(SnapshotIssue::Exit(_)) => parts.push(i18n.t("profiler.probe.run_query")),
            None => return i18n.t("profiler.probe.query_failed"),
        }
        parts.push(self.reason(i18n, ""));
        parts.join(" · ")
    }

    // Only conditions that change the user's next action belong above the disclosure.
    fn summary(&self, i18n: &I18n, message: String) -> String {
        #[cfg(not(target_family = "wasm"))]
        {
            use oxideterm_ssh::RemoteEnvFailure;
            if self.ssh.input_unverified {
                return i18n.t("sidebar.host_tools_polling.input_not_sent");
            }
            match self
                .ssh
                .attempts
                .last()
                .map(|(_, p)| p.failure)
                .or(self.ssh.failure)
            {
                Some(RemoteEnvFailure::CredentialRequired) => {
                    return i18n.t("profiler.probe.credential_required");
                }
                Some(RemoteEnvFailure::InvalidLogin) => {
                    return i18n.t("profiler.probe.invalid_login");
                }
                _ => {}
            }
        }
        if matches!(
            self.issue,
            Some(SnapshotIssue::Command {
                reason: "profiler.probe.permission_denied",
                ..
            }) | Some(SnapshotIssue::Package(PackageQueryFailure {
                hint_key: "sidebar.host_packages.query_hint.permission_denied",
                ..
            }))
        ) {
            return i18n.t("profiler.probe.permission_denied");
        }
        message
    }

    #[allow(clippy::too_many_arguments)]
    fn render_message(
        &self,
        host: &HostToolsEntity,
        id: &str,
        message: String,
        inline: bool,
        expanded: bool,
        tokens: &ThemeTokens,
        i18n: &I18n,
        text: &HostToolsText,
        cx: &mut Context<HostToolsEntity>,
    ) -> AnyElement {
        let scope = "host-tool-failure";
        let tool = host.active_tool();
        let message = self.summary(i18n, message);
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_2();
        if self.failed() {
            let target = id.to_owned();
            actions = actions.child(
                Self::details_button(expanded, tokens, i18n)
                    .id(host_tools_row_id(scope, id, "toggle"))
                    .debug_selector(|| "host-tool-failure-toggle".into())
                    .on_click(cx.listener(move |host, _, _, cx| {
                        cx.stop_propagation();
                        if host.selected_connection_id() != Some(target.as_str())
                            || host.active_tool() != tool
                        {
                            return;
                        }
                        match tool {
                            ContextSidebarTool::Ports => {
                                host.host_ports.details.expanded = !expanded
                            }
                            ContextSidebarTool::Schedules => {
                                host.host_schedules.details.expanded = !expanded
                            }
                            _ => host.failure_expanded = !expanded,
                        }
                        cx.notify();
                    })),
            );
        }
        if !inline {
            let refresh = host.refresh_state();
            let target = id.to_owned();
            let enabled = !refresh.busy && refresh.retry_after_secs == 0;
            let retry = button_with(
                tokens,
                i18n.t(if refresh.stopped {
                    "sidebar.host_tools_polling.retry"
                } else {
                    "sidebar.host_tools_polling.refresh"
                }),
                ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: !enabled,
                    ..Default::default()
                },
            )
            .id(host_tools_row_id(scope, id, "refresh"))
            .debug_selector(|| "host-tool-failure-refresh".into())
            .when(enabled, |button| {
                button.on_click(cx.listener(move |host, _, _, cx| {
                    cx.stop_propagation();
                    if host.selected_connection_id() == Some(target.as_str())
                        && host.active_tool() == tool
                    {
                        host.refresh_current_tool(refresh.stopped, cx);
                    }
                }))
            });
            actions = actions.child(retry);
        }
        let body = div()
            .id(host_tools_row_id(scope, id, "scroll"))
            .debug_selector(|| "host-tool-failure".into())
            .min_h_0()
            .flex_initial()
            .overflow_y_scroll()
            .child(if inline {
                div()
                    .px_3()
                    .pt_2()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.error))
                    .child(message)
                    .into_any_element()
            } else {
                host_tools_center_message(
                    "lucide/alert-triangle.svg",
                    tokens.ui.error,
                    message,
                    text,
                    cx,
                )
                .into_any_element()
            })
            .child(actions)
            .when(expanded && self.failed(), |body| {
                let details = self.description(i18n);
                let panel = if inline {
                    div()
                        .p_3()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .whitespace_normal()
                        .child(text.render_label(
                            HostToolsTextRole::PlainDocument,
                            scope,
                            id,
                            details,
                            tokens.ui.text_secondary,
                            cx,
                        ))
                } else {
                    let hint = matches!(self.issue, Some(SnapshotIssue::Package(_)))
                        .then(|| ("host-package-query-hint", self.reason(i18n, "")));
                    text.centered_failure_details(scope, id, hint, &details, tokens, cx)
                };
                body.child(panel.debug_selector(|| "host-tool-failure-details".into()))
            });
        div()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .when(inline, |panel| panel.flex_none().max_h(px(200.)))
            .when(!inline, |panel| panel.flex_1().justify_center())
            .child(body)
            .into_any_element()
    }

    fn details_button(expanded: bool, tokens: &ThemeTokens, i18n: &I18n) -> gpui::Div {
        button_with(
            tokens,
            i18n.t(if expanded {
                "connections.trace.failure.collapse"
            } else {
                "profiler.probe.details"
            }),
            ButtonOptions {
                variant: ButtonVariant::Link,
                size: ButtonSize::Sm,
                ..Default::default()
            },
        )
        .text_color(rgb(tokens.ui.accent))
        .hover(|button| button.underline())
    }
}

impl HostToolsText {
    pub(super) fn centered_failure_details(
        &self,
        scope: &str,
        id: &str,
        hint: Option<(&str, String)>,
        details: &str,
        tokens: &ThemeTokens,
        cx: &mut App,
    ) -> Div {
        div()
            .p_3()
            .flex()
            .flex_col()
            .items_center()
            .text_align(gpui::TextAlign::Center)
            .text_size(px(tokens.metrics.ui_text_xs))
            .whitespace_normal()
            .when_some(hint, |panel, (hint_scope, hint)| {
                panel.child(div().mb_3().max_w_full().child(self.render_label(
                    HostToolsTextRole::PlainDocument,
                    hint_scope,
                    id,
                    hint,
                    tokens.ui.text,
                    cx,
                )))
            })
            // Give each selectable line its own origin so hit testing follows centered text.
            .children(details.lines().enumerate().map(|(index, line)| {
                if line.is_empty() {
                    return div().h_3();
                }
                div().max_w_full().child(self.render_label(
                    HostToolsTextRole::PlainDocument,
                    scope,
                    format!("{id}-{index}"),
                    line,
                    tokens.ui.text_secondary,
                    cx,
                ))
            }))
    }
}

impl HostToolsEntity {
    pub(crate) fn render_dialog_failure(
        &self,
        message: String,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let details = self.dialog_failure.as_ref();
        let message = match details {
            Some(details) => details.summary(i18n, message),
            None => message,
        };
        div()
            .p_4()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(div().text_color(rgb(tokens.ui.error)).child(message))
            .when_some(details, |body, details| {
                body.child(
                    SnapshotDetails::details_button(details.expanded, tokens, i18n)
                        .id("host-tool-dialog-failure-toggle")
                        .on_click(cx.listener(|host, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(details) = &mut host.dialog_failure {
                                details.expanded = !details.expanded;
                                cx.notify();
                            }
                        })),
                )
                .when(details.expanded, |body| {
                    body.child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .whitespace_normal()
                            .child(details.description(i18n)),
                    )
                })
            })
            .into_any_element()
    }

    pub(crate) fn render_inventory_failure(
        &self,
        id: &str,
        message: String,
        tokens: &ThemeTokens,
        i18n: &I18n,
        text: &HostToolsText,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_failure(id, message, false, tokens, i18n, text, cx)
    }

    pub(crate) fn render_inline_failure(
        &self,
        id: &str,
        message: String,
        tokens: &ThemeTokens,
        i18n: &I18n,
        text: &HostToolsText,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_failure(id, message, true, tokens, i18n, text, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_failure(
        &self,
        id: &str,
        message: String,
        inline: bool,
        tokens: &ThemeTokens,
        i18n: &I18n,
        text: &HostToolsText,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tool = self.active_tool();
        let render = |details: &SnapshotDetails, cx: &mut Context<Self>| {
            let expanded = match tool {
                ContextSidebarTool::Ports | ContextSidebarTool::Schedules => details.expanded,
                _ => self.failure_expanded,
            };
            details.render_message(self, id, message, inline, expanded, tokens, i18n, text, cx)
        };
        #[cfg(not(target_family = "wasm"))]
        if tool == ContextSidebarTool::Container
            && let Some(Err(oxideterm_ssh::DockerMonitorError::Setup(report))) =
                self.docker_monitor().and_then(|s| s.sample.as_ref())
        {
            let mut details = SnapshotDetails::default();
            details.ssh = report.clone();
            details.record_status(None);
            return render(&details, cx);
        }
        match tool {
            ContextSidebarTool::Packages => return render(&self.host_packages.details, cx),
            ContextSidebarTool::Ports => return render(&self.host_ports.details, cx),
            ContextSidebarTool::Schedules => return render(&self.host_schedules.details, cx),
            _ => {}
        }
        if let Some((source, details)) = &self.page_failure
            && match source {
                crate::delivery::FailureSource::Container(kind) => {
                    self.visible_container_failure().as_ref() == Some(kind)
                }
                _ => true,
            }
        {
            return render(details, cx);
        }
        use ContextSidebarTool::*;
        use oxideterm_connection_monitor::ProfilerFailure;
        let mut details = SnapshotDetails::default();
        let failure = match tool {
            Monitor | Processes => self.profiler_failure(id),
            Gpu => Some(ProfilerFailure::ReadSample),
            #[cfg(not(target_family = "wasm"))]
            Container
                if self.container_sampling(id).is_some_and(|s| {
                    use oxideterm_connection_monitor::container::ContainerStatus;
                    matches!(
                        s.status,
                        ContainerStatus::Error { .. }
                            | ContainerStatus::Unavailable { detail: Some(_) }
                    )
                }) =>
            {
                Some(ProfilerFailure::ReadSample)
            }
            _ => None,
        };
        if let Some(failure) = failure {
            #[cfg(not(target_family = "wasm"))]
            {
                details.ssh = self.sampler_report.failure().unwrap_or_default();
            }
            details.issue = Some(match failure {
                ProfilerFailure::NoMetrics => SnapshotIssue::Parse(failure.label_key()),
                _ => SnapshotIssue::Command {
                    program: None,
                    reason: failure.label_key(),
                },
            });
        }
        render(&details, cx)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[gpui::test]
fn snapshot_log_delivery_requires_complete_sections_and_clears_the_failure_on_recovery(
    cx: &mut gpui::TestAppContext,
) {
    use crate::delivery::HostToolsReliableDelivery;
    let i18n = I18n::new(oxideterm_i18n::Locale::En);
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Logs, cx);
        host.select_connection("alpha".into(), None, cx);
    });
    for (stdout, reason) in [
        (
            "choose target > token=synthetic",
            Some("Parsing the result · Unrecognized output"),
        ),
        (
            "===HOST_LOGS===\npartial data",
            Some("Parsing the result · Unrecognized output"),
        ),
        (
            "===HOST_LOGS===\n__OXIDE_LOG_ERROR__\tpermission denied token=synthetic\n===HOST_LOGS_END===",
            Some("Running the query · Permission denied"),
        ),
        (
            "===HOST_LOGS===\n__OXIDE_LOG_CAPABILITY__\tfull\tlinux_systemd\n===HOST_LOGS_END===",
            None,
        ),
    ] {
        entity.update(cx, |host, _| {
            let request = HostLogSnapshotRequest {
                connection_id: "alpha".into(),
                preset: LogPreset::All,
                limit: HOST_LOG_SNAPSHOT_LIMIT,
                feedback: HostSnapshotFeedback::Silent,
                failure_fallback: "failed".into(),
            };
            host.host_logs.running = Some(request.clone());
            host.host_logs.snapshot_in_flight = true;
            let mut details = SnapshotDetails::default();
            details.ssh.channel = Some(oxideterm_ssh::SshCommandChannel::PtyShell);
            host.reliable_delivery_tx
                .send_observed(
                    details,
                    HostToolsReliableDelivery::LogSnapshot(HostLogSnapshotDelivery {
                        request,
                        result: Ok(HostCommandOutput {
                            stdout: stdout.into(),
                            stderr: "token=synthetic".into(),
                            exit_code: Some(0),
                            truncated: false,
                        }),
                    }),
                )
                .unwrap();
        });
        cx.run_until_parked();
        entity.update(cx, |host, cx| {
            host.pause_page_reads(cx);
            let snapshot = host.host_logs.snapshot.as_ref().unwrap();
            if let Some(reason) = reason {
                assert_eq!(
                    snapshot.status,
                    ResourceLogStatus::Error {
                        message: "failed".into()
                    }
                );
                assert!(snapshot.entries.is_empty());
                let summary = host
                    .page_failure
                    .as_ref()
                    .unwrap()
                    .1
                    .summary(&i18n, "Unable to load logs".into());
                assert_eq!(
                    summary,
                    if stdout.contains("permission denied") {
                        "Permission denied"
                    } else {
                        "Unable to load logs"
                    }
                );
                assert_eq!(
                    host.page_failure.as_ref().unwrap().1.description(&i18n),
                    format!("Shell with PTY · {reason}")
                );
            } else {
                assert!(matches!(
                    snapshot.status,
                    ResourceLogStatus::Available { .. }
                ));
                assert!(host.page_failure.is_none());
            }
        });
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[gpui::test]
fn snapshot_details_redact_query_failures_and_clear_on_recovery_or_host_change(
    cx: &mut gpui::TestAppContext,
) {
    use oxideterm_ssh::SshCommandChannel;
    let i18n = I18n::new(oxideterm_i18n::Locale::En);
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    let output = |stdout: &str| HostCommandOutput {
        stdout: stdout.to_owned(),
        stderr: "token=synthetic-stderr".into(),
        exit_code: Some(0),
        truncated: false,
    };
    entity.update(cx, |host, cx| {
        host.select_connection("alpha".into(), None, cx);
        let port = HostPortSnapshotRequest {
            connection_id: "alpha".into(),
            feedback: HostSnapshotFeedback::Silent,
            failure_fallback: "unknown".into(),
        };
        let deliver = |host: &mut HostToolsEntity, result, cx: &mut Context<HostToolsEntity>| {
            host.host_ports.running = Some(port.clone());
            let mut details = SnapshotDetails::default();
            details.ssh.channel = Some(SshCommandChannel::PtyShell);
            host.finish_host_ports_snapshot(
                HostPortSnapshotDelivery {
                    request: port.clone(),
                    result: Ok(result),
                    details,
                },
                cx,
            );
        };
        deliver(
            host,
            output(concat!(
                "===PORTS===\n__OXIDE_PORT_CAPABILITY__\tfull\tlinux_ss\n",
                "__OXIDE_PORT_ERROR__\tss: invalid option token=synthetic-value\n===PORTS_END===\n"
            )),
            cx,
        );
        assert!(matches!(&host.port_snapshot_for("alpha").unwrap().status,
            ResourcePortStatus::Error { message } if message == "unknown"));
        assert_eq!(
            host.host_ports.details.description(&i18n),
            "Shell with PTY · Running the query · ss · Unsupported command option"
        );
        let details = &mut host.host_ports.details;
        details.ssh.input_unverified = true;
        assert_eq!(
            details.summary(&i18n, "Failed".into()),
            "Operation canceled because the input could not be sent securely."
        );
        assert!(details.description(&i18n).contains("base64"));

        host.host_ports.details.expanded = true;
        deliver(
            host,
            output("===PORTS===\npartial token=synthetic-value"),
            cx,
        );
        assert_eq!(
            host.host_ports.details.description(&i18n),
            "Shell with PTY · Parsing the result · Unrecognized output"
        );
        assert!(host.host_ports.details.expanded);
        deliver(host, output("===PORTS===\n===PORTS_END===\n"), cx);
        assert!(matches!(
            host.port_snapshot_for("alpha").unwrap().status,
            ResourcePortStatus::Available { .. }
        ));
        assert!(!host.host_ports.details.expanded);
        assert!(host.host_ports.details.issue.is_none());

        let request = HostScheduleSnapshotRequest {
            connection_id: "alpha".into(),
            feedback: HostSnapshotFeedback::Silent,
            failure_fallback: "unknown".into(),
        };
        host.host_schedules.running = Some(request.clone());
        host.finish_host_schedules_snapshot(
            HostScheduleSnapshotDelivery {
                request,
                result: Ok(output(concat!(
                    "===SCHEDULED_TASKS===\n__OXIDE_SCHEDULE_CAPABILITY__\tfull\tlinux_systemd\n",
                    "__OXIDE_SCHEDULE_ERROR__\tFailed to connect to bus: synthetic-host\n",
                    "CRON\tuser\t* * * * * secret-task\n===SCHEDULED_TASKS_END===\n"
                ))),
                details: Default::default(),
            },
            cx,
        );
        assert_eq!(
            host.host_schedules.details.description(&i18n),
            "Running the query · systemctl · Cannot connect to systemd"
        );
        host.select_connection("beta".into(), None, cx);
        assert_eq!(
            host.host_schedules.details.reason(&i18n, "cleared"),
            "cleared"
        );
    });
}
