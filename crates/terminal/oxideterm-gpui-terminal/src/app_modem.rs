use crate::modem_worker::ModemFailure;
use oxideterm_modem_transfer::{DetectedModemProtocol, ModemTransfer, ModemTransferDirection};
use oxideterm_terminal::TerminalModemTransferRequest;

const MODEM_COMPLETION_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

impl TerminalPane {
    pub(crate) fn modem_transfer_active(&self) -> bool {
        self.modem_prompt_active || self.modem_transfer.is_some()
    }

    pub fn can_start_manual_kermit_transfer(&self) -> bool {
        matches!(
            self.session_kind,
            TerminalSessionKind::SshPty | TerminalSessionKind::Serial
        ) && !self.terminal_exited
            && !self.modem_transfer_active()
    }

    pub fn start_manual_kermit_upload(&mut self, cx: &mut Context<Self>) {
        if self.can_start_manual_kermit_transfer() {
            self.start_manual_modem_transfer(
                DetectedModemProtocol::Kermit,
                ModemTransferDirection::Upload,
                cx,
            );
        }
    }

    pub fn start_manual_kermit_receive(&mut self, cx: &mut Context<Self>) {
        if self.can_start_manual_kermit_transfer() {
            self.start_manual_modem_transfer(
                DetectedModemProtocol::Kermit,
                ModemTransferDirection::Download,
                cx,
            );
        }
    }

    fn start_manual_modem_transfer(
        &mut self,
        protocol: DetectedModemProtocol,
        direction: ModemTransferDirection,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_drop_fallback_state();
        let request = TerminalModemTransferRequest::new(protocol, direction);
        let result = self.terminal.lock().begin_modem_transfer(request.clone());
        match result {
            Ok(Some(transfer)) => self.handle_modem_transfer_prompt(
                request,
                transfer,
                oxideterm_audit::AuditSource::User,
                cx,
            ),
            Ok(None) => {}
            Err(_) => {
                if let Some(mut context) = self.terminal.lock().audit_context() {
                    context.source = oxideterm_audit::AuditSource::User;
                    context
                        .operation(
                            oxideterm_audit::AuditCategory::File,
                            "file_transfer",
                            Some(&format!("protocol={protocol:?}; direction={direction:?}")),
                        )
                        .finish(
                            oxideterm_audit::AuditOutcome::Failed,
                            oxideterm_audit::AuditEvidence::Lifecycle,
                            None,
                            None,
                        );
                }
                self.manual_modem_transfer_failed(cx);
            }
        }
    }

    fn manual_modem_transfer_failed(&mut self, cx: &mut Context<Self>) {
        self.emit_trzsz_notice(
            self.preferences.trzsz_labels.failed_title.clone(),
            None,
            TerminalNoticeVariant::Error,
        );
        cx.notify();
    }

