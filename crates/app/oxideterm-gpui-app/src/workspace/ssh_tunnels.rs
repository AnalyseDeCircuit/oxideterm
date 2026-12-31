use super::new_connection::{ConnectionFormState, NewConnectionForm};
use super::*;
use oxideterm_forwarding::{
    ForwardRule, ForwardStatus, ForwardType, PersistedForward, SshTunnelProfile,
};

mod form;

fn group_tunnels_by_host(
    tunnels: impl Iterator<Item = (String, String)>,
) -> VecDeque<(String, Vec<String>)> {
    let mut groups: VecDeque<(String, Vec<String>)> = VecDeque::new();
    for (host, id) in tunnels {
        if let Some((_, ids)) = groups.iter_mut().find(|(owner, _)| owner == &host) {
            ids.push(id);
        } else {
            groups.push_back((host, vec![id]));
        }
    }
    groups
}

#[derive(Default)]
pub(in crate::workspace) struct SshTunnels {
    pub form: Option<TunnelForm>,

    pending_starts: HashMap<NodeId, VecDeque<String>>,
    waiting_connections: VecDeque<NodeId>,
    active_start_nodes: HashMap<NodeId, (String, tokio::task::AbortHandle)>,
    pending_stops: HashMap<String, super::forwards::ForwardStopRequest>,
    jobs: HashMap<String, Task<()>>,
}

impl SshTunnels {
    pub(super) fn stop_pending_starts(&mut self) {
        self.pending_starts.clear();
        self.waiting_connections.clear();
        for (_, (_, worker)) in self.active_start_nodes.drain() {
            worker.abort();
        }
        self.jobs.clear();
        self.pending_stops.clear();
    }

    pub(super) fn has_pending_start(&self, node: &NodeId) -> bool {
        self.active_start_nodes.contains_key(node)
            || self
                .pending_starts
                .get(node)
                .is_some_and(|queue| !queue.is_empty())
    }
}

pub(in crate::workspace) struct TunnelForm {
    pub(in crate::workspace) saved: Option<PersistedForward>,
    pub(in crate::workspace) host_id: Option<String>,
    pub(in crate::workspace) kind: ForwardType,
    pub(in crate::workspace) startup: bool,
}

impl WorkspaceApp {
    pub(in crate::workspace) fn retire_node_forwarding(
        &mut self,
        node: &NodeId,
        cx: &mut Context<Self>,
    ) {
        self.ssh_tunnels.pending_starts.remove(node);
        self.ssh_tunnels.waiting_connections.retain(|id| id != node);
        if let Some((id, worker)) = self.ssh_tunnels.active_start_nodes.remove(node) {
            worker.abort();
            self.ssh_tunnels.jobs.remove(&id);
        }
        // Detach the old manager before the node id can be rebound on reconnect.
        let session = self.forwarding_session_id_for_node(node);
        if let Some(manager) = self.forwarding_service.registry().take_session(&session) {
            self.forwarding_runtime.spawn(async move {
                manager.stop_all().await;
            });
        }
        if !self.ssh_tunnels.pending_stops.is_empty() {
            self.flush_ssh_tunnel_stops(cx);
        }
    }

    pub(in crate::workspace) fn saved_ssh_tunnels(&self) -> Vec<PersistedForward> {
        self.forwarding_service
            .registry()
            .saved_store()
            .map(|store| store.load_saved_tunnels())
            .unwrap_or_default()
    }

