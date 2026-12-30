// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl RemoteDesktopSessionEntity {
    /// The session must own the tunnel and its release handler before any
    /// subscriber or panel can start negotiating with the helper.
    pub fn open(
        tab_id: TabId,
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        password: Option<RemoteDesktopSecret>,
        ssh_tunnel: Option<RemoteDesktopSshTunnelLease>,
        settings_path: &std::path::Path,
        lookup: impl Fn(&str, &App) -> Option<RemoteDesktopProviderManifest> + 'static,
        window: AnyWindowHandle,
        cx: &mut App,
    ) -> Entity<Self> {
        let store = oxideterm_remote_desktop::RemoteDesktopCertificateStore::path_next_to_settings(
            settings_path,
        );
        cx.new(|cx| {
            let mut session = Self::new(
                tab_id,
                profile,
                provider,
                password,
                store,
                RemoteDesktopFrameDeliverySlot::new(),
                window,
            );
            session.use_plugin_provider(lookup);
            session.attach_tunnel(ssh_tunnel);
            session.install_release_handler(cx);
            session
        })
    }

    fn refresh_plugin_provider(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(lookup) = self.provider_lookup.as_ref() else {
            return true;
        };
        let provider = lookup(&self.provider.id, cx);
        if let Some(provider) = provider {
            self.provider = provider;
            true
        } else {
            self.reset_keys_menu();
            self.state.apply_event(RemoteDesktopHelperEvent::Status {
                status: RemoteDesktopSessionStatus::Disconnected,
                message: None,
            });
            cx.emit(RemoteDesktopSessionEvent::PluginRequired {
                protocol: self.profile.protocol,
            });
            cx.notify();
            false
        }
    }

    pub fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.audit_context.clone()
    }

    fn start_connection_audit(
        &mut self,
        action: &str,
        source: Option<oxideterm_audit::AuditSource>,
    ) {
        if action == "desktop_connect" {
            if let Some(audit) = self
                .ssh_tunnel
                .as_mut()
                .and_then(|lease| lease.connect_audit.take())
            {
                self.connect_audit = Some(audit);
                return;
            }
        }
        self.connect_audit = desktop_connection_audit(self.audit_context.as_ref(), action, source);
    }

    fn finish_connection_audit(&mut self, outcome: oxideterm_audit::AuditOutcome) {
        if let Some(audit) = self.connect_audit.take() {
            audit.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        }
    }

    pub fn observe_desktop(
        &self,
        category: oxideterm_audit::AuditCategory,
        action: &str,
        detail: &str,
        outcome: oxideterm_audit::AuditOutcome,
        bytes: Option<u64>,
    ) {
        if let Some(context) = self.audit_context.as_ref() {
            let context = context.for_request();
            let mut audit = context.operation(category, action, Some(detail));
            let authorization = if matches!(
                context.source,
                oxideterm_audit::AuditSource::Mcp | oxideterm_audit::AuditSource::Plugin
            ) {
                oxideterm_audit::AuditAuthorization::Approved
            } else {
                oxideterm_audit::AuditAuthorization::NotRequired
            };
            audit.authorization(authorization, None);
            audit.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                bytes,
            );
        }
    }
    pub fn install_release_handler(&self, cx: &mut Context<Self>) {
        cx.on_release(|session, cx| {
            // Entity destruction owns helper shutdown, but never shared SSH
            // nodes, SFTP sessions, or forwarding runtimes.
            session.cancel_automatic_reconnect();
            session.shutdown_worker();
            session.release_render_resources(None, cx);
            drop(session.ssh_tunnel.take());
            drop(session.password.take());
            session.credential_prompt_task.take();
        })
        .detach();
    }

    pub fn bind_window(&mut self, window_handle: AnyWindowHandle) {
        let window_changed = self.window_handle != window_handle;
        self.window_handle = window_handle;
        if window_changed {
            self.presentation_window = None;
            if let Some(compositor) = &self.compositor {
                compositor.release_display();
            }
            self.cursor_repaint_pending = false;
            self.reset_local_pointer();
            self.pending_viewport_resize = None;
            self.clipboard_activation = None;
            self.resize_anchor = None;
            self.suppressed_mapped_keys.clear();
            self.reset_keys_menu();
        }
        if window_changed && let Some(worker_wake) = self.worker_wake.as_ref() {
            // A wake may have targeted the old window during handoff. Store
            // one fresh permit without polling render.
            worker_wake.mark();
        }
    }

    pub(super) fn shutdown_worker(&mut self) {
        if let Some(wake) = self.worker_wake.take() {
            wake.stop();
        }
        self.compositor.take();
        self.presentation_window = None;
        self.pending_viewport_resize = None;
        self.reset_local_pointer();
        self.reset_keys_menu();
        self.reset_keyboard_input();
        self.audio_routing_lease.release();
        self.interrupt_gesture();
        self.last_synced_clipboard = None;
        self.reset_vnc_file_browser_connection();
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
        }
    }

    pub(super) fn cancel_automatic_reconnect(&mut self) {
        self.automatic_reconnect_worker_generation = None;
        self.automatic_reconnect_attempt = 0;
        drop(self.automatic_reconnect_task.take());
    }

    fn mark_connection_established(&mut self) {
        self.finish_connection_audit(oxideterm_audit::AuditOutcome::Succeeded);
        self.has_connected = true;
        self.automatic_reconnect_worker_generation = None;
        self.automatic_reconnect_attempt = 0;
        drop(self.automatic_reconnect_task.take());
    }

    pub fn set_network_availability(&mut self, network: tokio::sync::watch::Receiver<bool>) {
        self.network = Some(network);
    }

    fn begin_automatic_reconnect(
        &mut self,
        failed_generation: u64,
        trigger: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.automatic_reconnect_worker_generation == Some(failed_generation) {
            return;
        }
        let retired = self
            .worker
            .as_mut()
            .and_then(RemoteDesktopWorkerOwner::close_for_retry);
        self.shutdown_worker();
        self.public_mcp_clipboard = None;
        let replacement_frame_slot = RemoteDesktopFrameDeliverySlot::new();
        // Freeze the last presented frame and sever queued deltas from the
        // failed worker before the replacement graphics epoch starts.
        replacement_frame_slot.set_visible(self.frame_slot.is_visible());
        self.frame_slot = replacement_frame_slot;
        self.state.begin_transport_reconnect();
        let retired_images = self.state.take_retired_images();
        let retired_textures = self.state.take_retired_textures();
        let _ = self.state.take_recycled_frame_buffers();
        self.drop_images(retired_images, window, cx);
        Self::drop_textures(retired_textures, window);

        let attempt = self.automatic_reconnect_attempt;
        self.automatic_reconnect_attempt = self.automatic_reconnect_attempt.saturating_add(1);
        self.automatic_reconnect_worker_generation = Some(failed_generation);
        let delay = remote_desktop_automatic_reconnect_delay(attempt);
        tracing::info!(
            protocol = ?self.profile.protocol,
            failed_generation,
            trigger,
            attempt = self.automatic_reconnect_attempt,
            delay_ms = delay.as_millis() as u64,
            "scheduled remote desktop automatic reconnect"
        );
        let mut network = self.network.clone();
        if let Some(rx) = network.as_mut() {
            rx.borrow_and_update();
        }
        let mut listener = self
            .ssh_tunnel
            .as_ref()
            .and_then(|lease| lease.ready.clone());
        let reconnect_task = cx.spawn(async move |session, cx| {
            if let Some(rx) = network.as_mut() {
                if *rx.borrow() {
                    tokio::select! {
                        _ = Timer::after(delay) => {},
                        _ = rx.changed() => {}
                    }
                }
            } else {
                Timer::after(delay).await;
            }
            // A network transition can end backoff before the previous helper
            // finishes its protocol shutdown. Never overlap two transports.
            let ready = async {
                if let Some(retired) = retired {
                    retired.await.map_err(|_| "helper retirement")?;
                }
                // Never retry a dead loopback listener. A closed watch means
                // its owner has gone away, not that a retry is still pending.
                loop {
                    if let Some(rx) = network.as_mut() {
                        rx.wait_for(|ready| *ready)
                            .await
                            .map_err(|_| "network watch")?;
                    }
                    if let Some(rx) = listener.as_mut() {
                        rx.wait_for(|ready| *ready)
                            .await
                            .map_err(|_| "tunnel listener")?;
                    }
                    if network.as_ref().is_none_or(|rx| *rx.borrow()) {
                        break Ok::<_, &'static str>(());
                    }
                }
            }
            .await;
            if let Err(reason) = ready {
                tracing::warn!(failed_generation, reason, "remote desktop retry cancelled");
                let _ = session.update(cx, |session, cx| {
                    if session.automatic_reconnect_worker_generation == Some(failed_generation) {
                        session.automatic_reconnect_worker_generation = None;
                        session.state.apply_event(RemoteDesktopHelperEvent::Status {
                            status: RemoteDesktopSessionStatus::Disconnected,
                            message: None,
                        });
                        cx.notify();
                    }
                });
                return;
            }
            let window_handle = session
                .update(cx, |session, _cx| {
                    (session.automatic_reconnect_worker_generation == Some(failed_generation)
                        && session.worker_generation == failed_generation)
                        .then_some(session.window_handle)
                })
                .ok()
                .flatten();
            let Some(window_handle) = window_handle else {
                return;
            };
            let _ = cx.update_window(window_handle, move |_, window, cx| {
                let _ = session.update(cx, |session, cx| {
                    if session.automatic_reconnect_worker_generation != Some(failed_generation)
                        || session.worker_generation != failed_generation
                    {
                        return;
                    }
                    session.automatic_reconnect_worker_generation = None;
                    session.restart_worker_preserving_frame(
                        oxideterm_audit::AuditSource::System,
                        window,
                        cx,
                    );
                    cx.notify();
                });
            });
        });
        self.automatic_reconnect_task = Some(reconnect_task);
    }

    pub fn shutdown(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let had_worker = self.worker.is_some();
        // Invalidate queued deliveries and outstanding layout probes even
        // when shutdown interrupts the delay between two worker generations.
        self.worker_generation = next_remote_desktop_worker_generation(self.worker_generation);
        self.vnc_performance = None;
        self.state.apply_event(RemoteDesktopHelperEvent::Status {
            status: RemoteDesktopSessionStatus::Disconnected,
            message: None,
        });
        if self.connect_audit.is_some() {
            self.finish_connection_audit(oxideterm_audit::AuditOutcome::Cancelled);
        }
        self.cancel_automatic_reconnect();
        self.shutdown_worker();
        if had_worker {
            tracing::info!(protocol = ?self.profile.protocol, "remote desktop host requested shutdown");
            self.observe_desktop(
                oxideterm_audit::AuditCategory::Connection,
                "desktop_disconnect",
                "helper close requested",
                oxideterm_audit::AuditOutcome::Sent,
                None,
            );
        }
        self.public_mcp_clipboard = None;
        drop(self.ssh_tunnel.take());
        drop(self.password.take());
        self.credential_prompt_task.take();
        self.release_render_resources(window, cx);
    }

    fn release_render_resources(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        // A tab may move before its first paint in the new window. Capture
        // the actual atlas owner before retiring the frame.
        let owner = self
            .state
            .frame_renderer_window()
            .unwrap_or(self.window_handle);
        let images = self.state.take_all_images();
        let textures = self.state.take_all_textures();
        for image in images {
            cx.drop_image(image, window.as_deref_mut());
        }
        if let Some(window) = window.filter(|window| window.window_handle() == owner) {
            Self::drop_textures(textures, window);
        } else if !textures.is_empty() {
            // Plugin shutdown can run inside an update of the still-live owner.
            // Defer until it is accessible again. Destroyed windows have no atlas.
            cx.defer(move |cx| {
                let _ = owner.update(cx, |_, window, _| Self::drop_textures(textures, window));
            });
        }
    }

    fn poll_deliveries(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RemoteDesktopDeliveryOutcome {
        let drain = delivery::drain_channel(&self.delivery_rx, REMOTE_DESKTOP_DELIVERY_BUDGET);
        let mut changed = false;
        let mut intents = Vec::new();
        for delivery in drain.items {
            // A retired helper can still have events in this drain batch.
            // In particular a late Connected must not cancel a pending retry.
            if self.automatic_reconnect_worker_generation.is_some() {
                continue;
            }
            match delivery {
                RemoteDesktopWorkerDelivery::FrameReady { tab_id, generation } => {
                    debug_assert_eq!(tab_id, self.tab_id);
                    if generation != self.worker_generation || self.compositor.is_none() {
                        continue;
                    }
                    if self.ui_frame_visible && self.panel.is_some() {
                        self.request_presentation(cx);
                    } else {
                        self.take_composed_frame(generation, false, cx);
                    }
                }
                RemoteDesktopWorkerDelivery::FrameRecoveryRequired { tab_id, generation } => {
                    debug_assert_eq!(tab_id, self.tab_id);
                    if self.worker_generation != generation {
                        continue;
                    }
                    // The worker already requested the base; never issue a second request on paint.
                    self.render_diagnostics.recovery_requests =
                        self.render_diagnostics.recovery_requests.saturating_add(1);
                }
                RemoteDesktopWorkerDelivery::Event {
                    tab_id,
                    generation,
                    event,
                } => {
                    debug_assert_eq!(tab_id, self.tab_id);
                    if self.worker_generation != generation {
                        continue;
                    }
                    // Transfer completions still belong to the current tab.
                    // Only a fresh generation may resume a terminated connection.
                    if matches!(
                        self.state.status(),
                        RemoteDesktopSessionStatus::Failed
                            | RemoteDesktopSessionStatus::Disconnected
                    ) && matches!(
                        &event,
                        RemoteDesktopHelperEvent::Connected { .. }
                            | RemoteDesktopHelperEvent::Status { .. }
                            | RemoteDesktopHelperEvent::ServerCertificate { .. }
                            | RemoteDesktopHelperEvent::CredentialsRequired { .. }
                            | RemoteDesktopHelperEvent::ConnectionFailure { .. }
                    ) {
                        continue;
                    }
                    match event {
                        RemoteDesktopHelperEvent::VncPerformance { stats } => {
                            if self.profile.protocol == RemoteDesktopProtocol::Vnc
                                && self.state.status() == RemoteDesktopSessionStatus::Connected
                            {
                                let updated = self.vnc_performance.replace(stats) != Some(stats);
                                changed |= updated && self.ui_frame_visible;
                            }
                            continue;
                        }
                        RemoteDesktopHelperEvent::VideoDecodeStatus { status } => {
                            changed |= self.decode.accept(status);
                            continue;
                        }
                        RemoteDesktopHelperEvent::ServerCertificate { certificate } => {
                            self.handle_certificate(generation, certificate, cx);
                            changed = true;
                        }
                        RemoteDesktopHelperEvent::CredentialsRequired { challenge_id } => {
                            self.handle_credentials_required(generation, challenge_id);
                        }
                        RemoteDesktopHelperEvent::AudioStatus { .. } => continue,
                        RemoteDesktopHelperEvent::AudioPlaybackState {
                            active,
                            generation: audio_generation,
                        } => {
                            if active {
                                if let Some(request_tx) = self
                                    .worker
                                    .as_ref()
                                    .and_then(RemoteDesktopWorkerOwner::request_sender_cloned)
                                {
                                    self.audio_routing_lease.acquire(move || {
                                        let _ = request_tx.send(
                                            RemoteDesktopHelperRequest::AudioRoutingReady {
                                                generation: audio_generation,
                                            },
                                        );
                                    });
                                }
                            } else {
                                self.audio_routing_lease.release();
                            }
                        }
                        RemoteDesktopHelperEvent::ClipboardText { text }
                            if self.profile.session_options.clipboard.text =>
                        {
                            self.observe_desktop(
                                oxideterm_audit::AuditCategory::File,
                                "desktop_clipboard_transfer",
                                "remote_to_local text",
                                oxideterm_audit::AuditOutcome::Succeeded,
                                Some(text.len() as u64),
                            );
                            // Keep a session-scoped zeroizing copy for explicitly authorized
                            // Public MCP reads; only the active visible session may overwrite the OS clipboard.
                            self.public_mcp_clipboard = Some(RemoteDesktopPublicClipboard::Text(
                                Zeroizing::new(text.clone()),
                            ));
                            if self.ui_frame_visible && window.is_window_active() {
                                let text_hash = gpui::hash(&text);
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                self.last_synced_clipboard = Some((
                                    CLIPBOARD_KIND_TEXT,
                                    text_hash,
                                    cx.clipboard_sequence_number(),
                                ));
                            }
                            changed = true;
                        }
                        RemoteDesktopHelperEvent::ClipboardData { data }
                            if self.profile.session_options.clipboard.images =>
                        {
                            self.observe_desktop(
                                oxideterm_audit::AuditCategory::File,
                                "desktop_clipboard_transfer",
                                "remote_to_local image",
                                oxideterm_audit::AuditOutcome::Succeeded,
                                Some(data.bytes.len() as u64),
                            );
                            self.public_mcp_clipboard = Some(RemoteDesktopPublicClipboard::Image {
                                format: data.format,
                                bytes: Zeroizing::new(data.bytes.clone()),
                            });
                            if self.ui_frame_visible && window.is_window_active() {
                                let data_hash = gpui::hash(&(data.format, &data.bytes));
                                if let Some(item) = remote_desktop_clipboard_item_from_data(data) {
                                    cx.write_to_clipboard(item);
                                    self.last_synced_clipboard = Some((
                                        CLIPBOARD_KIND_IMAGE,
                                        data_hash,
                                        cx.clipboard_sequence_number(),
                                    ));
                                }
                            }
                            changed = true;
                        }
                        RemoteDesktopHelperEvent::ClipboardFilesReady { paths, .. }
                            if self.profile.session_options.clipboard.files =>
                        {
                            let path_hash = gpui::hash(&paths);
                            self.observe_desktop(
                                oxideterm_audit::AuditCategory::File,
                                "desktop_file_transfer",
                                &format!("remote_to_local files={}", paths.len()),
                                oxideterm_audit::AuditOutcome::Sent,
                                None,
                            );
                            if self.ui_frame_visible && window.is_window_active() {
                                cx.write_to_clipboard(ClipboardItem {
                                    entries: vec![ClipboardEntry::ExternalPaths(
                                        gpui::ExternalPaths(paths.into()),
                                    )],
                                });
                                self.last_synced_clipboard = Some((
                                    CLIPBOARD_KIND_FILES,
                                    path_hash,
                                    cx.clipboard_sequence_number(),
                                ));
                            }
                            changed = true;
                        }
                        RemoteDesktopHelperEvent::ClipboardTransferFailed {
                            transfer_id, ..
                        } => {
                            if let Some(audit) = self.file_audits.remove(&transfer_id) {
                                audit.finish(
                                    oxideterm_audit::AuditOutcome::Failed,
                                    oxideterm_audit::AuditEvidence::Protocol,
                                    None,
                                    None,
                                );
                            }
                            // Helper text may include remote paths or protocol
                            // details. Only a typed, content-free failure crosses
                            // into the workspace notification adapter.
                            intents.push(RemoteDesktopDeliveryIntent::ClipboardTransferFailed);
                            changed = true;
                        }
                        event @ (RemoteDesktopHelperEvent::SpiceIsoStateChanged { .. }
                        | RemoteDesktopHelperEvent::SpiceUsbDevicesUpdated { .. }
                        | RemoteDesktopHelperEvent::SpiceFileTransferProgress { .. }
                        | RemoteDesktopHelperEvent::SpiceFileTransferCompleted {
                            ..
                        }
                        | RemoteDesktopHelperEvent::SpiceFileTransferFailed { .. }) => {
                            if let Some(intent) = self.handle_spice_event(event) {
                                intents.push(intent);
                            }
                            changed = true;
                        }
                        event @ (RemoteDesktopHelperEvent::VncRemoteFilesListed { .. }
                        | RemoteDesktopHelperEvent::VncRemoteFileListFailed { .. }
                        | RemoteDesktopHelperEvent::VncFileTransferProgress { .. }
                        | RemoteDesktopHelperEvent::VncFileTransferCompleted { .. }
                        | RemoteDesktopHelperEvent::VncFileTransferFailed { .. }) => {
                            match &event {
                                RemoteDesktopHelperEvent::VncFileTransferCompleted {
                                    transfer_id,
                                    paths,
                                    skipped_files,
                                    ..
                                } => {
                                    if let Some(mut audit) = self.file_audits.remove(transfer_id) {
                                        let bytes = self
                                            .vnc_files
                                            .transfer
                                            .as_ref()
                                            .filter(|transfer| &transfer.transfer_id == transfer_id)
                                            .map(|transfer| transfer.transferred_bytes);
                                        audit.summary(&format!(
                                            "remote_to_local files={} skipped={skipped_files}",
                                            paths.len()
                                        ));
                                        audit.finish(
                                            oxideterm_audit::AuditOutcome::Succeeded,
                                            oxideterm_audit::AuditEvidence::Protocol,
                                            None,
                                            bytes,
                                        );
                                    }
                                }
                                RemoteDesktopHelperEvent::VncFileTransferFailed {
                                    transfer_id,
                                    kind,
                                } => {
                                    tracing::warn!(
                                        protocol = ?self.profile.protocol,
                                        transfer_id = %transfer_id,
                                        kind = ?kind,
                                        "VNC file transfer failed"
                                    );
                                    if let Some(audit) = self.file_audits.remove(transfer_id) {
                                        let bytes = self
                                            .vnc_files
                                            .transfer
                                            .as_ref()
                                            .filter(|transfer| &transfer.transfer_id == transfer_id)
                                            .map(|transfer| transfer.transferred_bytes);
                                        audit.finish(
                                            if *kind
                                                == RemoteDesktopFileTransferFailureKind::Canceled
                                            {
                                                oxideterm_audit::AuditOutcome::Cancelled
                                            } else {
                                                oxideterm_audit::AuditOutcome::Failed
                                            },
                                            oxideterm_audit::AuditEvidence::Protocol,
                                            None,
                                            bytes,
                                        );
                                    }
                                }
                                _ => {}
                            }
                            if let Some(intent) = self.apply_vnc_file_event(event) {
                                intents.push(intent);
                            }
                            changed = true;
                        }
                        RemoteDesktopHelperEvent::ConnectionFailure { message, category } => {
                            self.compositor.take();
                            tracing::warn!(
                                protocol = ?self.profile.protocol,
                                generation,
                                category = ?category,
                                "Remote desktop connection failed"
                            );
                            self.audio_routing_lease.release();
                            self.finish_connection_audit(oxideterm_audit::AuditOutcome::Failed);
                            if self.has_connected {
                                self.observe_desktop(
                                    oxideterm_audit::AuditCategory::Connection,
                                    "desktop_disconnect",
                                    "connection failed",
                                    oxideterm_audit::AuditOutcome::Failed,
                                    None,
                                );
                            }
                            if category == Some(RemoteDesktopErrorCategory::Authentication)
                                && self.password.is_none()
                                && self.credential_prompt_generation != Some(generation)
                            {
                                self.credential_prompt_generation = Some(generation);
                                intents.push(RemoteDesktopDeliveryIntent::CredentialsRequired {
                                    generation,
                                });
                            }
                            if remote_desktop_network_failure_allows_automatic_reconnect(
                                self.has_connected,
                                category,
                            ) {
                                self.begin_automatic_reconnect(
                                    generation,
                                    "network_failure",
                                    window,
                                    cx,
                                );
                            } else {
                                self.state.apply_event(
                                    RemoteDesktopHelperEvent::ConnectionFailure {
                                        message,
                                        category,
                                    },
                                );
                                let retired_images = self.state.take_retired_images();
                                let retired_textures = self.state.take_retired_textures();
                                self.drop_images(retired_images, window, cx);
                                Self::drop_textures(retired_textures, window);
                                if self.profile.protocol == RemoteDesktopProtocol::Rdp {
                                    self.shutdown_worker();
                                }
                            }
                            changed = true;
                        }
                        RemoteDesktopHelperEvent::Terminated { exit_code } => {
                            self.finish_connection_audit(oxideterm_audit::AuditOutcome::Failed);
                            if self.has_connected
                                && self.state.snapshot().status
                                    != RemoteDesktopSessionStatus::Disconnected
                            {
                                self.observe_desktop(
                                    oxideterm_audit::AuditCategory::Connection,
                                    "desktop_disconnect",
                                    "helper terminated",
                                    oxideterm_audit::AuditOutcome::Unknown,
                                    None,
                                );
                            }
                            self.release_pointer();
                            self.state
                                .apply_event(RemoteDesktopHelperEvent::Terminated { exit_code });
                            let retired_images = self.state.take_retired_images();
                            let retired_textures = self.state.take_retired_textures();
                            self.drop_images(retired_images, window, cx);
                            Self::drop_textures(retired_textures, window);
                            // The terminal delivery closes the current ownership
                            // epoch and transfers its bounded join to the reaper.
                            self.shutdown_worker();
                            changed = true;
                        }
                        event => {
                            let connection_established = matches!(
                                &event,
                                RemoteDesktopHelperEvent::Connected { .. }
                                    | RemoteDesktopHelperEvent::Status {
                                        status: RemoteDesktopSessionStatus::Connected,
                                        ..
                                    }
                            );
                            let disconnected = matches!(
                                &event,
                                RemoteDesktopHelperEvent::Disconnected { .. }
                                    | RemoteDesktopHelperEvent::Status {
                                        status: RemoteDesktopSessionStatus::Disconnected,
                                        ..
                                    }
                            );
                            if disconnected {
                                self.compositor.take();
                                self.release_pointer();
                                self.audio_routing_lease.release();
                                self.finish_connection_audit(oxideterm_audit::AuditOutcome::Failed);
                                if self.state.snapshot().status
                                    == RemoteDesktopSessionStatus::Connected
                                {
                                    self.observe_desktop(
                                        oxideterm_audit::AuditCategory::Connection,
                                        "desktop_disconnect",
                                        "helper disconnected",
                                        oxideterm_audit::AuditOutcome::Succeeded,
                                        None,
                                    );
                                }
                            }
                            if matches!(
                                &event,
                                RemoteDesktopHelperEvent::PointerMode {
                                    mode: RemoteDesktopPointerMode::Absolute
                                }
                            ) {
                                self.release_pointer();
                            }
                            if matches!(&event, RemoteDesktopHelperEvent::Cursor { .. }) {
                                self.relative_cursor_estimate = None;
                                self.last_absolute_move = None;
                            }
                            self.state.apply_event(event);
                            if disconnected && self.profile.protocol == RemoteDesktopProtocol::Rdp {
                                self.shutdown_worker();
                            }
                            if connection_established {
                                self.mark_connection_established();
                                if window.is_window_active() {
                                    self.sync_local_clipboard(cx);
                                }
                            }
                            let retired_images = self.state.take_retired_images();
                            let retired_textures = self.state.take_retired_textures();
                            self.drop_images(retired_images, window, cx);
                            Self::drop_textures(retired_textures, window);
                            changed = true;
                        }
                    }
                }
                RemoteDesktopWorkerDelivery::TransportFailed {
                    tab_id,
                    generation,
                    message,
                } => {
                    debug_assert_eq!(tab_id, self.tab_id);
                    if self.worker_generation != generation
                        || self.state.status() == RemoteDesktopSessionStatus::Failed
                        || (self.has_connected
                            && self.state.status() == RemoteDesktopSessionStatus::Disconnected)
                    {
                        continue;
                    }
                    tracing::warn!(
                        protocol = ?self.profile.protocol,
                        generation,
                        "Remote desktop helper transport failed"
                    );
                    self.finish_connection_audit(oxideterm_audit::AuditOutcome::Failed);
                    if self.has_connected {
                        self.observe_desktop(
                            oxideterm_audit::AuditCategory::Connection,
                            "desktop_disconnect",
                            "transport failed",
                            oxideterm_audit::AuditOutcome::Failed,
                            None,
                        );
                    }
                    if self.has_connected {
                        // A helper transport may be replaced only after this
                        // tab has proven that its profile can establish.
                        self.begin_automatic_reconnect(generation, "helper_transport", window, cx);
                    } else {
                        self.state
                            .apply_event(RemoteDesktopHelperEvent::ConnectionFailure {
                                message,
                                category: Some(RemoteDesktopErrorCategory::Unknown),
                            });
                        let retired_images = self.state.take_retired_images();
                        let retired_textures = self.state.take_retired_textures();
                        self.drop_images(retired_images, window, cx);
                        Self::drop_textures(retired_textures, window);
                        // An initial helper transport failure remains terminal;
                        // retrying an unproven profile would hide setup errors.
                        self.shutdown_worker();
                    }
                    changed = true;
                }
            }
        }

        if changed && self.state.status() != RemoteDesktopSessionStatus::Connected {
            self.vnc_performance = None;
            self.decode.menu_open = false;
            self.reset_keys_menu();
            self.suppressed_mapped_keys.clear();
        }
        // A window handoff can consume the original wake on the previous window.
        if self.compositor.as_ref().is_some_and(|c| c.has_output()) {
            self.request_presentation(cx);
        }
        RemoteDesktopDeliveryOutcome {
            changed,
            backlog_remaining: drain.outcome.backlog_remaining,
            intents,
        }
    }

    fn start_compositor(
        &mut self,
        generation: u64,
        slot: &RemoteDesktopFrameDeliverySlot,
        cx: &Context<Self>,
    ) -> RemoteDesktopWorkerWake {
        let mut wake = RemoteDesktopWorkerWake::default();
        self.compositor = Some(compositor::DesktopCompositor::start(
            self,
            generation,
            slot.clone(),
            &mut wake,
            cx,
        ));
        wake
    }

    fn take_composed_frame(&mut self, generation: u64, display_tick: bool, cx: &mut Context<Self>) {
        if let Some(result) = self
            .compositor
            .as_ref()
            .and_then(|c| c.take_latest(display_tick))
        {
            self.finish_composition(generation, result, cx);
        }
    }

    fn finish_composition(
        &mut self,
        generation: u64,
        result: crate::state::FrameComposition,
        cx: &mut Context<Self>,
    ) {
        let previous_status = self.state.status();
        let apply_stats = result.stats;
        let drained_events = apply_stats.events;
        let apply_elapsed = result.elapsed;
        let budget_hit = result.budget_hit;
        self.state.publish_composition(result);
        let status = self.state.status();
        if status == RemoteDesktopSessionStatus::Connected {
            self.mark_connection_established();
        }
        let retired_images = self.state.take_retired_images();
        let retired_textures = self.state.take_retired_textures();
        let retired_image_count = retired_images.len();
        let retired_texture_count = retired_textures.len();
        self.render_diagnostics.record_batch(
            drained_events,
            budget_hit,
            apply_elapsed,
            apply_stats,
            retired_image_count,
            retired_texture_count,
        );
        if remote_desktop_diagnostics_enabled() {
            eprintln!(
                "[oxideterm:remote-desktop-render] tab={:?} protocol={:?} provider={} resize={} clipboard_data={} gen={generation} trace={:?}->{:?} drained={drained_events} budget_hit={budget_hit} apply_us={} full={} updates={} dirty_applied={} dirty_rejected={} dirty_px={} dirty_frame_px={} pending_texture_updates={} pending_texture_bytes={} texture_updates={} textures_created={} textures_reused={} retired_images={} retired_textures={} recovery_requests={} full_update_recoveries={} totals={:?}",
                self.tab_id,
                self.profile.protocol,
                self.provider.id,
                self.provider.capabilities.resize,
                self.provider.capabilities.clipboard_data,
                apply_stats.first_trace_id,
                apply_stats.last_trace_id,
                duration_micros_u64(apply_elapsed),
                apply_stats.full_frames,
                apply_stats.frame_updates,
                apply_stats.dirty_updates_applied,
                apply_stats.dirty_updates_rejected,
                apply_stats.dirty_rect_pixels,
                apply_stats.dirty_frame_pixels,
                apply_stats.pending_texture_updates,
                apply_stats.pending_texture_upload_bytes,
                apply_stats.dirty_tiles_refreshed,
                apply_stats.frame_tiles_created,
                apply_stats.frame_tiles_reused,
                retired_image_count,
                retired_texture_count,
                self.render_diagnostics.recovery_requests,
                apply_stats.full_update_recoveries,
                self.render_diagnostics,
            );
        }
        if !retired_images.is_empty() || !retired_textures.is_empty() {
            let owner = self.window_handle;
            cx.defer(move |cx| {
                let _ = owner.update(cx, |_, window, cx| {
                    for image in retired_images {
                        cx.drop_image(image, Some(window));
                    }
                    Self::drop_textures(retired_textures, window);
                });
            });
        }
        if status != previous_status {
            cx.notify();
        }
    }

    fn request_presentation(&mut self, cx: &mut Context<Self>) {
        if !self.ui_frame_visible || self.panel.is_none() || self.presentation_window.is_some() {
            return;
        }
        self.presentation_window = Some(self.window_handle);
        self.schedule_window_event(DesktopWindowDelivery::Frame(self.worker_generation), cx);
    }

    fn schedule_presentation(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.window_handle;
        let session = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = session.update(cx, |session, cx| {
                if session.worker_generation != generation
                    || session.presentation_window != Some(owner)
                {
                    return;
                }
                session.presentation_window = None;
                let display_tick = session.ui_frame_visible && session.panel.is_some();
                session.take_composed_frame(generation, display_tick, cx);
                // Read the latest completed packet at the display tick, not the
                // packet that woke us. MCP-only observers demand no window work.
                if session.ui_frame_visible
                    && let Some(panel) = &session.panel
                {
                    App::notify(cx, panel.entity_id());
                }
            });
        });
    }

    fn start_worker(
        &mut self,
        initial_request_size: RemoteDesktopSize,
        initial_viewport_size: Option<RemoteDesktopSize>,
        scale_factor: Option<u32>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.worker.is_some() {
            return false;
        }
        if !self.refresh_plugin_provider(cx) {
            return false;
        }
        self.start_connection_audit("desktop_connect", None);
        let initial_request_size = self.initial_display_size(initial_request_size);
        let profile = self.worker_profile();
        let provider = self.provider.clone();
        let password_available = self.password.is_some();
        let frame_slot = self.frame_slot.clone();
        let delivery_tx = self.delivery_tx.clone();
        let generation = next_remote_desktop_worker_generation(self.worker_generation);
        let worker_wake = self.start_compositor(generation, &frame_slot, cx);
        let monitor_layout = remote_desktop_monitor_layout(&profile, cx);
        let worker = RemoteDesktopWorkerOwner::spawn(
            self.tab_id,
            generation,
            profile,
            provider,
            password_available,
            frame_slot,
            worker_wake.clone(),
            initial_request_size,
            scale_factor,
            monitor_layout.clone(),
            delivery_tx,
        );

        self.worker = Some(worker);
        let previous_worker_wake = self.worker_wake.replace(worker_wake.clone());
        self.worker_generation = generation;
        self.vnc_performance = None;
        self.certificate_challenge = None;
        self.last_viewport_size = initial_viewport_size;
        self.last_sent_resize = None;
        self.last_viewport_scale_factor = scale_factor;
        self.last_monitor_layout = monitor_layout;
        self.reset_keyboard_input();
        self.wheel_pixel_remainder = remote_desktop_empty_wheel_delta();
        self.state.apply_event(RemoteDesktopHelperEvent::Status {
            status: RemoteDesktopSessionStatus::Connecting,
            message: None,
        });
        if let Some(previous_worker_wake) = previous_worker_wake {
            previous_worker_wake.stop();
        }
        // Store the generation before consuming a wake emitted during startup.
        self.schedule_worker_wake(generation, worker_wake, cx);
        true
    }

    pub(super) fn restart_worker_preserving_frame(
        &mut self,
        source: oxideterm_audit::AuditSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.refresh_plugin_provider(cx) {
            return;
        }
        tracing::info!(
            protocol = ?self.profile.protocol,
            previous_generation = self.worker_generation,
            ?source,
            "restarting remote desktop helper"
        );
        self.start_connection_audit("desktop_reconnect", Some(source));
        let (initial_request_size, initial_viewport_size) =
            initial_remote_desktop_sizes_for_session(self);
        let initial_request_size = self.initial_display_size(initial_request_size);
        let profile = self.worker_profile();
        let provider = self.provider.clone();
        let password_available = self.password.is_some();
        let generation = next_remote_desktop_worker_generation(self.worker_generation);
        let scale_factor = self.last_viewport_scale_factor;
        self.shutdown_worker();

        let frame_slot = RemoteDesktopFrameDeliverySlot::new();
        // Helper replacement preserves presentation visibility independently
        // from the worker lifetime.
        frame_slot.set_visible(self.frame_slot.is_visible());
        let worker_wake = self.start_compositor(generation, &frame_slot, cx);
        let monitor_layout = remote_desktop_monitor_layout(&profile, cx);
        let worker = RemoteDesktopWorkerOwner::spawn(
            self.tab_id,
            generation,
            profile,
            provider,
            password_available,
            frame_slot.clone(),
            worker_wake.clone(),
            initial_request_size,
            scale_factor,
            monitor_layout.clone(),
            self.delivery_tx.clone(),
        );
        self.worker_wake = Some(worker_wake.clone());
        // Automatic transport recovery keeps the last complete frame but starts
        // the replacement helper with a fresh graphics epoch.
        self.state.begin_transport_reconnect();
        let old_images = self.state.take_retired_images();
        let old_textures = self.state.take_retired_textures();
        self.frame_slot = frame_slot;
        self.worker = Some(worker);
        self.worker_generation = generation;
        self.vnc_performance = None;
        self.certificate_challenge = None;
        self.last_viewport_size = initial_viewport_size;
        self.last_sent_resize = None;
        self.last_viewport_scale_factor = scale_factor;
        self.last_monitor_layout = monitor_layout;
        self.pending_viewport_resize = None;
        self.reset_local_pointer();
        self.wheel_pixel_remainder = remote_desktop_empty_wheel_delta();
        self.drop_images(old_images, window, cx);
        Self::drop_textures(old_textures, window);
        self.schedule_worker_wake(generation, worker_wake, cx);
    }

    pub(super) fn sync_monitor_layout(&mut self, cx: &mut Context<Self>) {
        if !self.profile.session_options.display.use_all_monitors
            || !self.provider.capabilities.multi_monitor
        {
            return;
        }
        let layout = remote_desktop_monitor_layout(&self.profile, cx);
        self.apply_monitor_layout(layout, cx);
    }

    pub(super) fn uses_monitor_layout(&self) -> bool {
        self.profile.session_options.display.use_all_monitors
            && self.provider.capabilities.multi_monitor
            && self.last_monitor_layout.monitors.len() > 1
    }

    fn initial_display_size(&mut self, fallback: RemoteDesktopSize) -> RemoteDesktopSize {
        if let Some(size) = self
            .profile
            .session_options
            .display
            .effective_default_resolution(self.profile.protocol)
        {
            // Like a manual preset, this is already in physical pixels and must survive layout.
            self.follow_window_size = false;
            return self.single_display_size(size);
        }
        self.single_display_size(fallback)
    }

    fn single_display_size(&self, size: RemoteDesktopSize) -> RemoteDesktopSize {
        let mut size = RemoteDesktopSize::clamped(size.width, size.height);
        if self.profile.protocol == RemoteDesktopProtocol::Rdp {
            // Compare and remember the actual physical canvas requested from
            // RDP, not the unrounded logical viewport used for pointer input.
            size.width &= !1;
            size.height = size.height.max(RemoteDesktopSize::MIN_WIDTH) & !1;
        }
        size
    }

    fn apply_monitor_layout(&mut self, layout: RemoteDesktopMonitorLayout, cx: &mut Context<Self>) {
        // A transient empty topology during hotplug must not erase the last usable desktop.
        if layout.monitors.is_empty() {
            return;
        }
        if layout == self.last_monitor_layout {
            return;
        }
        self.pending_viewport_resize = None;
        self.last_sent_resize = None;
        let mut requested = layout.clone();
        if requested.monitors.len() == 1 {
            let Some(viewport) = self.geometry.viewport_size().or(self.last_viewport_size) else {
                return;
            };
            let size = remote_desktop_requested_size_for_viewport(
                viewport,
                self.last_viewport_scale_factor,
            );
            let size = self.single_display_size(size);
            let monitor = &mut requested.monitors[0];
            monitor.width = size.width.clamp(
                RemoteDesktopSize::MIN_WIDTH,
                RemoteDesktopSize::MAX_DIMENSION,
            ) & !1;
            monitor.height = size.height.clamp(
                RemoteDesktopSize::MIN_WIDTH,
                RemoteDesktopSize::MAX_DIMENSION,
            );
            monitor.left = 0;
            monitor.top = 0;
            monitor.primary = true;
            monitor.desktop_scale_factor = self.last_viewport_scale_factor.unwrap_or(100);
            monitor.physical_width_mm = None;
            monitor.physical_height_mm = None;
            monitor.orientation = if monitor.width >= monitor.height {
                RemoteDesktopMonitorOrientation::Landscape
            } else {
                RemoteDesktopMonitorOrientation::Portrait
            };
        }
        if let Some(worker) = self.worker.as_ref() {
            worker.send(RemoteDesktopHelperRequest::UpdateDisplayLayout { layout: requested });
        }
        self.last_monitor_layout = layout;
        cx.notify();
    }

    pub(super) fn resize_capability(&self) -> NegotiatedCapabilityStatus {
        self.state
            .capabilities()
            .map(|capabilities| capabilities.resize)
            .unwrap_or(NegotiatedCapabilityStatus::Unknown)
    }

    fn send_resize_immediately(
        &mut self,
        size: RemoteDesktopSize,
        scale_factor: Option<u32>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.uses_monitor_layout()
            || self.state.status() != RemoteDesktopSessionStatus::Connected
            || !self.resize_capability().is_supported()
        {
            return false;
        }
        let Some(worker) = self.worker.as_ref() else {
            return false;
        };
        let size = self.single_display_size(size);
        let resize_request = RemoteDesktopResizeRequestState { size, scale_factor };

        // Explicit actions cancel any pending layout debounce and cross the
        // existing session-owned helper channel without changing its lifetime.
        self.pending_viewport_resize = None;
        self.last_sent_resize = Some(resize_request);
        self.state.mark_resize_requested(size);
        worker.send(RemoteDesktopHelperRequest::Resize { size, scale_factor });
        cx.notify();
        true
    }

    pub(super) fn fit_current_viewport_immediately(
        &mut self,
        scale_factor: u32,
        cx: &mut Context<Self>,
    ) -> bool {
        self.last_viewport_scale_factor = Some(scale_factor);
        let Some(viewport_size) = self.geometry.viewport_size() else {
            return false;
        };
        let viewport_size = RemoteDesktopSize::clamped(viewport_size.width, viewport_size.height);
        self.last_viewport_size = Some(viewport_size);
        let request_size = remote_desktop_requested_size_for_viewport(
            viewport_size,
            self.last_viewport_scale_factor,
        );
        self.send_resize_immediately(request_size, self.last_viewport_scale_factor, cx)
    }

    pub(super) fn set_follow_window_size(
        &mut self,
        enabled: bool,
        scale_factor: u32,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.uses_monitor_layout() || self.follow_window_size == enabled {
            return false;
        }
        self.follow_window_size = enabled;
        self.pending_viewport_resize = None;
        if enabled {
            self.fit_current_viewport_immediately(scale_factor, cx);
        }
        true
    }

    pub(super) fn request_preset_size(
        &mut self,
        size: RemoteDesktopSize,
        scale_factor: u32,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.uses_monitor_layout() {
            return false;
        }
        // A fixed preset and automatic viewport following are mutually
        // exclusive; otherwise the next local layout pass would overwrite it.
        self.follow_window_size = false;
        self.last_viewport_scale_factor = Some(scale_factor);
        self.send_resize_immediately(size, Some(scale_factor), cx)
    }

    pub(super) fn schedule_viewport_resize(
        &mut self,
        scale_factor: Option<u32>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(scale_factor) = scale_factor {
            // Layout is measured after render; keep the first physical scale
            // before deciding whether the helper can start.
            self.last_viewport_scale_factor = Some(scale_factor);
        }
        let snapshot = self.state.presentation();
        let status = snapshot.status;
        let Some(viewport_size) = self.geometry.viewport_size() else {
            return false;
        };
        let viewport_size = RemoteDesktopSize::clamped(viewport_size.width, viewport_size.height);
        let request_size = remote_desktop_requested_size_for_viewport(
            viewport_size,
            self.last_viewport_scale_factor,
        );
        if self.worker.is_none() {
            if self.automatic_reconnect_worker_generation.is_some() {
                return false;
            }
            if self.last_viewport_scale_factor.is_none() {
                return false;
            }
            if matches!(
                status,
                RemoteDesktopSessionStatus::Idle
                    | RemoteDesktopSessionStatus::Connecting
                    | RemoteDesktopSessionStatus::Reconnecting
            ) {
                return self.start_worker(
                    request_size,
                    Some(viewport_size),
                    self.last_viewport_scale_factor,
                    cx,
                );
            }
            return false;
        }
        if status != RemoteDesktopSessionStatus::Connected {
            return false;
        }
        if self.uses_monitor_layout() || !self.follow_window_size {
            return false;
        }
        let request_size = self.single_display_size(request_size);
        let resize_request = RemoteDesktopResizeRequestState {
            size: request_size,
            scale_factor: self.last_viewport_scale_factor,
        };
        if let Some((scheduled, _)) = &self.pending_viewport_resize {
            if *scheduled == resize_request {
                return false;
            }
            self.pending_viewport_resize = None;
        }
        let should_send_resize = remote_desktop_resize_request_needed_for_capability(
            self.resize_capability().is_supported(),
            snapshot.size,
            snapshot.pending_resize,
            self.last_viewport_size,
            self.last_sent_resize,
            viewport_size,
            request_size,
            self.last_viewport_scale_factor,
        );
        if Some(viewport_size) == self.last_viewport_size && !should_send_resize {
            return false;
        }
        self.last_viewport_size = Some(viewport_size);
        if !should_send_resize {
            return false;
        }

        let generation = self.worker_generation;
        let deadline = cx
            .background_executor()
            .timer(REMOTE_DESKTOP_RESIZE_DEBOUNCE);
        let task = cx.spawn(async move |session, cx| {
            deadline.await;
            let _ = session.update(cx, |session, cx| {
                if session.worker_generation != generation || !session.follow_window_size {
                    return;
                }
                session.pending_viewport_resize = None;
                session.send_resize_immediately(
                    resize_request.size,
                    resize_request.scale_factor,
                    cx,
                );
            });
        });
        self.pending_viewport_resize = Some((resize_request, task));
        false
    }

    pub fn schedule_initial_layout_probe(
        &mut self,
        initial_scale_factor: u32,
        cx: &mut Context<Self>,
    ) {
        self.last_viewport_scale_factor = Some(initial_scale_factor);
        if self.schedule_viewport_resize(None, cx) {
            cx.notify();
        }
        if self.worker.is_some() {
            return;
        }

        cx.spawn(async move |session, cx| {
            for _ in 0..REMOTE_DESKTOP_INITIAL_LAYOUT_PROBE_TICKS {
                Timer::after(REMOTE_DESKTOP_INITIAL_LAYOUT_PROBE_INTERVAL).await;
                let done = session
                    .update(cx, |session, cx| {
                        if session.worker.is_some() || session.worker_generation != 0 {
                            return true;
                        }
                        // The worker must start from the measured viewport even
                        // before it has any delivery capable of waking the UI.
                        if session.schedule_viewport_resize(None, cx) {
                            cx.notify();
                        }
                        session.worker.is_some()
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    /// Batch-opened tabs stay in the background until activation, but the
    /// helper only launches once a viewport is measured. Seed the default
    /// initial size so the layout probe can start the helper without a first
    /// render. Only sessions following the window resize to the real viewport.
    pub fn seed_background_initial_viewport(&mut self, cx: &mut Context<Self>) {
        if self.geometry.viewport_size().is_none()
            && let Some(scale_factor) = self.last_viewport_scale_factor
        {
            self.geometry
                .update(None, None, Some(default_remote_desktop_initial_size()), 1.0);
            if self.schedule_viewport_resize(Some(scale_factor), cx) {
                cx.notify();
            }
        }
    }

    pub(super) fn schedule_window_event(
        &self,
        event: DesktopWindowDelivery,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |session, cx| {
            let generation = match event {
                DesktopWindowDelivery::Mailbox(generation)
                | DesktopWindowDelivery::Frame(generation) => generation,
            };
            let window_handle = session
                .update(cx, |session, _cx| {
                    (session.worker_generation == generation).then_some(session.window_handle)
                })
                .ok()
                .flatten();
            let Some(window_handle) = window_handle else {
                return;
            };

            let _ = cx.update_window(window_handle, move |_, window, cx| {
                let _ = session.update(cx, |session, cx| {
                    if session.worker_generation != generation {
                        return;
                    }
                    match event {
                        DesktopWindowDelivery::Mailbox(_) => {
                            let outcome = session.poll_deliveries(window, cx);
                            if outcome.changed {
                                cx.notify();
                            }
                            for intent in outcome.intents {
                                match intent {
                                    RemoteDesktopDeliveryIntent::CredentialsRequired {
                                        generation,
                                    } => {
                                        cx.emit(RemoteDesktopSessionEvent::CredentialsRequired {
                                            generation,
                                        });
                                    }
                                    RemoteDesktopDeliveryIntent::ClipboardTransferFailed => {
                                        cx.emit(RemoteDesktopSessionEvent::ClipboardTransferFailed);
                                    }
                                    RemoteDesktopDeliveryIntent::VncFileTransferCompleted => {
                                        cx.emit(
                                            RemoteDesktopSessionEvent::VncFileTransferCompleted,
                                        );
                                    }
                                    RemoteDesktopDeliveryIntent::VncFileTransferFailed(kind) => {
                                        cx.emit(RemoteDesktopSessionEvent::VncFileTransferFailed(
                                            kind,
                                        ));
                                    }
                                }
                            }
                            if outcome.backlog_remaining
                                && let Some(worker_wake) = session.worker_wake.as_ref()
                            {
                                worker_wake.mark();
                            }
                        }
                        DesktopWindowDelivery::Frame(_) => {
                            session.schedule_presentation(generation, window, cx);
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn drop_images(
        &self,
        images: Vec<Arc<gpui::RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for image in images {
            // Dynamic remote tiles remain in the sprite atlas until explicitly released.
            cx.drop_image(image, Some(window));
        }
    }

    fn drop_textures(textures: Vec<Arc<gpui::DynamicTexture>>, window: &mut Window) {
        for texture in textures {
            let _ = window.drop_dynamic_texture(texture);
        }
    }

    pub fn set_frame_visibility(&mut self, visible: bool, cx: &mut Context<Self>) {
        let became_visible = visible && !self.ui_frame_visible;
        self.ui_frame_visible = visible;
        if became_visible
            && (self.state.frame_size().is_some()
                || self.compositor.as_ref().is_some_and(|c| c.has_output()))
        {
            self.request_presentation(cx);
        }
        if !visible {
            self.clipboard_activation = None;
        }
        self.apply_frame_visibility(cx);
        if !visible && self.presentation_window.take().is_some() {
            // A hidden window may never tick. Consume its outstanding notice
            // now so a later MCP-only size or epoch change can wake us.
            self.take_composed_frame(self.worker_generation, false, cx);
        }
    }

    pub(super) fn apply_frame_visibility(&mut self, _cx: &mut Context<Self>) {
        let effective_visible = self.ui_frame_visible || self.public_mcp_frame_observers > 0;
        let visibility_changed = self.frame_slot.is_visible() != effective_visible;
        let recovery_required = self.frame_slot.set_visible(effective_visible);
        if recovery_required
            && let Some(request_tx) = self
                .worker
                .as_ref()
                .and_then(RemoteDesktopWorkerOwner::request_sender)
        {
            // The worker remains alive while hidden; request one base frame so
            // sparse deltas do not become an unbounded off-screen history.
            let _ = request_tx.send(RemoteDesktopHelperRequest::RequestFrame);
        }
        if let Some(compositor) = &self.compositor {
            compositor.set_visible(
                self.ui_frame_visible,
                effective_visible && visibility_changed,
            );
        }
    }
}

fn remote_desktop_monitor_layout(
    profile: &RemoteDesktopConnectionProfile,
    cx: &App,
) -> RemoteDesktopMonitorLayout {
    if !profile.session_options.display.use_all_monitors {
        return RemoteDesktopMonitorLayout::default();
    }

    let displays = cx.displays();
    let primary_id = cx
        .primary_display()
        .map(|display| display.id())
        .or_else(|| {
            displays
                .iter()
                .find(|display| {
                    let bounds = display.physical_bounds();
                    i32::from(bounds.origin.x) == 0 && i32::from(bounds.origin.y) == 0
                })
                .map(|display| display.id())
        })
        .or_else(|| displays.first().map(|display| display.id()));
    let Some(primary_id) = primary_id else {
        return RemoteDesktopMonitorLayout::default();
    };
    let Some(primary_bounds) = displays
        .iter()
        .find(|display| display.id() == primary_id)
        .map(|display| display.physical_bounds())
    else {
        return RemoteDesktopMonitorLayout::default();
    };
    let primary_left = i32::from(primary_bounds.origin.x);
    let primary_top = i32::from(primary_bounds.origin.y);

    let mut monitors = displays
        .into_iter()
        .filter_map(|display| {
            let bounds = display.physical_bounds();
            let width = u32::try_from(i32::from(bounds.size.width)).ok()?;
            let height = u32::try_from(i32::from(bounds.size.height)).ok()?;
            if width < 200 || height < 200 {
                return None;
            }
            let width = width.min(8192) & !1;
            let height = height.min(8192);
            let primary = display.id() == primary_id;
            let desktop_scale_factor = remote_desktop_monitor_scale_percent(display.scale_factor());
            let device_scale_factor = match desktop_scale_factor {
                0..=120 => 100,
                121..=160 => 140,
                _ => 180,
            };

            Some(RemoteDesktopMonitor {
                stable_id: display
                    .uuid()
                    .map(|uuid| uuid.to_string())
                    .unwrap_or_else(|_| format!("display-{}", u64::from(display.id()))),
                left: i32::from(bounds.origin.x).saturating_sub(primary_left),
                top: i32::from(bounds.origin.y).saturating_sub(primary_top),
                width,
                height,
                primary,
                desktop_scale_factor,
                device_scale_factor,
                physical_width_mm: None,
                physical_height_mm: None,
                orientation: if width >= height {
                    RemoteDesktopMonitorOrientation::Landscape
                } else {
                    RemoteDesktopMonitorOrientation::Portrait
                },
            })
        })
        .collect::<Vec<_>>();
    monitors.sort_by_key(|monitor| (!monitor.primary, monitor.top, monitor.left));

    RemoteDesktopMonitorLayout { monitors }
}

#[cfg(test)]
mod tests;
