use super::*;
use oxideterm_gpui_connections::diagnostic::{self, CardAction, FailureCard, Repair};
use oxideterm_ssh::{SshFailureDiagnostic, SshFailureKind as Kind};

#[derive(Clone, PartialEq, Eq)]
enum Target {
    Saved(String),
    Node(NodeId),
    Draft,
}

fn target_for(workspace: &WorkspaceApp, trace: &ActiveConnectionCard, cx: &App) -> Option<Target> {
    let event = &trace.latest;
    let node = &event.node_id;
    let flow = workspace.connections.flow.read(cx);
    if flow.has_host_key_challenge()
        || flow.has_keyboard_interactive_challenge()
        || workspace.has_active_reconnect_job(node, cx)
        || workspace
            .node_router
            .runtime_store()
            .discovery_origin(node)
            .is_some()
    {
        return None;
    }
    let source = trace.preflight_target.as_ref().map(|id| id.0.as_str());
    if flow.form.form.is_some()
        && flow.form.presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
    {
        // Never replace an unrelated draft that opened after the failure.
        return source
            .filter(|id| flow.form.owns_ssh_preflight(id))
            .map(|_| Target::Draft);
    }
    let live = workspace.ssh_nodes.get(node);
    let saved = source
        .and_then(|id| id.strip_prefix("ssh-preflight-saved-"))
        .or_else(|| live.and_then(|node| node.saved_connection_id.as_deref()));
    if let Some(id) = saved {
        let profile = workspace.connection_store.get(id)?;
        // A saved route may have been edited while the failure card was open.
        let hop = failed_jump(event).and_then(|index| profile.proxy_chain.get(index));
        let (user, host, port) = match hop {
            Some(hop) => (&hop.username, &hop.host, hop.port),
            None => (&profile.username, &profile.host, profile.port),
        };
        if event.endpoint.as_deref() == Some(format!("{user}@{host}:{port}").as_str()) {
            return Some(Target::Saved(id.to_owned()));
        }
    }
    live.map(|_| Target::Node(node.clone()))
}

fn failed_jump(event: &ConnectionTraceEvent) -> Option<usize> {
    event
        .step_index
        .zip(event.total_steps)
        .filter(|(step, total)| *step > 0 && step < total)
        .map(|(step, _)| (step - 1) as usize)
}

fn repairs(
    target: &Target,
    event: &ConnectionTraceEvent,
    failure: &SshFailureDiagnostic,
) -> Vec<Repair> {
    if let Some(index) = failed_jump(event) {
        return match target {
            Target::Node(_) => vec![Repair::Edit],
            _ => vec![Repair::EditHop(index)],
        };
    }
    // Place the most targeted recovery action first so it receives primary visual emphasis.
    let mut actions = Vec::new();
    match failure.kind {
        Kind::KeyUnavailable | Kind::PublicKeyRejected | Kind::AgentUnavailable => {
            actions.push(Repair::Key)
        }
        Kind::Algorithm => actions.push(Repair::Algorithms),
        Kind::MethodUnavailable if failure.public_key_only() => actions.push(Repair::Key),
        Kind::Dns | Kind::Timeout | Kind::Reset | Kind::Unreachable | Kind::Refused
            if !matches!(target, Target::Draft) =>
        {
            actions.push(Repair::Retry)
        }
        _ => {}
    }
    if failure.can_try_interactive()
        && !matches!(target, Target::Draft)
        && event.total_steps.unwrap_or(1) == 1
        && event.mode == ConnectionTraceMode::Connect
    {
        actions.push(Repair::Interactive);
    }
    actions.push(Repair::Edit);
    actions
}