    pub(in crate::workspace) fn edit_tunnel_selection(
        &mut self,
        targets: Vec<oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget::Tunnel(id)) =
            targets.first().cloned()
        else {
            return;
        };
        let Some(draft) = oxideterm_gpui_connections::batch_edit::open_tunnels(
            &self.connection_store,
            targets,
            self.saved_ssh_tunnels(),
        ) else {
            return;
        };
        self.open_ssh_tunnel_form(Some(&id), window, cx);
        self.update_connection_form_state(cx, |state| state.replace_with_new_form(draft));
    }

    pub(in crate::workspace) fn open_ssh_tunnel_form(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_modal_interaction_boundary(cx);
        self.close_plugin_connection_form(cx);
        self.update_connection_form_state(cx, ConnectionFormState::clear);
        let saved = id.and_then(|id| {
            self.saved_ssh_tunnels()
                .into_iter()
                .find(|rule| rule.id == id)
        });
        let profile = saved.as_ref().and_then(|rule| rule.tunnel.as_ref());
        let mut draft = NewConnectionForm::default();
        draft.name = profile.map(|p| p.name.clone()).unwrap_or_default();
        draft.group = profile.and_then(|p| p.group.clone()).unwrap_or_default();
        if let Some(rule) = saved.as_ref().map(|entry| &entry.rule) {
            // Hydrate the saved rule's endpoints so edit mode renders the accurate flow preview.
            draft.host = rule.bind_address.clone();
            draft.port = if rule.bind_port == 0 {
                String::new()
            } else {
                rule.bind_port.to_string()
            };
            draft.tunnel_target_host = rule.target_host.clone();
            draft.tunnel_target_port = if rule.target_port == 0 {
                String::new()
            } else {
                rule.target_port.to_string()
            };
        } else {
            draft.host = "127.0.0.1".into();
            draft.port.clear();
            draft.tunnel_target_host = "127.0.0.1".into();
        }
        draft.advanced_connections_expanded = true;
        self.update_connection_form_state(cx, |state| state.replace_with_new_form(draft));
        let form = TunnelForm {
            host_id: saved
                .as_ref()
                .and_then(|rule| rule.owner_connection_id.clone()),
            kind: saved
                .as_ref()
                .map(|entry| entry.rule.forward_type)
                .unwrap_or(ForwardType::Local),
            startup: profile.is_some_and(|p| p.connect_on_startup),
            saved,
        };
        window.focus(&self.focus_handle, cx);
        self.show_active_input_caret(cx);
        self.ssh_tunnels.form = Some(form);
        cx.notify();
    }

    pub(in crate::workspace) fn close_ssh_tunnel_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ssh_tunnels.form = None;
        self.update_connection_form_state(cx, ConnectionFormState::clear);
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn save_ssh_tunnel(
        &mut self,
        start: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.ssh_tunnels.form.as_ref() else {
            return;
        };
        let Some(draft) = self.connection_form_state(cx).form.as_ref() else {
            return;
        };
        if draft.batch_edit.is_some() {
            let result = self
                .forwarding_service
                .registry()
                .saved_store()
                .ok_or_else(|| self.i18n.t("ssh_tunnel.save_failed"))
                .and_then(|store| {
                    oxideterm_gpui_connections::batch_edit::save_tunnels(
                        draft,
                        &store,
                        &self.connection_store,
                        &self.i18n,
                    )
                });
            match result {
                Ok(()) => {
                    self.close_ssh_tunnel_form(window, cx);
                    self.queue_cloud_sync_dirty_refresh(cx);
                }
                Err(error) => self.update_connection_form_state(cx, |state| {
                    if let Some(form) = state.form.as_mut() {
                        form.error = Some(error);
                    }
                }),
            }
            cx.notify();
            return;
        }
        let name = draft.name.trim().to_string();
        let group = if self.connection_form_group_is_ungrouped(&draft.group) {
            String::new()
        } else {
            draft.group.trim().to_string()
        };
        let host = form
            .host_id
            .clone()
            .filter(|id| self.connection_store.get(id).is_some());
        let outcome = (|| -> Result<PersistedForward, String> {
            let host = host.ok_or_else(|| self.i18n.t("ssh_tunnel.choose_host"))?;
            if name.is_empty() || name.contains(['\r', '\n']) || group.contains(['\r', '\n']) {
                return Err(self.i18n.t("ssh_tunnel.name_required"));
            }
            if !group.is_empty() && oxideterm_connections::validate_group_name(&group).is_err() {
                return Err(self.i18n.t("ssh_tunnel.group_invalid"));
            }
            let mut saved = if let Some(saved) = &form.saved {
                // Rule edits remain on the existing forwarding page, with its stopped-rule contract.
                saved.clone()
            } else {
                let port = |input: &str| {
                    input
                        .trim()
                        .parse::<u16>()
                        .ok()
                        .filter(|p| *p > 0)
                        .ok_or_else(|| self.i18n.t("forwards.form.port_invalid"))
                };
                let bind = draft.host.trim().to_string();
                let target = draft.tunnel_target_host.trim().to_string();
                if bind.is_empty()
                    || bind.chars().any(char::is_whitespace)
                    || (form.kind != ForwardType::Dynamic
                        && (target.is_empty() || target.chars().any(char::is_whitespace)))
                {
                    return Err(self.i18n.t("ssh_tunnel.address_required"));
                }
                let rule = match form.kind {
                    ForwardType::Local => ForwardRule::local(
                        bind,
                        port(&draft.port)?,
                        target,
                        port(&draft.tunnel_target_port)?,
                    ),
                    ForwardType::Remote => ForwardRule::remote(
                        bind,
                        port(&draft.port)?,
                        target,
                        port(&draft.tunnel_target_port)?,
                    ),
                    ForwardType::Dynamic => ForwardRule::dynamic(bind, port(&draft.port)?),
                };
                PersistedForward::new(
                    rule.id.clone(),
                    String::new(),
                    Some(host),
                    rule.forward_type,
                    rule,
                    false,
                )
            };
            saved.tunnel = Some(SshTunnelProfile {
                name,
                group: (!group.is_empty()).then_some(group),
                connect_on_startup: form.startup,
            });
            saved.mark_updated();
            let store = self
                .forwarding_service
                .registry()
                .saved_store()
                .ok_or_else(|| self.i18n.t("ssh_tunnel.save_failed"))?;
            if form.saved.is_some() {
                saved = store
                    .update_tunnel_profile(&saved.id, saved.tunnel.take().unwrap())
                    .map_err(|_| self.i18n.t("ssh_tunnel.save_failed"))?;
            } else {
                store
                    .persist_forward(saved.clone())
                    .map_err(|_| self.i18n.t("ssh_tunnel.save_failed"))?;
            }
            Ok(saved)
        })();
        match outcome {
            Ok(saved) => {
                self.ssh_tunnels.form = None;
                self.update_connection_form_state(cx, ConnectionFormState::clear);
                self.queue_cloud_sync_dirty_refresh(cx);
                if start {
                    self.open_ssh_tunnel(&saved.id, false, window, cx);
                } else {
                    self.focus_active_pane(window, cx);
                }
            }
            Err(error) => {
                self.update_connection_form_state(cx, |state| {
                    if let Some(form) = state.form.as_mut() {
                        form.error = Some(error);
                    }
                });
            }
        }
        cx.notify();
    }

    pub(in crate::workspace) fn open_ssh_tunnel(
        &mut self,
        id: &str,
        automatic: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_ssh_tunnels(&[id.to_owned()], automatic, window, cx);
    }

    pub(in crate::workspace) fn start_ssh_tunnels(
        &mut self,
        ids: &[String],
        automatic: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let [id] = ids {
            if !self.ssh_tunnels.pending_stops.contains_key(id)
                && let Some(host) = self
                    .forwarding_service
                    .registry()
                    .saved_store()
                    .and_then(|store| store.tunnel_owner(id))
                && !super::session_manager::TunnelDisplayStatus::from(self.ssh_tunnel_status(id))
                    .can_stop()
            {
                self.start_tunnel_groups(
                    VecDeque::from([(host, vec![id.clone()])]),
                    automatic,
                    window,
                    cx,
                );
            }
            return;
        }
        let statuses = (ids.len() > 1).then(|| self.catalog_tunnel_statuses());
        let ids: HashSet<_> = ids.iter().collect();
        let candidates = self
            .saved_ssh_tunnels()
            .into_iter()
            .filter(|rule| {
                ids.contains(&rule.id)
                    && !self.ssh_tunnels.pending_stops.contains_key(&rule.id)
                    && !statuses.as_ref().map_or_else(
                        || {
                            super::session_manager::TunnelDisplayStatus::from(
                                self.ssh_tunnel_status(&rule.id),
                            )
                            .can_stop()
                        },
                        |statuses| {
                            statuses
                                .get(&rule.id)
                                .is_some_and(|status| status.can_stop())
                        },
                    )
            })
            .filter_map(|rule| Some((rule.owner_connection_id?, rule.id)));
        self.start_tunnel_groups(group_tunnels_by_host(candidates), automatic, window, cx);
    }

    fn tunnel_names(&self, ids: &[String]) -> String {
        let names: HashMap<_, _> = self
            .saved_ssh_tunnels()
            .into_iter()
            .filter_map(|s| Some((s.id, s.tunnel?.name)))
            .collect();
        ids.iter()
            .map(|id| names.get(id).unwrap_or(id).as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub(in crate::workspace) fn start_tunnel_groups(
        &mut self,
        mut groups: VecDeque<(String, Vec<String>)>,
        automatic: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some((host_id, ids)) = groups.pop_front() {
            let Some(host) = self.connection_store.get(&host_id).cloned() else {
                self.push_command_palette_toast(
                    self.tunnel_names(&ids),
                    Some(self.i18n.t("ssh_tunnel.missing_host")),
                    TerminalNoticeVariant::Error,
                    cx,
                );
                continue;
            };
            if !host.options.available_ssh_tools().port_forwarding {
                continue;
            }
            if let Some(node) = self.indexed_saved_ssh_node_for_connection(&host_id, &host)
                && (self.node_is_ready_for_forwarding(&node)
                    || self.node_connection_is_active_or_connecting(&node)
                    || self
                        .ssh_tunnels
                        .pending_starts
                        .get(&node)
                        .is_some_and(|ids| !ids.is_empty()))
            {
                self.queue_ssh_tunnel_starts(ids, node, cx);
                continue;
            }
            let message_key = match oxideterm_gpui_connections::profiles::saved_ssh_config_for_open(
                &self.connection_store,
                self.settings_store.settings(),
                &host,
            ) {
                Ok(config) => {
                    self.connect_ssh_tunnels_with_config(host_id, ids, config, None, cx);
                    continue;
                }
                Err(key) => key,
            };
            if automatic {
                self.push_command_palette_toast(
                    self.tunnel_names(&ids),
                    Some(self.i18n.t(message_key)),
                    TerminalNoticeVariant::Warning,
                    cx,
                );
            } else {
                self.open_saved_connection_prompt(
                    &host_id,
                    SavedConnectionPromptAction::Tunnel,
                    Some(self.i18n.t(message_key)),
                    window,
                    cx,
                );
                groups.push_front((host_id, ids));
                self.update_connection_form_state(cx, |state| state.tunnel_start_groups = groups);
                return;
            }
        }
    }

    pub(in crate::workspace) fn connect_ssh_tunnels_with_config(
        &mut self,
        host_id: String,
        ids: Vec<String>,
        config: SshConfig,
        auth_to_save: Option<super::new_connection::SavedAuthSaveTarget>,
        cx: &mut Context<Self>,
    ) -> Option<NodeId> {
        let host = self.connection_store.get(&host_id)?;
        if !host.options.available_ssh_tools().port_forwarding {
            return None;
        }
        let title = host.name.clone();
        let node = if config
            .proxy_chain
            .as_ref()
            .is_some_and(|hops| !hops.is_empty())
        {
            match self.expand_ssh_connection_tree(Some(&host_id), config, title) {
                Ok(expansion) => expansion.target_node_id,
                Err(error) => {
                    self.push_command_palette_toast(
                        self.tunnel_names(&ids),
                        Some(error.to_string()),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                    return None;
                }
            }
        } else {
            self.materialize_ssh_root_node(config, title, Some(host_id))
        };
        self.arm_saved_auth_save(&node, auth_to_save, cx);
        self.queue_ssh_tunnel_starts(ids, node.clone(), cx);
        Some(node)
    }

    fn queue_ssh_tunnel_starts(&mut self, ids: Vec<String>, node: NodeId, cx: &mut Context<Self>) {
        if !self.node_allows_port_forwarding(&node) {
            return;
        }
        let queue = self
            .ssh_tunnels
            .pending_starts
            .entry(node.clone())
            .or_default();
        for id in ids {
            if !queue.contains(&id) && !self.ssh_tunnels.jobs.contains_key(&id) {
                self.forwarding_service.request_forward_start(&id);
                queue.push_back(id);
            }
        }
        if !queue.is_empty() {
            // A queued tunnel can join a login without calling ensure_node_connection_started.
            self.workspace_runtime.update(cx, |runtime, _| {
                runtime.retain_node_attempt_for_workspace(&node)
            });
        }
        if self.node_is_ready_for_forwarding(&node) {
            self.resume_ssh_tunnel_starts(&node, &NodeReadiness::Ready, cx);
        } else if !self.ssh_tunnels.waiting_connections.contains(&node)
            && !self
                .workspace_runtime
                .read(cx)
                .connection_chain_contains(&node)
            && !self.node_connection_is_active_or_connecting(&node)
        {
            self.ssh_tunnels.waiting_connections.push_back(node);
            self.start_waiting_tunnel_connections(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn start_waiting_tunnel_connections(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        // The SSH runtime authenticates one connection chain at a time, including jump hosts.
        while !self.ssh_tunnels.waiting_connections.is_empty()
            && !self
                .workspace_runtime
                .read(cx)
                .has_active_connection_chain()
        {
            let node = self.ssh_tunnels.waiting_connections.pop_front().unwrap();
            if !self.node_allows_port_forwarding(&node) {
                self.ssh_tunnels.pending_starts.remove(&node);
                continue;
            }
            if !self
                .ssh_tunnels
                .pending_starts
                .get(&node)
                .is_some_and(|ids| !ids.is_empty())
            {
                continue;
            }
            if self.node_is_ready_for_forwarding(&node) {
                self.resume_ssh_tunnel_starts(&node, &NodeReadiness::Ready, cx);
            } else if !self.node_connection_is_active_or_connecting(&node)
                && !self.ensure_node_connection_started(&node, cx)
            {
                self.fail_queued_tunnels(&node, cx);
            }
        }
    }

    pub(in crate::workspace) fn fail_queued_tunnels(
        &mut self,
        node: &NodeId,
        cx: &mut Context<Self>,
    ) {
        if let Some(ids) = self.ssh_tunnels.pending_starts.remove(node)
            && !ids.is_empty()
        {
            self.discard_unstarted_auth_save(node);
            self.push_command_palette_toast(
                self.tunnel_names(&Vec::from(ids)),
                Some(self.i18n.t("ssh_tunnel.start_failed")),
                TerminalNoticeVariant::Error,
                cx,
            );
        }
    }

    pub(in crate::workspace) fn resume_ssh_tunnel_starts(
        &mut self,
        node: &NodeId,
        readiness: &NodeReadiness,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_port_forwarding(node) {
            self.ssh_tunnels.pending_starts.remove(node);
            return;
        }
        if matches!(
            readiness,
            NodeReadiness::Error | NodeReadiness::Disconnected
        ) {
            self.fail_queued_tunnels(node, cx);
            return;
        }
        if *readiness != NodeReadiness::Ready {
            return;
        }
        if self.ssh_tunnels.active_start_nodes.contains_key(node) {
            return;
        }
        let Some(id) = self
            .ssh_tunnels
            .pending_starts
            .get_mut(node)
            .and_then(VecDeque::pop_front)
        else {
            return;
        };
        let Some(owner) = self.forward_owner_for_node(node) else {
            return;
        };
        let service = self.forwarding_service.clone();
        let node = node.clone();
        let worker_node = node.clone();
        let worker_id = id.clone();
        let tunnel_name = self.tunnel_names(std::slice::from_ref(&id));
        let handoff = self
            .node_router
            .connection_id_for_node(&node)
            .and_then(|id| self.node_router.lease_connection_handoff(&id));
        // The workspace owns pending starts; closing the forwarding page cannot cancel them.
        let worker =
            tokio_util::task::AbortOnDropHandle::new(self.forwarding_runtime.spawn(async move {
                let _handoff = handoff;
                service
                    .start_saved_tunnel(worker_node, owner, worker_id)
                    .await
            }));
        let abort = worker.abort_handle();
        let worker_id = abort.id();
        self.ssh_tunnels
            .active_start_nodes
            .insert(node.clone(), (id.clone(), abort));
        let task_id = id.clone();
        let task = cx.spawn(async move |weak, cx| {
            let outcome = worker.await;
            let _ = weak.update(cx, |this, cx| {
                if this
                    .ssh_tunnels
                    .active_start_nodes
                    .get(&node)
                    .is_none_or(|(_, handle)| handle.id() != worker_id)
                {
                    return;
                }
                this.ssh_tunnels.jobs.remove(&task_id);
                this.ssh_tunnels.active_start_nodes.remove(&node);
                match outcome {
                    Ok(Ok(())) => this.queue_cloud_sync_dirty_refresh(cx),
                    Ok(Err(error)) => this.push_command_palette_toast(
                        tunnel_name.clone(),
                        Some(error),
                        TerminalNoticeVariant::Error,
                        cx,
                    ),
                    Err(_) => this.push_command_palette_toast(
                        tunnel_name,
                        Some(this.i18n.t("ssh_tunnel.start_failed")),
                        TerminalNoticeVariant::Error,
                        cx,
                    ),
                }
                this.flush_ssh_tunnel_stops(cx);
                if this.node_is_ready_for_forwarding(&node) {
                    this.resume_ssh_tunnel_starts(&node, &NodeReadiness::Ready, cx);
                }
                this.sync_session_retention(cx);
                cx.notify();
            });
        });
        self.ssh_tunnels.jobs.insert(id, task);
    }

    pub(in crate::workspace) fn start_startup_ssh_tunnels(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<_> = self
            .saved_ssh_tunnels()
            .into_iter()
            .filter(|saved| {
                saved
                    .tunnel
                    .as_ref()
                    .is_some_and(|profile| profile.connect_on_startup)
            })
            .map(|saved| saved.id)
            .collect();
        if !ids.is_empty() {
            self.start_ssh_tunnels(&ids, true, window, cx);
        }
    }

    pub(in crate::workspace) fn catalog_tunnel_statuses(
        &self,
    ) -> HashMap<String, super::session_manager::TunnelDisplayStatus> {
        let registry = self.forwarding_service.registry();
        let mut statuses = HashMap::new();
        for id in registry.session_ids() {
            if let Some(manager) = registry.get(&id) {
                for rule in manager.list_forwards() {
                    statuses
                        .entry(rule.id)
                        .or_insert_with(|| rule.status.into());
                }
            }
        }
        for id in self
            .ssh_tunnels
            .jobs
            .keys()
            .chain(self.ssh_tunnels.pending_starts.values().flatten())
        {
            statuses.insert(id.clone(), ForwardStatus::Starting.into());
        }
        statuses
    }

    pub(in crate::workspace) fn ssh_tunnel_status(&self, id: &str) -> ForwardStatus {
        if self.ssh_tunnels.jobs.contains_key(id) {
            return ForwardStatus::Starting;
        }
        if self
            .ssh_tunnels
            .pending_starts
            .values()
            .any(|queue| queue.iter().any(|queued| queued == id))
        {
            return ForwardStatus::Starting;
        }
        self.forwarding_service
            .registry()
            .session_ids()
            .into_iter()
            .filter_map(|session| self.forwarding_service.registry().get(&session))
            .find_map(|manager| manager.rule_status(id))
            .unwrap_or(ForwardStatus::Stopped)
    }

    pub(in crate::workspace) fn stop_ssh_tunnel(
        &mut self,
        id: &str,
        delete: bool,
        cx: &mut Context<Self>,
    ) {
        let stop = self.forwarding_service.request_forward_stop(id, delete);
        self.run_ssh_tunnel_stop(id, stop, cx);
    }

    fn run_ssh_tunnel_stop(
        &mut self,
        id: &str,
        stop: super::forwards::ForwardStopRequest,
        cx: &mut Context<Self>,
    ) {
        for queue in self.ssh_tunnels.pending_starts.values_mut() {
            queue.retain(|queued| queued != id);
        }
        let busy = self
            .saved_ssh_tunnels()
            .iter()
            .find(|rule| rule.id == id)
            .and_then(|rule| rule.owner_connection_id.as_ref())
            .and_then(|host| self.saved_ssh_nodes.get(host))
            .and_then(|node| self.forwarding.read(cx).tab_for_node(node))
            .is_some_and(|tab| self.forwarding.read(cx).operation_pending(tab, cx));
        if busy || self.ssh_tunnels.jobs.contains_key(id) {
            self.ssh_tunnels.pending_stops.insert(id.to_string(), stop);
            return;
        }
        let service = self.forwarding_service.clone();
        let id = id.to_string();
        let worker_id = id.clone();
        let worker = tokio_util::task::AbortOnDropHandle::new(
            self.forwarding_runtime
                .spawn(async move { service.stop_saved_tunnel(&worker_id, stop).await }),
        );
        let task_id = id.clone();
        let task = cx.spawn(async move |weak, cx| {
            let result = worker.await;
            let _ = weak.update(cx, |this, cx| {
                this.ssh_tunnels.jobs.remove(&task_id);
                match result {
                    Ok(Ok(())) => this.queue_cloud_sync_dirty_refresh(cx),
                    _ => this.push_command_palette_toast(
                        this.i18n.t("ssh_tunnel.title"),
                        Some(this.i18n.t("ssh_tunnel.save_failed")),
                        TerminalNoticeVariant::Error,
                        cx,
                    ),
                }
                this.flush_ssh_tunnel_stops(cx);
                cx.notify();
            });
        });
        self.ssh_tunnels.jobs.insert(id, task);
        cx.notify();
    }

    pub(in crate::workspace) fn flush_ssh_tunnel_stops(&mut self, cx: &mut Context<Self>) {
        for (id, stop) in std::mem::take(&mut self.ssh_tunnels.pending_stops) {
            self.run_ssh_tunnel_stop(&id, stop, cx);
        }
    }
}
