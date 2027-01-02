#[derive(Clone)]
struct LocalEventListener {
    tx: Sender<AlacEvent>,
    protocol_tx: Option<Sender<AlacEvent>>,
    wakeup_pending: Arc<std::sync::atomic::AtomicBool>,
    activity: crate::activity::TerminalActivitySender,
}

struct LocalEventReceiver {
    rx: Receiver<AlacEvent>,
    wakeup_pending: Arc<std::sync::atomic::AtomicBool>,
    activity: TerminalActivityReceiver,
}

pub(crate) struct LocalProtocolReplies {
    pub(crate) rx: Receiver<AlacEvent>,
    pub(crate) palette: TerminalPalette,
}

impl LocalProtocolReplies {
    pub(crate) fn drain(&self, size: TerminalSize) -> Vec<Cow<'static, [u8]>> {
        self.rx
            .try_iter()
            .filter_map(|event| {
                let text = match event {
                    AlacEvent::PtyWriteC1(bytes)=>return Some(Cow::Owned(bytes)),
                    AlacEvent::PtyWrite(text) => text,
                    AlacEvent::ColorBatch(batch) => self.palette.color_batch_reply(&batch),
                    AlacEvent::ColorRequest(index, formatter) => formatter(self.palette.base_color(index)),
                    AlacEvent::TextAreaSizeRequest(formatter) => formatter(window_size(size)),
                    AlacEvent::ColorSchemeRequest => self.palette.color_scheme_report().to_owned(),
                    _ => return None,
                };
                Some(Cow::Owned(text.into_bytes()))
            })
            .collect()
    }
}

fn local_event_channel() -> (LocalEventListener, LocalEventReceiver) {
    let (tx, rx) = unbounded();
    let wakeup_pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (activity_tx, activity_rx) = crate::activity::terminal_activity_channel();
    (
        LocalEventListener {
            tx,
            protocol_tx: None,
            wakeup_pending: wakeup_pending.clone(),
            activity: activity_tx,
        },
        LocalEventReceiver {
            rx,
            wakeup_pending,
            activity: activity_rx,
        },
    )
}

impl LocalEventListener {
    fn activity_sender(&self) -> crate::activity::TerminalActivitySender {
        self.activity.clone()
    }
}

impl LocalEventReceiver {
    fn try_recv(&self) -> std::result::Result<AlacEvent, crossbeam_channel::TryRecvError> {
        let event = self.rx.try_recv()?;
        if matches!(event, AlacEvent::Wakeup) {
            // Clear before handling so concurrent output can enqueue the next redraw.
            self.wakeup_pending
                .store(false, std::sync::atomic::Ordering::Release);
        }
        Ok(event)
    }

    fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.activity.clone()
    }
}

impl EventListener for LocalEventListener {
    fn send_event(&self, event: AlacEvent) {
        if matches!(
            &event,
            AlacEvent::PtyWrite(_)
                | AlacEvent::PtyWriteC1(_)
                | AlacEvent::ColorRequest(..)
                | AlacEvent::ColorBatch(_)
                | AlacEvent::TextAreaSizeRequest(_)
                | AlacEvent::ColorSchemeRequest
        ) && let Some(tx) = &self.protocol_tx
        {
            // Image clients read replies before leaving raw mode. UI-delayed replies
            // can arrive after they exit and become input to the shell instead.
            let _ = tx.send(event);
            return;
        }
        let is_wakeup = matches!(event, AlacEvent::Wakeup);
        if is_wakeup
            && self
                .wakeup_pending
                .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            // Keep `self.tx` coalesced to one pending Wakeup while still waking
            // activity listeners that inspect snapshots without draining
            // `event_rx` (or after a budget-limited drain).
            self.activity.notify();
            return;
        }

        if self.tx.send(event).is_err() && is_wakeup {
            // A disconnected receiver must not leave cloned listeners permanently muted.
            self.wakeup_pending
                .store(false, std::sync::atomic::Ordering::Release);
        } else {
            // Terminal protocol events are consumed by the pane owner, so wake it after publish.
            self.activity.notify();
        }
    }
}

#[derive(Clone)]
pub enum TerminalEvent {
    /// Opaque, untrusted, per-session shell metadata. Never a source of authorization.
    ShellProperty(String, zeroize::Zeroizing<String>),
    SaveResume(Arc<crate::resume::Update>),
    MimeClipboard(Arc<crate::mime_clipboard::Request>),
    Activity(crate::signals::Signals),
    TmuxFrame(Vec<u8>),
    TmuxFocus(u64),
    TmuxRetired(u64),
    TmuxShell(u64, bool, Box<TerminalEvent>),
    Output(Vec<u8>),
    /// Classified text only, never used for raw recording or replay.
    PrintableOutput(Vec<u8>),
    TriggerMatched(oxideterm_terminal_triggers::TriggerMatched),
    LoginAction(Option<Box<crate::login::Notice>>),
    PrivilegePrompt(TerminalPrivilegePromptEvent),
    TitleChanged(String),
    TitleReset,
    Bell,
    Notification(oxideterm_terminal_engine::event::NotificationWhen),
    Wakeup,
    BlinkChanged(bool),
    ChildExited(Option<i32>),
    SessionRestarted,
    // Failed startup must remain visible instead of triggering normal exit auto-close.
    StartupFailed,
    SshShellFailed(oxideterm_ssh::ConnectionTraceStage),
    X11ForwardingStatus(oxideterm_ssh::X11ForwardingStatus),
    ProcessingFailed,
    TmuxPaneSelected {
        selected: bool,
    },
    MagicDetected(TerminalMagicKind),
    TrzszTransferPrompt {
        direction: TrzszTransferDirection,
        selection: TrzszTransferSelection,
        remote_is_windows: bool,
    },
    ModemTransferStartFailed,
    ModemTransferPrompt {
        request: ModemTransferRequest,
        transfer: ModemTransfer,
    },
    ShellIntegration(ShellIntegrationEvent),
    EditorIntegration(TerminalEditorIntegrationEvent),
    EditorClipboard(TerminalEditorClipboardEvent),
    CommandMark(TerminalCommandMarkEvent),
    CwdChanged {
        cwd: String,
        host: Option<String>,
    },
    EncodingHint(EncodingHint),
    ClipboardStore(crate::ClipboardType, String),
    TmuxClipboardLoad(
        crate::ClipboardType,
        Arc<dyn Fn(&str) -> String + Sync + Send + 'static>,
        crate::TmuxReplyTarget,
    ),
    ClipboardLoad(
        crate::ClipboardType,
        Arc<dyn Fn(&str) -> String + Sync + Send + 'static>,
    ),
}