pub(super) fn render(
    workspace: &WorkspaceApp,
    owner: WeakEntity<WorkspaceApp>,
    trace: &ActiveConnectionCard,
    event: &ConnectionTraceEvent,
    diagnostic: &Arc<SshFailureDiagnostic>,
    cx: &App,
) -> AnyElement {
    let target = target_for(workspace, trace, cx);
    let repairs = target
        .as_ref()
        .map(|target| repairs(target, event, diagnostic))
        .unwrap_or_default();
    let summary = diagnostic::summary(&workspace.i18n, diagnostic);
    let details = trace.details_open.then(|| {
        let detail = event.detail.as_deref().unwrap_or_default();
        let mut text = diagnostic.report(
            event.stage,
            event.mode == ConnectionTraceMode::Reconnect,
            event.step_index.zip(event.total_steps),
        );
        if let Some((_, diff)) = workspace.ssh_algorithm_diagnostic_parts(detail) {
            text.push('\n');
            text.push_str(&diff);
        } else if !detail.is_empty() && !detail.contains("partial_success=") {
            text.push('\n');
            text.push_str(detail);
        }
        diagnostic_detail_surface(&workspace.tokens, text)
    });
    let attempt = event.attempt_id.clone();
    let expected = diagnostic.clone();
    FailureCard { summary, repairs, details, copied: trace.copied }.render(
        &workspace.tokens, &workspace.i18n, move |action, window, cx| {
            let _ = owner.update(cx, |workspace, cx| {
                let repair = workspace.overlay.update(cx, |overlay, cx| {
                    let card = overlay.connection_trace_cards.get_mut(&attempt)?;
                    let latest = &card.latest;
                    if latest.status != ConnectionTraceStatus::Failed
                        || !latest.diagnostic.as_ref().is_some_and(|d| Arc::ptr_eq(d,&expected))
                        || card.presence.phase() != oxideterm_gpui_ui::motion::ExitPhase::Visible {
                        return None;
                    }
                    match action {
                        CardAction::Toggle => card.details_open = !card.details_open,
                        CardAction::Copy => {
                            let report = expected.report(latest.stage, latest.mode == ConnectionTraceMode::Reconnect, latest.step_index.zip(latest.total_steps));
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                format!("OxideTerm {}\n{}", env!("CARGO_PKG_VERSION"), report)
                            ));
                            card.copied = true;
                        }
                        CardAction::Repair(repair) => {
                            let target = target.as_ref()?;
                            if target_for(workspace, card, cx).as_ref() != Some(target) { return None; }
                            let mode = latest.mode;
                            let node = latest.node_id.clone();
                            overlay.dismiss_connection_trace(&attempt, cx.background_executor().now());
                            overlay.schedule_next_deadline(cx);
                            cx.notify();
                            return Some((target.clone(), node, mode, repair));
                        }
                    }
                    cx.notify();
                    None
                });
                if let Some((target, node, mode, action)) = repair {
                    match (target,action) {
                        (Target::Saved(id),Repair::Retry) if mode == ConnectionTraceMode::Connect =>
                            return workspace.open_saved_connection(&id,window,cx),
                        (Target::Node(node),Repair::Retry) if mode == ConnectionTraceMode::Connect => {
                            if let Err(error) = workspace.queue_ssh_terminal_tab_for_sidebar_node(node,window,cx) {
                                workspace.push_command_palette_toast(workspace.i18n.t("ssh.errors.generic_title"),Some(oxideterm_ai::sanitize_for_ai(&error.to_string())),TerminalNoticeVariant::Error,cx);
                            }
                            return;
                        }
                        (_, Repair::Retry) => {
                            workspace.ensure_node_connection_started(&node,cx);
                            return;
                        }
                        (target,Repair::Interactive) => {
                            let saved = match target { Target::Saved(id) => Some(id), _ => None };
                            return workspace.try_interactive_once(saved.as_deref(), &node, window, cx);
                        }
                        (Target::Saved(id),_) if mode == ConnectionTraceMode::Reconnect =>
                            workspace.open_saved_connection_reconnect_editor(node, &id,window,cx),
                        (Target::Saved(id),_) => workspace.open_saved_connection_editor(&id,None,window,cx),
                        (Target::Node(node),_) => workspace.open_runtime_node_reconnect_editor(node, window,cx),
                        (Target::Draft,_) => workspace.focus_connection_form(window,cx),
                    }
                    workspace.update_connection_form_state(cx, |form| form.focus_ssh_repair(action));
                    if action == Repair::Key && workspace.connection_form_state(cx).form.is_some() {
                        oxideterm_gpui_connections::entity::ConnectionFlowEntity::choose_private_key(
                            &workspace.connections.flow,&workspace.i18n,cx);
                    }
                }
                cx.notify();
            });
        })
}