    fn handle_modem_transfer_prompt(
        &mut self,
        request: TerminalModemTransferRequest,
        transfer: ModemTransfer,
        source: oxideterm_audit::AuditSource,
        cx: &mut Context<Self>,
    ) {
        if self.modem_prompt_active {
            transfer.stop();
            return;
        }

        self.modem_transfer_generation = self.modem_transfer_generation.wrapping_add(1);
        let generation = self.modem_transfer_generation;
        let auto_detected = source == oxideterm_audit::AuditSource::System;
        self.modem_prompt_active = true;
        self.modem_connection_lost = false;
        self.modem_audit_connection_lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.modem_transfer = Some(transfer.clone());
        // Expose transfer status and cancellation immediately during file selection
        // and handshake negotiation instead of waiting for the first payload byte.
        self.modem_progress = Some(ModemProgressState {
            file_name: None,
            transferred_text: format_modem_bytes(0),
            total_text: None,
            percent: None,
        });
        let preselected_drop_path = self.consume_pending_drop_upload_for_modem(&request, source);
        let audit_source = if preselected_drop_path.is_some() {
            oxideterm_audit::AuditSource::User
        } else {
            source
        };
        let audit_detail = if preselected_drop_path.is_some() {
            format!(
                "protocol={:?}; direction={:?}; selection=drop",
                request.protocol, request.direction
            )
        } else {
            format!(
                "protocol={:?}; direction={:?}",
                request.protocol, request.direction
            )
        };
        let audit = self.terminal.lock().audit_context().map(|mut context| {
            context.source = audit_source;
            context.operation(
                oxideterm_audit::AuditCategory::File,
                "file_transfer",
                Some(&audit_detail),
            )
        });
        self.modem_audit_operation_id = audit
            .as_ref()
            .and_then(|operation| operation.id().map(str::to_owned));

        let mut kermit =
            crate::modem_worker::KermitOptions::from_settings(&self.preferences.kermit);
        kermit.config.streaming &= self.session_kind == TerminalSessionKind::SshPty;
        if let Some(serial) = &self.serial_session_config {
            kermit.config.baud_rate = Some(serial.baud_rate);
            kermit.config.seven_bit = serial.data_bits == 7;
        }
        let choose_tree = request.protocol == DetectedModemProtocol::Kermit
            && request.profile != oxideterm_modem_transfer::ModemTransferProfile::UbootLoadb
            && kermit.config.recursive;
        let receiver = if preselected_drop_path.is_some() {
            None
        } else {
            Some(match request.direction {
                ModemTransferDirection::Upload => cx.prompt_for_paths(PathPromptOptions {
                    files: !choose_tree,
                    directories: choose_tree,
                    multiple: request.allows_multiple_upload_files(),
                    prompt: Some(SharedString::from(
                        self.preferences
                            .trzsz_labels
                            .select_upload_files_title
                            .clone(),
                    )),
                }),
                ModemTransferDirection::Download => cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(SharedString::from(
                        self.preferences
                            .trzsz_labels
                            .select_download_directory_title
                            .clone(),
                    )),
                }),
            })
        };

        let connection_lost = self.modem_audit_connection_lost.clone();
        let cancel_context = self.terminal.lock().audit_context();
        let audit_parent_id = self.modem_audit_operation_id.clone();
        // Both manual and detected transfers capture the setting before the worker starts.
        let xmodem_block_size = self.preferences.xmodem_block_size;
        cx.spawn(async move |weak, cx| {
            let selection = if let Some(path) = preselected_drop_path {
                ModemPromptSelection::UploadFiles(vec![path])
            } else if let Some(receiver) = receiver {
                match receiver.await {
                    Ok(Ok(Some(paths))) => match request.direction {
                        ModemTransferDirection::Upload => ModemPromptSelection::UploadFiles(paths),
                        ModemTransferDirection::Download => paths
                            .into_iter()
                            .next()
                            .map(ModemPromptSelection::DownloadRoot)
                            .unwrap_or(ModemPromptSelection::Cancelled),
                    },
                    _ => ModemPromptSelection::Cancelled,
                }
            } else {
                ModemPromptSelection::Cancelled
            };
            // A cancel or disconnect while the native chooser was open already
            // detached this generation; ignore any late chooser resolution.
            let still_current = weak
                .update(cx, |this, _cx| {
                    this.modem_transfer_generation == generation
                        && this.modem_prompt_active
                        && !this.modem_connection_lost
                        && !transfer.is_stopped()
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }
            if matches!(&selection, ModemPromptSelection::Cancelled)
                && !connection_lost.load(std::sync::atomic::Ordering::Acquire)
                && let Some(mut context) = cancel_context
            {
                context.source = oxideterm_audit::AuditSource::User;
                context.parent_id = audit_parent_id;
                context
                    .operation(
                        oxideterm_audit::AuditCategory::File,
                        "file_transfer_cancel",
                        Some("file_selection_cancelled"),
                    )
                    .finish(
                        oxideterm_audit::AuditOutcome::CancelRequested,
                        oxideterm_audit::AuditEvidence::Request,
                        None,
                        None,
                    );
            }

            let (event_tx, event_rx) = std::sync::mpsc::channel();
            let transfer_status = transfer.clone();
            let mut worker_handle = Some(std::thread::spawn(move || {
                run_modem_worker_job(
                    ModemWorkerJob {
                        auto_detected,
                        kermit,
                        transfer,
                        request,
                        selection,
                        xmodem_block_size,
                        audit,
                        connection_lost,
                        payload_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                        completed_files: None,
                    },
                    event_tx,
                );
            }));
            if weak
                .update(cx, |this, _cx| {
                    if this.modem_transfer_generation != generation {
                        return false;
                    }
                    // The pane owns only this transfer worker; the shared SSH
                    // connection remains owned by the node/session registry.
                    this.modem_worker = worker_handle.take();
                    true
                })
                .ok()
                != Some(true)
            {
                transfer_status.stop();
                if let Some(worker_handle) = worker_handle.take() {
                    let _ = worker_handle.join();
                }
                return;
            }

            let mut pending_completion = None;
            let mut drain_deadline: Option<Instant> = None;
            loop {
                if pending_completion.is_some() {
                    let timed_out =
                        drain_deadline.is_some_and(|deadline| Instant::now() >= deadline);
                    let writes_drained = match weak.update(cx, |this, cx| {
                        this.terminal.lock().read_pending();
                        cx.notify();
                        this.modem_transfer_generation != generation
                            || this.modem_connection_lost
                            || timed_out
                            || transfer_status.server_writes_drained()
                    }) {
                        Ok(writes_drained) => writes_drained,
                        Err(_) => {
                            transfer_status.stop();
                            break;
                        }
                    };
                    if writes_drained {
                        let event = pending_completion.take().expect("modem completion event");
                        let worker_handle = weak
                            .update(cx, |this, cx| {
                                if this.modem_transfer_generation != generation {
                                    return None;
                                }
                                let _ = this.handle_modem_worker_event(event, cx);
                                this.terminal.lock().finish_modem_transfer();
                                this.modem_prompt_active = false;
                                this.modem_audit_operation_id = None;
                                this.modem_connection_lost = false;
                                this.modem_progress = None;
                                this.modem_transfer = None;
                                cx.notify();
                                this.modem_worker.take()
                            })
                            .ok()
                            .flatten();
                        if let Some(worker_handle) = worker_handle {
                            let _ = worker_handle.join();
                        }
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                    continue;
                }

                match event_rx.try_recv() {
                    Ok(ModemWorkerEvent::Progress(progress)) => {
                        if weak
                            .update(cx, |this, cx| {
                                if this.modem_transfer_generation == generation {
                                    this.update_modem_progress(progress);
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            transfer_status.stop();
                            break;
                        }
                    }
                    Ok(event) => {
                        pending_completion = Some(event);
                        drain_deadline = Some(Instant::now() + MODEM_COMPLETION_DRAIN_TIMEOUT);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        let _ = weak.update(cx, |this, cx| {
                            this.terminal.lock().read_pending();
                            cx.notify();
                        });
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        transfer_status.stop();
                        pending_completion =
                            Some(ModemWorkerEvent::Failed(ModemFailure::WorkerStopped));
                        drain_deadline = Some(Instant::now() + MODEM_COMPLETION_DRAIN_TIMEOUT);
                    }
                }
            }
        })
        .detach();
    }

    fn handle_modem_worker_event(
        &mut self,
        event: ModemWorkerEvent,
        _cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ModemWorkerEvent::Progress(progress) => {
                self.update_modem_progress(progress);
                false
            }
            ModemWorkerEvent::Completed => {
                if !self.modem_connection_lost {
                    self.emit_trzsz_notice(
                        self.preferences.trzsz_labels.completed_title.clone(),
                        None,
                        TerminalNoticeVariant::Success,
                    );
                }
                true
            }
            ModemWorkerEvent::Cancelled => {
                if !self.modem_connection_lost {
                    self.emit_trzsz_notice(
                        self.preferences.trzsz_labels.cancelled_title.clone(),
                        None,
                        TerminalNoticeVariant::Warning,
                    );
                }
                true
            }
            ModemWorkerEvent::Failed(reason) => {
                if !self.modem_connection_lost {
                    let labels = &self.preferences.modem_labels;
                    let detail = match reason {
                        ModemFailure::Timeout => &labels.timeout,
                        ModemFailure::Protocol => &labels.protocol_error,
                        ModemFailure::FileIo => &labels.file_error,
                        ModemFailure::FileTooLarge => &labels.file_too_large,
                        ModemFailure::BufferOverflow => &labels.buffer_overflow,
                        ModemFailure::RemoteSkipped => &labels.remote_skipped,
                        ModemFailure::WorkerStopped => &labels.worker_stopped,
                    }
                    .clone();
                    self.emit_trzsz_notice(
                        self.preferences.trzsz_labels.failed_title.clone(),
                        Some(detail),
                        TerminalNoticeVariant::Error,
                    );
                }
                true
            }
        }
    }

    fn update_modem_progress(&mut self, progress: ModemWorkerProgress) {
        let percent = progress.total_bytes.and_then(|total| {
            (total > 0).then(|| {
                ((progress.transferred_bytes as f32 / total as f32) * 100.0).clamp(0.0, 100.0)
            })
        });
        self.modem_progress = Some(ModemProgressState {
            file_name: progress.file_name,
            transferred_text: format_modem_bytes(progress.transferred_bytes),
            total_text: progress.total_bytes.map(format_modem_bytes),
            percent,
        });
    }

    fn cancel_active_modem_transfer(&mut self, cx: &mut Context<Self>) {
        if !self.modem_prompt_active {
            return;
        }
        if let Some(transfer) = &self.modem_transfer {
            if let Some(mut context) = self.terminal.lock().audit_context() {
                context.source = oxideterm_audit::AuditSource::User;
                context.parent_id = self.modem_audit_operation_id.clone();
                context
                    .operation(
                        oxideterm_audit::AuditCategory::File,
                        "file_transfer_cancel",
                        None,
                    )
                    .finish(
                        oxideterm_audit::AuditOutcome::CancelRequested,
                        oxideterm_audit::AuditEvidence::Request,
                        None,
                        None,
                    );
            }
            transfer.stop();
        }
        {
            let mut terminal = self.terminal.lock();
            terminal.interrupt_modem_transfer();
            terminal.read_pending();
            if self.modem_worker.is_none() {
                // Cancelled while the native file chooser was still open: detach
                // immediately so the terminal recovers without waiting on the dialog.
                terminal.finish_modem_transfer();
            }
        }
        self.modem_progress = None;
        if self.modem_worker.is_none() {
            self.modem_transfer_generation = self.modem_transfer_generation.wrapping_add(1);
            self.modem_prompt_active = false;
            self.modem_audit_operation_id = None;
            self.modem_connection_lost = false;
            self.modem_transfer = None;
            self.emit_trzsz_notice(
                self.preferences.trzsz_labels.cancelled_title.clone(),
                None,
                TerminalNoticeVariant::Warning,
            );
        }
        cx.notify();
    }

    fn notify_modem_connection_lost_if_active(&mut self) {
        if !self.modem_prompt_active || self.modem_connection_lost {
            return;
        }
        self.modem_connection_lost = true;
        self.modem_audit_connection_lost
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(mut context) = self.terminal.lock().audit_context() {
            context.source = oxideterm_audit::AuditSource::System;
            context.parent_id = self.modem_audit_operation_id.clone();
            context
                .operation(
                    oxideterm_audit::AuditCategory::File,
                    "file_transfer_interrupt",
                    Some("connection_lost"),
                )
                .finish(
                    oxideterm_audit::AuditOutcome::Sent,
                    oxideterm_audit::AuditEvidence::Request,
                    None,
                    None,
                );
        }
        if let Some(transfer) = &self.modem_transfer {
            transfer.stop();
        }
        {
            let mut terminal = self.terminal.lock();
            terminal.interrupt_modem_transfer();
            if self.modem_worker.is_none() {
                terminal.finish_modem_transfer();
            }
        }
        self.modem_progress = None;
        if self.modem_worker.is_none() {
            self.modem_transfer_generation = self.modem_transfer_generation.wrapping_add(1);
            self.modem_prompt_active = false;
            self.modem_audit_operation_id = None;
            self.modem_transfer = None;
        }
        self.emit_trzsz_notice(
            self.preferences.trzsz_labels.connection_lost_title.clone(),
            None,
            TerminalNoticeVariant::Warning,
        );
    }
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        self.cancel_search_refresh();
        if let Some(log) = self.session_log.take() {
            // Pane teardown flushes its file sink without changing shared connection ownership.
            let _ = log.finish();
        }
        if self.modem_prompt_active || self.modem_worker.is_some() {
            // Pane teardown cancels only its logical modem consumer. It must not
            // disconnect a shared SSH node or any unrelated session consumer.
            if let Some(transfer) = &self.modem_transfer {
                transfer.stop();
            }
            let mut terminal = self.terminal.lock();
            terminal.interrupt_modem_transfer();
            // Give the live transport one synchronous chance to accept the
            // cancellation frame before this pane stops polling the session.
            terminal.read_pending();
        }
        if let Some(worker_handle) = self.modem_worker.take() {
            let _ = worker_handle.join();
        }
    }
}
