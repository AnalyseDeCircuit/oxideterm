// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only
//
// This module adapts the PTY event-loop structure used by alacritty_terminal
// (Apache-2.0; see the engine UPSTREAM.md) so OxideTerm can intercept
// graphics protocols between PTY reads and the ANSI parser. The graphics
// interception, event routing, and public integration points are OxideTerm-specific.

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::VecDeque,
    fmt::{self, Display, Formatter},
    io::{self, ErrorKind, Read, Write},
    num::NonZeroUsize,
    rc::Rc,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::recording_output::RecordingOutput;
pub(crate) mod backlog;
use backlog::{OutputSender, ReadReports};
use oxideterm_modem_transfer::{ModemConsumer, ModemConsumerEvent, ModemTransfer};
use oxideterm_pty::tty::{
    self, EventedPty, EventedReadWrite, PTY_CHILD_EVENT_TOKEN, PTY_READ_WRITE_TOKEN,
};
use oxideterm_terminal_encoding::{
    EncodingMismatchDetector, TerminalEncoding, TerminalOutputDecoder,
};
use oxideterm_terminal_engine::{Dispatch, GraphicsTarget, Input, TerminalEngine};
use oxideterm_terminal_engine::{
    event::{Event, EventListener, Notify, OnResize, WindowSize},
    screen::Term,
    sync::FairMutex,
};
use oxideterm_terminal_graphics::{GraphicsOptions, TerminalGraphicsEvent};
use polling::{Event as PollingEvent, Events, PollMode, Poller};
use tokio::sync::oneshot;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    LocalProtocolReplies, TerminalEvent, TerminalOutputProcessor, TerminalPalette, TerminalSize,
    backpressure::{
        LOCAL_MAX_LOCKED_PARSE_BYTES, LOCAL_PTY_READ_BUFFER_BYTES, MagicScanWindow,
        PARSER_TURN_BUDGET, TerminalMagicKind, Utf8ResidualGuard,
    },
    privilege_prompt::TerminalPrivilegePromptStream,
    shell_integration::TerminalShellIntegration,
};
#[cfg(target_os = "macos")]
mod read_ahead;

type InputPermit = Option<tokio::sync::OwnedSemaphorePermit>;
type QueuedCommand = (LocalGraphicsMsg, InputPermit);
const INPUT_BUDGET: usize = 16 * 1024 * 1024;
const COMMAND_BURST: usize = 128;

pub(crate) enum LocalGraphicsMsg {
    Input(Cow<'static, [u8]>),
    ObservedInput(Box<LocalObservedInput>),
    ControlInput(Vec<Vec<u8>>, Vec<crate::tmux::ExternalReply>),
    AcquireShell(Box<LocalShellAcquisition>),
    ShellInput {
        token: String,
        bytes: Zeroizing<Vec<u8>>,
        written: oneshot::Sender<()>,
    },
    CloseShell(String),
    Shutdown,
    Resize(
        WindowSize,
        Option<crate::TerminalResize>,
        Option<(u64, Arc<std::sync::atomic::AtomicU64>)>,
    ),
    SetEncoding(TerminalEncoding),
    SetPalette(TerminalPalette),
    SetGraphicsLimits(crate::GraphicsLimits),
    SetOutputProcessor(Option<TerminalOutputProcessor>),
    ManualRecording(Option<oxideterm_terminal_recording::RecordingFeed>),
    SetOutputCapture(crate::OutputCapture),
    SetTriggerRules(Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>),
    StartModemTransfer {
        request: crate::TerminalModemTransferRequest,
        response_tx: Sender<Option<ModemTransfer>>,
    },
    FinishModemTransfer,
    InterruptModemTransfer,
}

/// The reader compares the displayed terminal and prompt state immediately before its first write.
pub(crate) struct LocalObservedInput {
    pub(crate) bytes: Zeroizing<Vec<u8>>,
    pub(crate) tmux_epoch: Option<u64>,
    pub(crate) tmux_replies: VecDeque<(usize, crate::tmux::ExternalReply)>,
    pub(crate) observed: (u64, u64, u64),
    pub(crate) input_version: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) cancelled: tokio_util::sync::CancellationToken,
    pub(crate) reply: oneshot::Sender<crate::ObservedInputOutcome>,
}

impl LocalObservedInput {
    fn release_unwritten_version(&self, previous: u64) {
        // Preserve any real keystroke accepted concurrently with a refused first write.
        let _ = self.input_version.compare_exchange(
            previous.wrapping_add(1),
            previous,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        );
    }
}

pub(crate) struct LocalShellAcquisition {
    pub(crate) channel: crate::ShellChannel,
    pub(crate) sink: crate::shell_channel::ShellChannelSink,
    pub(crate) reply: oneshot::Sender<anyhow::Result<crate::ShellChannel>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LocalPtyReadReport {
    pub(crate) raw_bytes: usize,
    pub(crate) parsed_bytes: usize,
    pub(crate) max_data_chunk_bytes: usize,
    pub(crate) output_processing_duration: Duration,
    pub(crate) terminal_lock_wait_duration: Duration,
    pub(crate) budget_exhausted: bool,
    pub(crate) recording_backpressured: bool,
}

pub(crate) struct LocalGraphicsEventLoop<U: EventListener> {
    poll: Arc<Poller>,
    // Stop the reader and release its master descriptor before PTY child teardown.
    #[cfg(target_os = "macos")]
    read_ahead: Option<read_ahead::PtyReadAhead>,
    #[cfg(target_os = "macos")]
    read_ahead_unavailable: bool,
    parse_slice: usize,
    pub(crate) published_mode: Arc<std::sync::atomic::AtomicU64>,
    pty: tty::Pty,
    process_tree: Arc<crate::LocalPtyProcessTree>,
    rx: PeekableReceiver<QueuedCommand>,
    tx: Sender<QueuedCommand>,
    input_space: Arc<tokio::sync::Semaphore>,
    terminal: Arc<FairMutex<Term<U>>>,
    event_proxy: U,
    protocol_rx: Option<crossbeam_channel::Receiver<Event>>,
    drain_on_exit: bool,
    read_eof: bool,
    graphics_tx: OutputSender<TerminalGraphicsEvent>,
    magic_tx: OutputSender<TerminalMagicKind>,
    event_tx: OutputSender<TerminalEvent>,
    stats_tx: Arc<ReadReports>,
    size: TerminalSize,
    graphics_options: GraphicsOptions,
    encoding: TerminalEncoding,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    tmux_controller: Option<crate::tmux::TmuxController>,
    pub(crate) prompt_changes: Arc<std::sync::atomic::AtomicU64>,
}

impl<U> LocalGraphicsEventLoop<U>
where
    U: EventListener + Send + 'static,
{
    pub(crate) fn new(
        terminal: Arc<FairMutex<Term<U>>>,
        event_proxy: U,
        protocol_rx: crossbeam_channel::Receiver<Event>,
        pty: tty::Pty,
        process_tree: Arc<crate::LocalPtyProcessTree>,
        drain_on_exit: bool,
        graphics_tx: OutputSender<TerminalGraphicsEvent>,
        magic_tx: OutputSender<TerminalMagicKind>,
        terminal_event_tx: OutputSender<TerminalEvent>,
        stats_tx: Arc<ReadReports>,
        size: TerminalSize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        recording_sink: Option<oxideterm_audit::RecordingSink>,
        tmux_controller: crate::tmux::TmuxController,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let poll = Arc::new(Poller::new()?);
        let initial_mode = terminal.lock().mode().bits();
        Ok(Self {
            poll,
            #[cfg(target_os = "macos")]
            read_ahead: None,
            #[cfg(target_os = "macos")]
            read_ahead_unavailable: false,
            parse_slice: LOCAL_PTY_READ_BUFFER_BYTES,
            published_mode: Arc::new(std::sync::atomic::AtomicU64::new(initial_mode)),
            pty,
            process_tree,
            input_space: Arc::new(tokio::sync::Semaphore::new(INPUT_BUDGET)),
            rx: PeekableReceiver::new(rx),
            tx,
            terminal,
            event_proxy,
            protocol_rx: Some(protocol_rx),
            drain_on_exit,
            read_eof: false,
            graphics_tx,
            magic_tx,
            event_tx: terminal_event_tx,
            stats_tx,
            size,
            graphics_options,
            encoding,
            recording_sink,
            tmux_controller: Some(tmux_controller),
            prompt_changes: Default::default(),
        })
    }

    fn advance_guarded_bytes(
        &self,
        state: &mut LocalGraphicsState,
        input: Input<'_>,
        lock_wait: &mut Duration,
        checked: Option<crate::output::ScannedText<'_>>,
    ) -> (usize, bool) {
        let bytes = match &input {
            Input::Bytes(bytes) => *bytes,
            Input::Flush | Input::Finish => &[][..],
            _ => unreachable!("local output is prepared by the reader"),
        };
        for kind in state
            .magic_scan
            .subscribed(state.output_capture.magic, bytes)
        {
            let _ = self.magic_tx.send(kind);
        }

        let size = self.size;
        let event_tx = &self.event_tx;
        let mut publish = |event| {
            let _ = event_tx.send(event);
        };
        let mut delivery =
            crate::output::Delivery::new(state.trigger_stream.as_mut(), &mut publish);
        let output_decoder = &mut state.output_decoder;
        state
            .engine
            .set_utf8_wire(output_decoder.encoding().is_utf8());
        // Only text that graphics ingress can pass through verbatim is decoded here.
        // Mixed graphics/text must keep their cursor and grid changes in wire order.
        let input = if matches!(input, Input::Bytes(_)) {
            crate::output::prepare_output(&mut state.engine, bytes, checked)
        } else {
            input
        };
        let mut prepared = matches!(&input, Input::Prepared(_)).then(|| {
            let (hint, valid) = state
                .encoding_detector
                .observe_with_text(bytes, checked.map(crate::output::ScannedText::text));
            if let Some(hint) = hint {
                delivery.emit(TerminalEvent::EncodingHint(hint));
            }
            let decoded = output_decoder.decode_to_utf8_bytes(bytes);

            (decoded, valid)
        });
        let guard;
        let mut manual_outputs = Vec::new();
        let mut parsed_bytes = 0usize;
        let mut graphics_events = Vec::new();
        let mut priority_writes = Vec::new();
        {
            let protocol = &state.protocol;
            let output_events_enabled = state.output_capture.raw;
            let recording_sink = state.recording_sink.as_ref();
            let recording_pending = state.recording_pending.clone();
            let record_output = state.manual.enabled()
                || output_events_enabled
                || recording_sink.is_some_and(oxideterm_audit::RecordingSink::is_enabled);
            let shell_integration = &mut state.shell_integration;
            guard = state.engine.dispatch_locked(
                || {
                    let started = Instant::now();
                    let guard = self.terminal.lock();
                    *lock_wait += started.elapsed();
                    guard
                },
                size,
                input,
                GraphicsTarget::Deferred(&mut graphics_events),
                |segment| match segment {
                    Dispatch::Text {
                        parser,
                        term: terminal,
                        bytes: terminal_bytes,
                        proof,
                    } => {
                        parsed_bytes += terminal_bytes.len();
                        let (decoded, valid) = if let Some((decoded, valid)) = prepared.take() {
                            (decoded, valid)
                        } else {
                            let (hint, valid) =
                                state.encoding_detector.observe_checked(terminal_bytes);
                            if let Some(hint) = hint {
                                delivery.emit(TerminalEvent::EncodingHint(hint));
                            }
                            (output_decoder.decode_to_utf8_bytes(terminal_bytes), valid)
                        };
                        let input =
                            oxideterm_terminal_engine::ShellInput::new(&decoded, valid, proof);
                        let recordable = shell_integration.advance_display(
                            parser,
                            terminal,
                            input,
                            record_output,
                            Some(&mut state.privilege_prompt),
                            state.output_capture.printable,
                            &mut delivery,
                        );
                        output_decoder.recycle(decoded);
                        if !recordable.is_empty() {
                            if let Some(pending) = &recording_pending {
                                pending.borrow_mut().output(&recordable);
                            }
                            if output_events_enabled {
                                state.manual.output(&recordable);
                                delivery.emit(TerminalEvent::Output(recordable));
                            } else {
                                manual_outputs.push(recordable);
                            }
                        }
                        if delivery.prompt_changes != 0 {
                            self.prompt_changes.fetch_add(
                                std::mem::take(&mut delivery.prompt_changes),
                                std::sync::atomic::Ordering::Release,
                            );
                        }
                        priority_writes.extend(protocol.drain(size));
                    }
                    Dispatch::Flush { parser, term } => {
                        shell_integration.advance_display(
                            parser,
                            term,
                            oxideterm_terminal_engine::ShellInput::sync_flush(),
                            false,
                            Some(&mut state.privilege_prompt),
                            state.output_capture.printable,
                            &mut delivery,
                        );
                        priority_writes.extend(protocol.drain(size));
                    }
                    Dispatch::Reply(bytes) => {
                        priority_writes.push(Cow::Owned(bytes));
                    }
                },
            );
        }

        if delivery.prompt_changes != 0 {
            // Commit the prompt and its screen together, before releasing the grid lock.
            self.prompt_changes.fetch_add(
                delivery.prompt_changes,
                std::sync::atomic::Ordering::Release,
            );
        }
        let graphics_changed = !graphics_events.is_empty();
        if graphics_changed {
            // Keep screen switches and graphics commands in wire order, and prevent
            // the UI drain budget from exposing half of a frame's delete/put pair.
            let _ = self
                .graphics_tx
                .send(TerminalGraphicsEvent::Batch(graphics_events));
        }

        self.published_mode
            .store(guard.mode().bits(), std::sync::atomic::Ordering::Release);
        drop(guard);
        // The parser is the sole producer. A recorder waiting on its own queue
        // must not prevent a renderer from reading the committed grid.
        for bytes in manual_outputs {
            state
                .shell_integration
                .recycle_capture(state.manual.output_owned(bytes));
        }
        delivery.finish();
        state.push_priority_writes(priority_writes);
        (parsed_bytes, graphics_changed)
    }

    fn advance_plain_output(
        &self,
        state: &mut LocalGraphicsState,
        bytes: &[u8],
        checked: Option<crate::output::ScannedText<'_>>,
        lock_wait: &mut Duration,
    ) -> (usize, bool) {
        let processed_output = state.process_output(bytes);
        let processed_output = processed_output.as_ref();
        if processed_output.is_empty() {
            return (0, false);
        }
        // Legacy decoders own their multibyte tails. A complete GBK trail
        // byte can look like the start of an unrelated UTF-8 character.
        if !state.output_decoder.encoding().is_utf8() {
            return self.advance_guarded_bytes(
                state,
                Input::Bytes(processed_output),
                lock_wait,
                checked,
            );
        }
        let guarded = state.utf8_guard.push(processed_output);
        let mut parsed = 0;
        let mut changed = false;
        for bytes in guarded.chunks() {
            let (count, next_changed) =
                self.advance_guarded_bytes(state, Input::Bytes(bytes), lock_wait, checked);
            parsed += count;
            changed |= next_changed;
        }
        (parsed, changed)
    }

    fn advance_processed_output(
        &self,
        state: &mut LocalGraphicsState,
        bytes: &[u8],
        lock_wait: &mut Duration,
    ) -> (usize, bool) {
        // Intercept raw PTY bytes before recording, terminal events and protocol parsers.
        let visible;
        let bytes = if let Some(sink) = state.shell_channel.as_mut() {
            let was_active = sink.is_active();
            visible = sink.feed(bytes);
            if !sink.is_active() {
                state.shell_channel.take();
                if was_active {
                    TerminalEngine::apply_local_ansi(&mut *self.terminal.lock(), b"\r\x1b[2K");
                    self.event_proxy.send_event(Event::Wakeup);
                }
            }
            if visible.is_empty() {
                return (0, false);
            }
            visible.as_slice()
        } else {
            bytes
        };
        let (events, csi_only, checked) = state.modem_consumer.filter_with_scan(bytes);
        if let Some(events) = events {
            self.handle_modem_consumer_events(state, events, lock_wait)
        } else if csi_only
            && state
                .tmux_controller
                .as_ref()
                .is_some_and(|tmux| tmux.at_terminal_boundary())
        {
            // Only the untouched wire slice is certified. Keep the reader's
            // budget in raw bytes even when a transform changes its length.
            let (_, changed) = self.advance_plain_output(state, bytes, checked, lock_wait);
            (bytes.len(), changed)
        } else {
            self.advance_tmux_output(state, bytes, lock_wait)
        }
    }

    fn advance_tmux_output(
        &self,
        state: &mut LocalGraphicsState,
        bytes: &[u8],
        lock_wait: &mut Duration,
    ) -> (usize, bool) {
        let mut graphics_changed = false;
        let mut controller = state
            .tmux_controller
            .take()
            .expect("local tmux controller must remain owned by the reader state");
        let manual = state.manual.clone();
        let record_output = manual.enabled()
            || state
                .recording_sink
                .as_ref()
                .is_some_and(oxideterm_audit::RecordingSink::is_enabled);
        let recording_pending = state.recording_pending.clone();
        controller.set_recording(record_output);
        let capture = state.output_capture;
        let result = controller.advance(
            bytes,
            |terminal_bytes| {
                let (_, changed) =
                    self.advance_plain_output(state, terminal_bytes, None, lock_wait);
                graphics_changed |= changed;
            },
            capture,
            |event| {
                if let TerminalEvent::TmuxFrame(bytes) = &event {
                    if let Some(pending) = &recording_pending {
                        pending.borrow_mut().output(bytes);
                    }
                    manual.output(bytes);
                    return;
                }
                let _ = self.event_tx.send(event);
            },
        );
        state.tmux_controller = Some(controller);
        match result {
            Ok(outcome) => {
                if outcome.entered {
                    state.utf8_guard = Utf8ResidualGuard::default();
                    let _ = self
                        .graphics_tx
                        .send(TerminalGraphicsEvent::Delete { id: None });
                }
                state.push_tmux_writes(outcome.commands, outcome.replies, None);
                graphics_changed |= outcome.changed;
            }
            Err(error) => {
                tracing::warn!(%error, "tmux control stream was rejected");
                // An empty control command asks tmux to detach this client.
                state.push_priority_write(Cow::Borrowed(b"\n"));
            }
        }
        (bytes.len(), graphics_changed)
    }

    fn handle_modem_consumer_events(
        &self,
        state: &mut LocalGraphicsState,
        events: Vec<ModemConsumerEvent>,
        lock_wait: &mut Duration,
    ) -> (usize, bool) {
        let mut parsed_bytes = 0usize;
        let mut graphics_changed = false;
        for event in events {
            match event {
                ModemConsumerEvent::WriteTerminal(bytes) => {
                    let (count, changed) = self.advance_tmux_output(state, &bytes, lock_wait);
                    parsed_bytes += count;
                    graphics_changed |= changed;
                }
                ModemConsumerEvent::SendServer(bytes) => {
                    state.push_priority_write(Cow::Owned(bytes));
                }
                ModemConsumerEvent::TransferStarted(request) => {
                    if let Some(transfer) = state.modem_consumer.active_transfer().cloned() {
                        let _ = self
                            .event_tx
                            .send(TerminalEvent::ModemTransferPrompt { request, transfer });
                    }
                }
                ModemConsumerEvent::TransferDataQueued => {}
                ModemConsumerEvent::TransferCancelRequested => {}
            }
        }
        (parsed_bytes, graphics_changed)
    }

    fn flush_synchronized(&self, state: &mut LocalGraphicsState, eof: bool) {
        if eof && let Some(mut controller) = state.tmux_controller.take() {
            let mut wait = Duration::ZERO;
            controller.finish_terminal(|bytes| {
                self.advance_plain_output(state, bytes, None, &mut wait);
            });
            state.tmux_controller = Some(controller);
        }
        if state.engine.sync_due(eof) {
            let mut wait = Duration::ZERO;
            self.advance_guarded_bytes(state, Input::flush(eof), &mut wait, None);
        }
        if eof {
            self.terminal.lock().finish_peer();
        }
        if let Some(controller) = &mut state.tmux_controller
            && controller
                .sync_deadline()
                .is_some_and(|at| eof || at <= Instant::now())
        {
            let record = state.manual.enabled()
                || state
                    .recording_sink
                    .as_ref()
                    .is_some_and(oxideterm_audit::RecordingSink::is_enabled);
            controller.set_recording(record);
            let outcome = controller.flush_synchronized(eof, state.output_capture, |event| {
                if let TerminalEvent::TmuxFrame(bytes) = &event {
                    if let Some(pending) = &state.recording_pending {
                        pending.borrow_mut().output(bytes);
                    }
                    state.manual.output(bytes);
                    return;
                }
                let _ = self.event_tx.send(event);
            });
            state.push_tmux_writes(outcome.commands, outcome.replies, None);
        }
    }

    fn flush_buffered_modem_output(&mut self, state: &mut LocalGraphicsState, force: bool) {
        // The PTY reader owns both the detector and parser, so an expiring
        // prefix is committed on this loop without a second background task.
        let events = if force {
            state.modem_consumer.flush_pending_plain_output()
        } else {
            state.modem_consumer.flush_expired_plain_output()
        };
        if events.is_empty() {
            return;
        }

        let mut lock_wait = Duration::ZERO;
        let (parsed_bytes, graphics_changed) =
            self.handle_modem_consumer_events(state, events, &mut lock_wait);
        if graphics_changed || parsed_bytes > 0 {
            self.event_proxy.send_event(Event::Wakeup);
        }
    }

    pub(crate) fn channel(&self) -> LocalGraphicsEventLoopSender {
        LocalGraphicsEventLoopSender {
            sender: self.tx.clone(),
            input_space: self.input_space.clone(),
            poller: self.poll.clone(),
        }
    }

    fn drain_recv_channel(&mut self, state: &mut LocalGraphicsState, child_exited: bool) -> bool {
        let mut remaining = COMMAND_BURST;
        while remaining > 0
            && let Some((msg, permit)) = self.rx.recv()
        {
            remaining -= 1;
            match msg {
                LocalGraphicsMsg::AcquireShell(request) => {
                    let LocalShellAcquisition {
                        channel,
                        sink,
                        reply,
                    } = *request;
                    self.queue_protocol_replies(state);
                    let busy = state.shell_channel_active()
                        || state.needs_write()
                        || state.modem_consumer.active_transfer().is_some()
                        || state
                            .tmux_controller
                            .as_ref()
                            .is_some_and(crate::tmux::TmuxController::is_active)
                        || self
                            .terminal
                            .lock()
                            .mode()
                            .contains(crate::TermMode::ALT_SCREEN);
                    if busy {
                        let _ = reply.send(Err(anyhow::anyhow!(
                            "Terminal is busy or already owned by an IDE"
                        )));
                    } else {
                        // The reader owns interception before the caller can send the bootstrap.
                        state.shell_channel = Some(sink);
                        let _ = reply.send(Ok(channel));
                    }
                }
                LocalGraphicsMsg::ShellInput {
                    token,
                    mut bytes,
                    written,
                } => {
                    if state.owns_shell_channel(&token) {
                        let mut write = Writing::new(Cow::Owned(std::mem::take(&mut *bytes)));
                        write.permit = permit;
                        write.shell_completion = Some((token, written));
                        state.write_list.push_back(write);
                    }
                }
                LocalGraphicsMsg::CloseShell(token) => {
                    if !child_exited && state.owns_shell_channel(&token) {
                        if let Some(sink) = &state.recording_sink {
                            sink.interrupt();
                        }
                        // Descendants must still be attached to the shell when it is terminated.
                        self.process_tree.terminate();
                        let _ = self.event_tx.send(TerminalEvent::ProcessingFailed);
                        self.event_proxy.send_event(Event::Wakeup);
                        return false;
                    }
                }
                LocalGraphicsMsg::ObservedInput(mut input) => {
                    if !child_exited
                        && !input.cancelled.is_cancelled()
                        && !input.reply.is_closed()
                        && !state.shell_channel_active()
                        && !state.needs_write()
                    {
                        let mut writing =
                            Writing::new(Cow::Owned(std::mem::take(&mut *input.bytes)));
                        writing.permit = permit;
                        writing.tmux_epoch = input.tmux_epoch;
                        writing.observed = Some(input);
                        state.write_list.push_back(writing);
                    } else {
                        let _ = input.reply.send(crate::ObservedInputOutcome::Rejected);
                    }
                }
                LocalGraphicsMsg::Input(input) => {
                    if !state.shell_channel_active() {
                        let mut write = Writing::new(input);
                        write.permit = permit;
                        state.write_list.push_back(write);
                    }
                }
                LocalGraphicsMsg::ControlInput(input, mut reply) => {
                    let Some(crate::tmux::ExternalReply::Epoch(epoch)) = reply.pop() else {
                        continue;
                    };
                    if !state.shell_channel_active()
                        && state
                            .tmux_controller
                            .as_ref()
                            .is_some_and(|c| c.epoch() == epoch)
                    {
                        state.push_tmux_writes(
                            input,
                            reply.into_iter().map(crate::tmux::ReplyTag::External),
                            permit,
                        );
                    }
                }
                LocalGraphicsMsg::Resize(mut window_size, mut measured, mut completion) => {
                    // Only adjacent resizes can supersede one another; input and
                    // protocol controls keep their position in the command stream.
                    while remaining > 0
                        && matches!(self.rx.peek(), Some((LocalGraphicsMsg::Resize(..), _)))
                    {
                        remaining -= 1;
                        let Some((
                            LocalGraphicsMsg::Resize(next, next_metrics, next_completion),
                            _,
                        )) = self.rx.recv()
                        else {
                            unreachable!()
                        };
                        window_size = next;
                        measured = next_metrics;
                        if next_completion.is_some() {
                            completion = next_completion;
                        }
                    }
                    let grid_changed = self.size.cols != window_size.num_cols as usize
                        || self.size.rows != window_size.num_lines as usize;
                    self.size = TerminalSize {
                        cols: window_size.num_cols as usize,
                        rows: window_size.num_lines as usize,
                        cell_width: window_size.cell_width,
                        cell_height: window_size.cell_height,
                    };
                    {
                        let mut terminal = self.terminal.lock();
                        terminal.resize_with_area(self.size, measured.and_then(|r| r.area()));
                        // Synchronous callers may already have resized the grid,
                        // including a round trip back to the worker's current size.
                        state
                            .shell_integration
                            .reflow_command_marks(&terminal, |event| {
                                let _ = self.event_tx.send(event);
                            });
                    }
                    self.pty.on_resize(window_size);
                    if let Some(changes) = state.engine.grid_changes() {
                        let _ = self.graphics_tx.send(changes);
                    }
                    if grid_changed {
                        state.manual.resize(self.size.cols, self.size.rows);
                        if let Some(pending) = &state.recording_pending {
                            pending
                                .borrow_mut()
                                .resize(window_size.num_cols, window_size.num_lines);
                        }
                    }
                    if let Some(controller) = state.tmux_controller.as_mut() {
                        let outcome = controller.resize(self.size, measured);
                        state.push_tmux_writes(outcome.commands, outcome.replies, None);
                    }
                    if let Some((sequence, completed)) = completion {
                        completed.store(sequence, std::sync::atomic::Ordering::Release);
                    }
                    self.event_proxy.send_event(Event::Wakeup);
                }
                LocalGraphicsMsg::SetEncoding(encoding) => {
                    // Drain under the old encoding. Leave any queued replies to
                    // the normal writable turn, not the control-message loop.
                    if let Some(tail) = state.utf8_guard.flush() {
                        let mut lock_wait = Duration::ZERO;
                        let (parsed, changed) = self.advance_guarded_bytes(
                            state,
                            Input::Bytes(&tail),
                            &mut lock_wait,
                            None,
                        );
                        if changed || parsed > 0 {
                            self.event_proxy.send_event(Event::Wakeup);
                        }
                    }
                    state.set_encoding(encoding);
                }
                LocalGraphicsMsg::SetGraphicsLimits(limits) => {
                    self.graphics_options.set_limits(limits);
                    let mut events = Vec::new();
                    let mut changed = state
                        .engine
                        .set_graphics_limits(limits, GraphicsTarget::Deferred(&mut events));
                    for event in events {
                        let _ = self.graphics_tx.send(event);
                    }
                    if let Some(controller) = &mut state.tmux_controller {
                        changed |= controller.set_graphics_limits(limits);
                    }
                    if changed {
                        self.event_proxy.send_event(Event::Wakeup);
                    }
                }
                LocalGraphicsMsg::SetPalette(palette) => {
                    state.protocol.palette = palette;
                    self.terminal.lock().notify_palette_changed();
                }
                LocalGraphicsMsg::SetOutputProcessor(processor) => {
                    state.output_processor = processor;
                    state.utf8_guard = Utf8ResidualGuard::default();
                    state.privilege_prompt = TerminalPrivilegePromptStream::default();
                }
                LocalGraphicsMsg::ManualRecording(feed) => {
                    state.manual.set(feed, self.size.cols, self.size.rows);
                    if state.manual.enabled()
                        && let Some(bytes) = state
                            .tmux_controller
                            .as_mut()
                            .and_then(|c| c.initial_frame())
                    {
                        state.manual.output(&bytes);
                    }
                }
                LocalGraphicsMsg::SetOutputCapture(capture) => {
                    state.output_capture = capture;
                }
                LocalGraphicsMsg::SetTriggerRules(rules) => {
                    // The reader thread owns cross-chunk scanner state for this PTY.
                    state.trigger_stream =
                        rules.map(oxideterm_terminal_triggers::TerminalTriggerStream::new);
                }
                LocalGraphicsMsg::StartModemTransfer {
                    request,
                    response_tx,
                } => {
                    let transfer = if state.shell_channel_active() {
                        None
                    } else {
                        state.modem_consumer.start_manual_transfer(request)
                    };
                    let _ = response_tx.send(transfer);
                }
                LocalGraphicsMsg::FinishModemTransfer => {
                    let trailing_output = state.modem_consumer.finish_transfer();
                    if !trailing_output.is_empty() {
                        // The protocol terminator and next prompt can arrive in
                        // one PTY read, so render bytes the worker did not consume.
                        let mut lock_wait = Duration::ZERO;
                        let (parsed_bytes, graphics_changed) = self.advance_plain_output(
                            state,
                            &trailing_output,
                            None,
                            &mut lock_wait,
                        );
                        if graphics_changed || parsed_bytes > 0 {
                            self.event_proxy.send_event(Event::Wakeup);
                        }
                    }
                }
                LocalGraphicsMsg::InterruptModemTransfer => {
                    state.modem_consumer.interrupt_transfer();
                }
                LocalGraphicsMsg::Shutdown => {
                    if let Some(sink) = &state.recording_sink {
                        sink.interrupt();
                    }
                    return false;
                }
            }
        }

        if remaining == 0 && self.rx.peek().is_some() {
            let _ = self.poll.notify();
        }
        true
    }

    fn output_ready(&self) -> bool {
        self.graphics_tx.ready() && self.magic_tx.ready() && self.event_tx.ready()
    }
    fn pty_read(
        &mut self,
        state: &mut LocalGraphicsState,
        buf: &mut Vec<u8>,
        #[cfg(unix)] exiting: bool,
    ) -> io::Result<LocalPtyReadReport> {
        if !state.flush_recording() {
            return Ok(LocalPtyReadReport {
                recording_backpressured: true,
                ..Default::default()
            });
        }
        let mut processed = 0;
        let before = state.engine.display_revision();
        let mut raw_bytes = 0;
        let mut max_data_chunk_bytes = 0;
        let mut output_processing_duration = Duration::ZERO;
        let mut terminal_lock_wait_duration = Duration::ZERO;
        let mut graphics_changed = false;
        let mut budget_exhausted = false;

        loop {
            #[cfg(target_os = "macos")]
            let batch = if let Some(reader) = &mut self.read_ahead {
                match reader.take_ready() {
                    Ok(Some(batch)) => Some(batch),
                    Ok(None) if reader.retired() => {
                        // The channel is drained and the duplicate descriptor is
                        // joined before the original master resumes direct reads.
                        self.read_ahead = None;
                        None
                    }
                    Ok(None) => {
                        self.read_eof = true;
                        break;
                    }
                    Err(err)
                        if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
                    {
                        break;
                    }
                    Err(err) => return Err(err),
                }
            } else {
                None
            };
            // Keep a full turn bounded even when control traffic produces no text.
            let remaining = LOCAL_MAX_LOCKED_PARSE_BYTES - raw_bytes;
            let budget = remaining.min(
                if state.shell_channel.is_some() || state.modem_consumer.active_transfer().is_some()
                {
                    LOCAL_PTY_READ_BUFFER_BYTES
                } else {
                    self.parse_slice
                },
            );
            #[cfg(target_os = "macos")]
            let buffered = batch.as_ref().map(|b| b.prefix(budget));
            #[cfg(not(target_os = "macos"))]
            let buffered: Option<&[u8]> = None;
            let read = if let Some(bytes) = buffered {
                Ok(bytes)
            } else {
                if buf.len() < budget {
                    buf.resize(budget, 0);
                }
                self.pty
                    .reader()
                    .read(&mut buf[..budget])
                    .map(|n| &buf[..n])
            };
            let bytes = match read {
                Ok([]) => {
                    self.read_eof = true;
                    break;
                }
                Ok(bytes) => bytes,
                Err(err) => match err.kind() {
                    // Descendants may keep the slave open after the shell exits.
                    // A direct nonblocking read has drained all available output.
                    #[cfg(unix)]
                    ErrorKind::WouldBlock if exiting => {
                        self.read_eof = true;
                        break;
                    }
                    ErrorKind::Interrupted => continue,
                    ErrorKind::WouldBlock => break,
                    _ => return Err(err),
                },
            };

            let chunk_bytes = bytes.len();
            raw_bytes += chunk_bytes;
            let processing_started = Instant::now();
            let mut lock_wait = Duration::ZERO;
            let (parsed_bytes, changed) =
                self.advance_processed_output(state, bytes, &mut lock_wait);
            #[cfg(target_os = "macos")]
            if let Some(batch) = batch {
                self.read_ahead
                    .as_mut()
                    .unwrap()
                    .consume(batch, chunk_bytes);
            } else {
                read_ahead::clear_consumed(&mut buf[..chunk_bytes]);
                // Sparse prompts stay on the event loop. Only sustained output
                // warrants a second reader and its bounded four-slot pool.
                if !exiting
                    && !self.read_ahead_unavailable
                    && raw_bytes >= LOCAL_PTY_READ_BUFFER_BYTES
                {
                    match self
                        .pty
                        .file()
                        .try_clone()
                        .and_then(|file| read_ahead::PtyReadAhead::new(file, self.poll.clone()))
                    {
                        Ok(reader) => self.read_ahead = Some(reader),
                        Err(error) => {
                            // The original descriptor is still readable. Do not
                            // terminate the shell or retry a failed spawn on every read.
                            self.read_ahead_unavailable = true;
                            tracing::warn!(%error, "PTY read-ahead unavailable; using direct reads");
                        }
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            buf[..chunk_bytes].zeroize();
            terminal_lock_wait_duration += lock_wait;
            let cost = processing_started.elapsed();
            output_processing_duration += cost.saturating_sub(lock_wait);
            self.parse_slice = crate::backpressure::next_parse_slice(
                self.parse_slice,
                chunk_bytes,
                cost,
                LOCAL_PTY_READ_BUFFER_BYTES,
                LOCAL_MAX_LOCKED_PARSE_BYTES,
            );
            max_data_chunk_bytes = max_data_chunk_bytes.max(chunk_bytes);
            graphics_changed |= changed;

            processed += parsed_bytes;
            let budget_used = if state.shell_channel.is_some() {
                raw_bytes
            } else {
                processed
            };
            if !self.output_ready()
                || !state.flush_recording()
                || budget_used >= LOCAL_MAX_LOCKED_PARSE_BYTES
                || output_processing_duration + terminal_lock_wait_duration >= PARSER_TURN_BUDGET
                || self.rx.peek().is_some()
                || raw_bytes >= LOCAL_MAX_LOCKED_PARSE_BYTES
                || state.needs_write()
            {
                budget_exhausted = true;
                break;
            }
        }

        if state.needs_write() {
            self.pty_write(state)?;
        }

        if graphics_changed || state.engine.display_revision() != before {
            self.event_proxy.send_event(Event::Wakeup);
        }

        #[cfg(target_os = "macos")]
        if self.read_ahead.as_ref().is_some_and(|r| r.has_pending()) && state.flush_recording() {
            self.poll.notify()?;
        }
        Ok(LocalPtyReadReport {
            raw_bytes,
            parsed_bytes: processed,
            max_data_chunk_bytes,
            output_processing_duration,
            terminal_lock_wait_duration,
            budget_exhausted,
            recording_backpressured: !state.flush_recording(),
        })
    }

    fn flush_utf8_residual(
        &mut self,
        state: &mut LocalGraphicsState,
    ) -> io::Result<LocalPtyReadReport> {
        let Some(residual) = state.utf8_guard.flush() else {
            return Ok(LocalPtyReadReport::default());
        };
        let raw_bytes = residual.len();

        let mut terminal_lock_wait_duration = Duration::ZERO;
        let processing_started = Instant::now();
        let (processed, graphics_changed) = self.advance_guarded_bytes(
            state,
            Input::Bytes(&residual),
            &mut terminal_lock_wait_duration,
            None,
        );
        let output_processing_duration = processing_started
            .elapsed()
            .saturating_sub(terminal_lock_wait_duration);

        if state.needs_write() {
            self.pty_write(state)?;
        }

        if graphics_changed || processed > 0 {
            self.event_proxy.send_event(Event::Wakeup);
        }

        Ok(LocalPtyReadReport {
            raw_bytes,
            parsed_bytes: processed,
            max_data_chunk_bytes: raw_bytes,
            output_processing_duration,
            terminal_lock_wait_duration,
            budget_exhausted: false,
            recording_backpressured: !state.flush_recording(),
        })
    }

    fn queue_protocol_replies(&self, state: &mut LocalGraphicsState) {
        if state.protocol.rx.is_empty() {
            return;
        }
        if state.shell_channel_active() {
            state.protocol.rx.try_iter().for_each(drop);
            return;
        }
        let replies = state.protocol.drain(self.size);
        state.push_priority_writes(replies);
    }

    fn pty_write(&mut self, state: &mut LocalGraphicsState) -> io::Result<()> {
        self.queue_protocol_replies(state);
        state.ensure_next();

        'write_many: while let Some(mut current) = state.take_current() {
            if let Some(epoch) = current.tmux_epoch {
                let Some(controller) = state
                    .tmux_controller
                    .as_ref()
                    .filter(|c| c.owns_control_line(epoch))
                else {
                    state.goto_next();
                    continue;
                };
                if !matches!(current.tmux_reply, Some(crate::tmux::ReplyTag::AbortedLine))
                    && (controller.epoch() != epoch
                        || current.tmux_reply.as_ref().is_some_and(|tag| !tag.valid())
                        || current
                            .observed
                            .as_ref()
                            .and_then(|input| input.tmux_replies.front())
                            .is_some_and(|(_, tag)| !tag.valid()))
                    && !current.abort_tmux_line()
                {
                    state.goto_next();
                    continue;
                }
            }
            if let Some((token, _)) = &current.shell_completion
                && !state.owns_shell_channel(token)
            {
                // A restoration marker may arrive while a nonblocking write is still queued.
                state.goto_next();
                continue;
            }
            let mut claimed = None;
            if let Some(input) = current.observed.as_ref()
                && current.written == 0
            {
                let screen = state
                    .tmux_controller
                    .as_ref()
                    .and_then(|c| c.active_display_term())
                    .map(|term| {
                        let term = term.lock();
                        (term.history_identity(), term.history_switches())
                    })
                    .unwrap_or_else(|| {
                        let term = self.terminal.lock();
                        (term.history_identity(), term.history_switches())
                    });
                let (input_version, identity, switches) = input.observed;
                let user_version = input_version.wrapping_sub(
                    self.prompt_changes
                        .load(std::sync::atomic::Ordering::Acquire),
                );
                if input.cancelled.is_cancelled()
                    || input.reply.is_closed()
                    || state.shell_channel_active()
                    || state.modem_consumer.active_transfer().is_some()
                    || (identity, switches) != screen
                    || input
                        .input_version
                        .compare_exchange(
                            user_version,
                            user_version.wrapping_add(1),
                            std::sync::atomic::Ordering::AcqRel,
                            std::sync::atomic::Ordering::Acquire,
                        )
                        .is_err()
                {
                    state.goto_next();
                    continue;
                }
                claimed = Some(user_version);
            }
            'write_one: loop {
                let Some(result) = current.write_next(self.pty.writer()) else {
                    if let (Some(input), Some(version)) = (&current.observed, claimed) {
                        input.release_unwritten_version(version);
                    }
                    if current.abort_tmux_line() {
                        continue 'write_one;
                    }
                    state.goto_next();
                    continue 'write_many;
                };
                match result {
                    Ok(0) => {
                        if let (Some(input), Some(version)) = (&current.observed, claimed) {
                            input.release_unwritten_version(version);
                            state.goto_next();
                            continue 'write_many;
                        }
                        state.set_current(Some(current));
                        break 'write_many;
                    }
                    Ok(n) => {
                        current.advance(n);
                        claimed = None;
                        if let Some(input) = current.observed.as_mut() {
                            while input
                                .tmux_replies
                                .front()
                                .is_some_and(|(end, _)| *end <= current.written)
                            {
                                let (_, tag) = input.tmux_replies.pop_front().unwrap();
                                if let Some(controller) = &state.tmux_controller {
                                    controller.register_written_reply(
                                        crate::tmux::ReplyTag::External(tag),
                                    );
                                }
                            }
                        }
                        if current.finished() {
                            if let Some(reply) = current.tmux_reply.take()
                                && let Some(controller) = state.tmux_controller.as_ref()
                            {
                                controller.register_written_reply(reply);
                            }
                            state.goto_next();
                            break 'write_one;
                        }
                    }
                    Err(err) => {
                        if let (Some(input), Some(version)) = (&current.observed, claimed) {
                            input.release_unwritten_version(version);
                            if matches!(err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
                            {
                                state.goto_next();
                                continue 'write_many;
                            }
                        }
                        state.set_current(Some(current));
                        match err.kind() {
                            ErrorKind::Interrupted | ErrorKind::WouldBlock => break 'write_many,
                            _ => return Err(err),
                        }
                    }
                }
            }
        }

        Ok(())
    }

    fn flush_modem_server_writes(&mut self, state: &mut LocalGraphicsState) -> bool {
        if state.has_modem_write() {
            return false;
        }
        let Some(transfer) = state.modem_consumer.active_transfer_input() else {
            return false;
        };
        let Some(bytes) = transfer.take_server_write() else {
            return false;
        };
        // Keep exactly one modem frame in the PTY writer so the protocol
        // producer remains backpressured by actual local writes.
        state.push_modem_write(bytes, transfer);
        true
    }

    pub(crate) fn spawn(mut self) -> JoinHandle<()> {
        let ticket = oxideterm_workspace::shutdown::register();
        std::thread::Builder::new()
            .name("OxideTerm PTY graphics reader".to_string())
            .spawn(move || {
                let _ticket = ticket;
                let modem_poller = self.poll.clone();
                let mut state = LocalGraphicsState::new(
                    self.graphics_options.clone(),
                    self.encoding,
                    Arc::new(move || {
                        // Modem workers run outside this event loop, so wake the
                        // poller when they enqueue protocol bytes for the PTY.
                        let _ = modem_poller.notify();
                    }),
                    self.tmux_controller
                        .take()
                        .expect("local tmux controller must be transferred once"),
                    self.recording_sink.take(),
                    self.protocol_rx
                        .take()
                        .expect("local protocol replies belong to the PTY reader"),
                );
                if let Some(sink) = &state.recording_sink {
                    let poll = self.poll.clone();
                    sink.set_wake_callback(Arc::new(move || {
                        let _ = poll.notify();
                    }));
                }
                let mut child_exited = false;
                let mut pending_exit = None;
                let mut trailing_flushed = false;
                let mut buf = Zeroizing::new(vec![0u8; LOCAL_PTY_READ_BUFFER_BYTES]);
                let poll_opts = PollMode::Level;
                let mut interest = PollingEvent::readable(0);

                if let Err(error) = unsafe { self.pty.register(&self.poll, interest, poll_opts) } {
                    tracing::error!(%error, "local graphics event loop registration failed");
                    return;
                }

                let mut events = Events::with_capacity(NonZeroUsize::new(1024).unwrap());

                'event_loop: loop {
                    let recording_ready = self.output_ready() && state.flush_recording();
                    let sync_deadline = state
                        .engine
                        .sync_deadline()
                        .into_iter()
                        .chain(
                            state
                                .tmux_controller
                                .as_ref()
                                .and_then(crate::tmux::TmuxController::sync_deadline),
                        )
                        .min();
                    let timeout = if recording_ready {
                        sync_deadline
                            .map(|at| at.saturating_duration_since(Instant::now()))
                            .into_iter()
                            .chain(state.modem_consumer.pending_plain_output_delay())
                            .min()
                    } else {
                        None
                    };

                    events.clear();
                    if let Err(error) = self.poll.wait(&mut events, timeout) {
                        match error.kind() {
                            ErrorKind::Interrupted => continue,
                            _ => {
                                tracing::error!(%error, "local graphics event loop poll failed");
                                break 'event_loop;
                            }
                        }
                    }

                    let modem_writes_queued = self.flush_modem_server_writes(&mut state);
                    let recording_ready = self.output_ready() && state.flush_recording();
                    // Activity notifications are not timeouts. A spare-buffer
                    // handoff must not commit an incomplete synchronized frame.
                    if recording_ready {
                        if sync_deadline.is_some_and(|at| at <= Instant::now()) {
                            self.flush_synchronized(&mut state, false);
                            self.event_proxy.send_event(Event::Wakeup);
                        }
                        self.flush_buffered_modem_output(&mut state, false);
                    }
                    #[cfg(target_os = "macos")]
                    let pending_reads = recording_ready
                        && self.read_ahead.as_ref().is_some_and(|r| r.has_pending());
                    #[cfg(not(target_os = "macos"))]
                    let pending_reads = false;

                    if !self.drain_recv_channel(&mut state, child_exited) {
                        break;
                    }

                    if pending_reads {
                        match self.pty_read(
                            &mut state,
                            &mut buf,
                            #[cfg(unix)]
                            child_exited,
                        ) {
                            Ok(report) => self.send_read_report(report),
                            Err(error) => {
                                tracing::error!(%error, "local PTY read-ahead failed");
                                break 'event_loop;
                            }
                        }
                    }
                    for event in events.iter() {
                        match event.key {
                            PTY_CHILD_EVENT_TOKEN => {
                                if let Some(tty::ChildEvent::Exited(status)) =
                                    self.pty.next_child_event()
                                    && !child_exited
                                {
                                    self.graphics_options
                                        .kitty_file_transmission
                                        .close_session();
                                    #[cfg(unix)]
                                    self.process_tree.mark_reaped();
                                    // SIGCHLD can precede the PTY's final readable event.
                                    // Keep the session running until the grid is complete.
                                    // ConPTY has a separate pipe reader and close protocol.
                                    if cfg!(unix) && self.drain_on_exit {
                                        pending_exit = status;
                                    } else if let Some(status) = status {
                                        self.event_proxy.send_event(Event::ChildExit(status));
                                    }
                                    child_exited = true;
                                    #[cfg(target_os = "macos")]
                                    if let Some(reader) = &self.read_ahead {
                                        reader.finish();
                                    }
                                    let _ = self.poll.notify();
                                }
                            }
                            PTY_READ_WRITE_TOKEN => {
                                if event.is_interrupt() {
                                    continue;
                                }

                                // Windows completion packets can outlive a disabled read interest.
                                // Remember only usable packets, even when backpressure skips the read.
                                #[cfg(windows)]
                                if event.readable && interest.readable && !self.read_eof {
                                    self.pty.reader().note_readable_event();
                                }
                                if event.readable
                                    && (!cfg!(windows) || (interest.readable && !self.read_eof))
                                    && self.output_ready()
                                    && state.flush_recording()
                                {
                                    match self.pty_read(
                                        &mut state,
                                        &mut buf,
                                        #[cfg(unix)]
                                        child_exited,
                                    ) {
                                        Ok(report) => self.send_read_report(report),
                                        Err(error) => {
                                            #[cfg(target_os = "linux")]
                                            if error.raw_os_error() == Some(libc::EIO) {
                                                continue;
                                            }

                                            tracing::error!(
                                                %error,
                                                "local graphics event loop PTY read failed"
                                            );
                                            break 'event_loop;
                                        }
                                    }
                                }

                                if event.writable
                                    && let Err(error) = self.pty_write(&mut state)
                                {
                                    tracing::error!(
                                        %error,
                                        "local graphics event loop PTY write failed"
                                    );
                                    break 'event_loop;
                                }
                            }
                            _ => {}
                        }
                    }

                    state.ensure_next();
                    let check_observed = state
                        .writing
                        .as_ref()
                        .is_some_and(|write| write.observed.is_some());
                    if (modem_writes_queued || check_observed)
                        && let Err(error) = self.pty_write(&mut state)
                    {
                        tracing::error!(
                            %error,
                            "local graphics event loop PTY write failed"
                        );
                        break 'event_loop;
                    }

                    if child_exited && self.output_ready() && state.flush_recording() {
                        if self.drain_on_exit && !self.read_eof {
                            match self.pty_read(
                                &mut state,
                                &mut buf,
                                #[cfg(unix)]
                                child_exited,
                            ) {
                                Ok(report) => self.send_read_report(report),
                                #[cfg(unix)]
                                Err(error) if error.raw_os_error() == Some(libc::EIO) => {
                                    self.read_eof = true
                                }
                                Err(error) => {
                                    tracing::error!(%error, "local PTY exit drain failed");
                                    break 'event_loop;
                                }
                            }
                        }
                        if (!self.drain_on_exit || self.read_eof) && state.flush_recording() {
                            if !trailing_flushed {
                                self.flush_buffered_modem_output(&mut state, true);
                                if let Ok(report) = self.flush_utf8_residual(&mut state) {
                                    self.send_read_report(report);
                                }
                                self.flush_synchronized(&mut state, true);
                                trailing_flushed = true;
                            }
                            if state.flush_recording() {
                                if let Some(status) = pending_exit.take() {
                                    self.event_proxy.send_event(Event::ChildExit(status));
                                }
                                self.terminal.lock().exit();
                                if let Some(sink) = &state.recording_sink {
                                    sink.close();
                                }
                                self.event_proxy.send_event(Event::Wakeup);
                                break 'event_loop;
                            }
                        }
                    }

                    self.queue_protocol_replies(&mut state);
                    let needs_write = state.needs_write();
                    #[cfg(target_os = "macos")]
                    let needs_read = !self.read_eof
                        && self.output_ready()
                        && self.read_ahead.is_none()
                        && state.flush_recording();
                    #[cfg(not(target_os = "macos"))]
                    let needs_read =
                        !self.read_eof && self.output_ready() && state.flush_recording();
                    let interest_changed =
                        needs_write != interest.writable || needs_read != interest.readable;
                    if interest_changed {
                        interest.writable = needs_write;
                        interest.readable = needs_read;
                        if let Err(error) = self.pty.reregister(&self.poll, interest, poll_opts) {
                            tracing::error!(
                                %error,
                                "local graphics event loop PTY reregister failed"
                            );
                            break 'event_loop;
                        }
                    }
                    // The Windows pipe reader tracks the last real read across ordinary
                    // events and the child-exit drain. Rearm only once per poll batch:
                    // reregister already does this when read interest is enabled.
                    #[cfg(windows)]
                    if needs_read && !interest_changed {
                        self.pty.reader().finish_read_batch();
                    }
                }

                // A transport failure during the drain must not lose a reaped exit status.
                if let Some(status) = pending_exit {
                    self.event_proxy.send_event(Event::ChildExit(status));
                }
                let _ = self.pty.deregister(&self.poll);
            })
            .expect("failed to spawn local graphics event loop")
    }

    fn send_read_report(&self, report: LocalPtyReadReport) {
        if report.raw_bytes > 0
            || report.parsed_bytes > 0
            || report.budget_exhausted
            || report.recording_backpressured
        {
            self.stats_tx.publish(report);
        }
    }
}

struct Writing {
    permit: InputPermit,
    source: Cow<'static, [u8]>,
    written: usize,
    modem_completion: Option<(ModemTransfer, usize)>,
    tmux_epoch: Option<u64>,
    tmux_reply: Option<crate::tmux::ReplyTag>,
    shell_completion: Option<(String, oneshot::Sender<()>)>,
    observed: Option<Box<LocalObservedInput>>,
}

pub(crate) struct LocalGraphicsNotifier(pub(crate) LocalGraphicsEventLoopSender);

impl Notify for LocalGraphicsNotifier {
    fn notify<B>(&self, bytes: B)
    where
        B: Into<Cow<'static, [u8]>>,
    {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.0.send(LocalGraphicsMsg::Input(bytes));
        }
    }
}

impl OnResize for LocalGraphicsNotifier {
    fn on_resize(&mut self, window_size: WindowSize) {
        let _ = self
            .0
            .send(LocalGraphicsMsg::Resize(window_size, None, None));
    }
}

#[derive(Debug)]
pub(crate) enum EventLoopSendError {
    Io(io::Error),
    Full(Box<mpsc::SendError<LocalGraphicsMsg>>),
    Send(Box<mpsc::SendError<LocalGraphicsMsg>>),
}

impl Display for EventLoopSendError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Full(_) => io::Error::from(ErrorKind::WouldBlock).fmt(f),
            Self::Send(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EventLoopSendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => error.source(),
            Self::Full(_) => None,
            Self::Send(error) => error.source(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct LocalGraphicsEventLoopSender {
    sender: Sender<QueuedCommand>,
    input_space: Arc<tokio::sync::Semaphore>,
    poller: Arc<Poller>,
}

impl LocalGraphicsEventLoopSender {
    pub(crate) async fn write_shell_input(&self, token: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let (written, complete) = oneshot::channel();
        self.send(LocalGraphicsMsg::ShellInput {
            token: token.to_owned(),
            bytes: Zeroizing::new(bytes.to_vec()),
            written,
        })
        .map_err(|_| anyhow::anyhow!("Local shell channel closed"))?;
        complete
            .await
            .map_err(|_| anyhow::anyhow!("Local shell channel closed during write"))
    }

    pub(crate) fn close_shell_channel(&self, token: &str) {
        let _ = self.send(LocalGraphicsMsg::CloseShell(token.to_owned()));
    }

    pub(crate) fn send(&self, msg: LocalGraphicsMsg) -> Result<(), EventLoopSendError> {
        // Admission covers both the command queue and short writes in the PTY
        // thread. Always leave control messages (notably shutdown) reachable.
        let charge = match &msg {
            LocalGraphicsMsg::Input(bytes) => Some(bytes.len()),
            LocalGraphicsMsg::ControlInput(commands, _) => Some(
                commands
                    .iter()
                    .map(|cmd| cmd.len() + std::mem::size_of::<Writing>())
                    .sum(),
            ),
            LocalGraphicsMsg::ShellInput { bytes, .. } => Some(bytes.len()),
            LocalGraphicsMsg::ObservedInput(input) => Some(input.bytes.len()),
            _ => None,
        };
        let permit = if let Some(len) = charge {
            let charge = len.max(1024).min(INPUT_BUDGET) as u32;
            let Ok(permit) = self.input_space.clone().try_acquire_many_owned(charge) else {
                return Err(EventLoopSendError::Full(Box::new(mpsc::SendError(msg))));
            };
            Some(permit)
        } else {
            None
        };
        self.sender
            .send((msg, permit))
            .map_err(|e| EventLoopSendError::Send(Box::new(mpsc::SendError(e.0.0))))?;
        self.poller.notify().map_err(EventLoopSendError::Io)
    }
}

struct LocalGraphicsState {
    shell_channel: Option<crate::shell_channel::ShellChannelSink>,
    protocol: LocalProtocolReplies,
    priority_writes: VecDeque<Writing>,
    write_list: VecDeque<Writing>,
    writing: Option<Writing>,
    engine: TerminalEngine,
    utf8_guard: Utf8ResidualGuard,
    magic_scan: MagicScanWindow,
    output_processor: Option<TerminalOutputProcessor>,
    manual: crate::output::ManualCapture,
    output_capture: crate::OutputCapture,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<Rc<RefCell<RecordingOutput>>>,
    trigger_stream: Option<oxideterm_terminal_triggers::TerminalTriggerStream>,
    output_decoder: TerminalOutputDecoder,
    privilege_prompt: TerminalPrivilegePromptStream,
    encoding_detector: EncodingMismatchDetector,
    shell_integration: TerminalShellIntegration,
    modem_consumer: ModemConsumer,
    tmux_controller: Option<crate::tmux::TmuxController>,
}

impl LocalGraphicsState {
    fn new(
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        modem_wake: Arc<dyn Fn() + Send + Sync + 'static>,
        tmux_controller: crate::tmux::TmuxController,
        recording_sink: Option<oxideterm_audit::RecordingSink>,
        protocol_rx: crossbeam_channel::Receiver<Event>,
    ) -> Self {
        let recording_pending = recording_sink
            .as_ref()
            .map(|sink| Rc::new(RefCell::new(RecordingOutput::new(sink.clone()))));
        Self {
            shell_channel: None,
            protocol: LocalProtocolReplies {
                rx: protocol_rx,
                palette: TerminalPalette::default(),
            },
            priority_writes: VecDeque::new(),
            write_list: VecDeque::new(),
            writing: None,
            engine: TerminalEngine::new(graphics_options),
            utf8_guard: Utf8ResidualGuard::default(),
            magic_scan: MagicScanWindow::default(),
            output_processor: None,
            manual: Default::default(),
            output_capture: crate::OutputCapture::default(),
            recording_sink,
            recording_pending,
            trigger_stream: None,
            output_decoder: TerminalOutputDecoder::new(encoding),
            privilege_prompt: TerminalPrivilegePromptStream::default(),
            encoding_detector: EncodingMismatchDetector::new(encoding),
            shell_integration: TerminalShellIntegration::default(),
            modem_consumer: ModemConsumer::with_wake(modem_wake),
            tmux_controller: Some(tmux_controller),
        }
    }

    fn flush_recording(&self) -> bool {
        self.recording_pending
            .as_ref()
            .is_none_or(|pending| pending.borrow_mut().flush())
    }

    fn shell_channel_active(&self) -> bool {
        self.shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
    }

    fn owns_shell_channel(&self, token: &str) -> bool {
        self.shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active() && sink.matches_token(token))
    }

    fn set_encoding(&mut self, encoding: TerminalEncoding) {
        self.output_decoder.set_encoding(encoding);
        self.privilege_prompt = TerminalPrivilegePromptStream::default();
        self.encoding_detector.set_encoding(encoding);
        if let Some(controller) = self.tmux_controller.as_mut() {
            controller.set_encoding(encoding);
        }
    }

    fn process_output<'a>(&self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        let Some(processor) = &self.output_processor else {
            return Cow::Borrowed(bytes);
        };
        // Output processors sit before UTF-8 buffering and ANSI parsing so
        // transformed bytes, including suppression, are what the terminal sees.
        Cow::Owned(processor(bytes))
    }

    fn ensure_next(&mut self) {
        if self.writing.is_none() {
            self.goto_next();
        }
    }

    fn goto_next(&mut self) {
        self.writing = self
            .priority_writes
            .pop_front()
            .or_else(|| self.write_list.pop_front());
    }

    fn take_current(&mut self) -> Option<Writing> {
        self.writing.take()
    }

    fn needs_write(&self) -> bool {
        self.writing.is_some() || !self.priority_writes.is_empty() || !self.write_list.is_empty()
    }

    fn set_current(&mut self, next: Option<Writing>) {
        self.writing = next;
    }

    fn push_priority_write(&mut self, bytes: Cow<'static, [u8]>) {
        if bytes.is_empty() {
            return;
        }

        self.priority_writes.push_back(Writing::new(bytes));
        self.ensure_next();
    }

    fn push_priority_writes(&mut self, writes: Vec<Cow<'static, [u8]>>) {
        // Protocol replies preempt ordinary input while retaining their wire order.
        for bytes in writes {
            if !bytes.is_empty() {
                self.priority_writes.push_back(Writing::new(bytes));
            }
        }
        self.ensure_next();
    }

    fn push_tmux_writes(
        &mut self,
        commands: Vec<Vec<u8>>,
        replies: impl IntoIterator<Item = crate::tmux::ReplyTag>,
        mut permit: InputPermit,
    ) {
        let count = commands.len();
        for (i, (bytes, reply)) in commands.into_iter().zip(replies).enumerate() {
            let mut writing = Writing::new(Cow::Owned(bytes));
            writing.tmux_epoch = self.tmux_controller.as_ref().map(|c| c.epoch());
            writing.tmux_reply = Some(reply);
            // FIFO order keeps the entire batch charged until the final short write.
            if i + 1 == count {
                writing.permit = permit.take();
            }
            self.priority_writes.push_back(writing);
        }
        self.ensure_next();
    }

    fn push_modem_write(&mut self, bytes: Vec<u8>, transfer: ModemTransfer) {
        if bytes.is_empty() {
            return;
        }
        self.priority_writes
            .push_back(Writing::new_modem(bytes, transfer));
        self.ensure_next();
    }

    fn has_modem_write(&self) -> bool {
        self.writing.as_ref().is_some_and(Writing::is_modem)
            || self.priority_writes.iter().any(Writing::is_modem)
            || self.write_list.iter().any(Writing::is_modem)
    }
}

impl Writing {
    fn new(source: Cow<'static, [u8]>) -> Self {
        Self {
            source,
            permit: None,
            written: 0,
            modem_completion: None,
            tmux_epoch: None,
            tmux_reply: None,
            shell_completion: None,
            observed: None,
        }
    }

    fn new_modem(source: Vec<u8>, transfer: ModemTransfer) -> Self {
        let byte_len = source.len();
        Self {
            source: Cow::Owned(source),
            permit: None,
            written: 0,
            modem_completion: Some((transfer, byte_len)),
            tmux_epoch: None,
            tmux_reply: None,
            shell_completion: None,
            observed: None,
        }
    }

    fn advance(&mut self, amount: usize) {
        self.written += amount;
    }

    fn abort_tmux_line(&mut self) -> bool {
        if self.tmux_epoch.is_none() || self.written == 0 || self.source[self.written - 1] == b'\n'
        {
            return false;
        }
        // The outer control reader parses one LF-delimited line at a time.
        // A bare LF would execute the partial send-keys. An invalid octal
        // escape makes tmux reject that line, without forwarding more keys.
        let mut abort = Self::new(Cow::Borrowed(b" \\400\n"));
        abort.tmux_epoch = self.tmux_epoch;
        abort.tmux_reply = Some(crate::tmux::ReplyTag::AbortedLine);
        abort.permit = self.permit.take();
        *self = abort;
        true
    }

    fn write_next(&self, writer: &mut (impl Write + ?Sized)) -> Option<io::Result<usize>> {
        if self
            .observed
            .as_ref()
            .is_some_and(|input| input.cancelled.is_cancelled() || input.reply.is_closed())
        {
            None
        } else {
            Some(writer.write(self.remaining_bytes()))
        }
    }

    fn remaining_bytes(&self) -> &[u8] {
        &self.source[self.written..]
    }

    fn finished(&self) -> bool {
        self.written >= self.source.len()
    }

    fn is_modem(&self) -> bool {
        self.modem_completion.is_some()
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        if self.tmux_epoch.is_some()
            && self.observed.is_none()
            && let Cow::Owned(bytes) = &mut self.source
        {
            bytes.zeroize();
        }
        if let Some(input) = self.observed.take() {
            use crate::ObservedInputOutcome::*;
            let outcome = if self.finished() {
                Accepted
            } else if self.written > 0 {
                PartiallyDelivered
            } else {
                Rejected
            };
            let _ = input.reply.send(outcome);
            if let Cow::Owned(bytes) = &mut self.source {
                bytes.zeroize();
            }
        }
        if let Some((_, written)) = self.shell_completion.take() {
            if self.finished() {
                let _ = written.send(());
            }
            if let Cow::Owned(bytes) = &mut self.source {
                bytes.zeroize();
            }
        }
        let Some((transfer, byte_len)) = self.modem_completion.take() else {
            return;
        };
        if self.finished() {
            transfer.complete_server_write(byte_len);
        } else {
            // A partial PTY frame cannot be retried safely; cancel the protocol
            // and release its in-flight capacity as the transport is going away.
            transfer.complete_server_write(byte_len);
            transfer.stop();
        }
    }
}

struct PeekableReceiver<T> {
    rx: Receiver<T>,
    peeked: Option<T>,
}

impl<T> PeekableReceiver<T> {
    fn new(rx: Receiver<T>) -> Self {
        Self { rx, peeked: None }
    }

    fn peek(&mut self) -> Option<&T> {
        if self.peeked.is_none() {
            self.peeked = self.rx.try_recv().ok();
        }
        self.peeked.as_ref()
    }

    fn recv(&mut self) -> Option<T> {
        if self.peeked.is_some() {
            self.peeked.take()
        } else {
            match self.rx.try_recv() {
                Err(TryRecvError::Disconnected) => panic!("local graphics event loop closed"),
                result => result.ok(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_modem_transfer::ModemIo;

    #[test]
    fn local_backpressure_keeps_shutdown_reachable_until_both_queues_drain() {
        let (tx, rx) = mpsc::channel();
        let sender = LocalGraphicsEventLoopSender {
            sender: tx,
            poller: Arc::new(Poller::new().unwrap()),
            input_space: Arc::new(tokio::sync::Semaphore::new(1024)),
        };
        let (wake, activity) = crate::activity::terminal_activity_channel();
        let (output, consumer) = backlog::output_channel(
            |_: &u8| crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            wake,
        );
        output.send(7).unwrap();
        assert!(!output.ready());
        assert_eq!(
            futures_util::FutureExt::now_or_never(activity.notified()),
            Some(true)
        );
        let input = || LocalGraphicsMsg::Input(Cow::Borrowed(b"abc"));
        sender.send(input()).unwrap();
        let (_, in_flight) = rx.try_recv().unwrap();
        assert!(matches!(
            sender.send(input()),
            Err(EventLoopSendError::Full(_))
        ));
        let batch = || {
            LocalGraphicsMsg::ControlInput(
                vec![b"begin".to_vec(), b"end".to_vec()],
                vec![
                    crate::tmux::ExternalReply::Ignore,
                    crate::tmux::ExternalReply::Ignore,
                ],
            )
        };
        assert!(matches!(
            sender.send(batch()),
            Err(EventLoopSendError::Full(_))
        ));
        sender.send(LocalGraphicsMsg::Shutdown).unwrap();
        assert!(matches!(
            rx.try_recv(),
            Ok((LocalGraphicsMsg::Shutdown, None))
        ));
        drop(in_flight);
        sender.send(batch()).unwrap();
        assert!(
            matches!(rx.try_recv(), Ok((LocalGraphicsMsg::ControlInput(commands, replies), _))
            if commands == [b"begin".to_vec(), b"end".to_vec()] && replies.len() == 2)
        );
        sender.send(input()).unwrap();
        assert!(
            matches!(rx.try_recv(), Ok((LocalGraphicsMsg::Input(bytes), _)) if bytes.as_ref() == b"abc")
        );
        assert_eq!(consumer.try_recv(&sender).unwrap(), 7);
        assert!(output.ready());
    }

    #[test]
    fn observed_local_short_write_discards_the_cancelled_suffix() {
        let (reply, receipt) = oneshot::channel();
        let cancelled = tokio_util::sync::CancellationToken::new();
        let mut writing = Writing::new(Cow::Owned(b"abcdef".to_vec()));
        writing.observed = Some(Box::new(LocalObservedInput {
            bytes: Default::default(),
            tmux_epoch: None,
            tmux_replies: Default::default(),
            observed: (0, 0, 0),
            input_version: Default::default(),
            cancelled: cancelled.clone(),
            reply,
        }));
        let mut delivered = [0; 6];
        let n = writing
            .write_next(&mut &mut delivered[..2])
            .unwrap()
            .unwrap();
        writing.advance(n);
        cancelled.cancel();
        assert!(writing.write_next(&mut &mut delivered[n..]).is_none());
        drop(writing);
        assert_eq!(delivered, *b"ab\0\0\0\0");
        assert_eq!(
            receipt.blocking_recv().unwrap(),
            crate::ObservedInputOutcome::PartiallyDelivered
        );

        // A partial outer command must neither execute nor absorb the next command.
        let mut routed = Writing::new(Cow::Owned(b"send-keys -H -t %1 61 62\n".to_vec()));
        routed.tmux_epoch = Some(1);
        assert!(!routed.abort_tmux_line());
        let mut wire = [0; b"send-keys -H -t %1 61".len()];
        let n = routed.write_next(&mut &mut wire[..]).unwrap().unwrap();
        routed.advance(n);
        assert!(routed.abort_tmux_line());
        let mut output = wire.to_vec();
        let n = routed.write_next(&mut output).unwrap().unwrap();
        routed.advance(n);
        assert_eq!(output, b"send-keys -H -t %1 61 \\400\n");
        assert!(!routed.abort_tmux_line());
    }

    #[test]
    fn completed_local_modem_write_releases_backpressure_on_drop() {
        let mut transfer = ModemTransfer::new(b"");
        transfer.write_all(b"frame").unwrap();
        let bytes = transfer.take_server_write().expect("queued frame");
        let mut writing = Writing::new_modem(bytes, transfer.clone());
        writing.advance(writing.remaining_bytes().len());

        drop(writing);

        assert!(transfer.server_writes_drained());
    }

    #[test]
    fn partial_local_modem_write_cancels_the_transfer() {
        let mut transfer = ModemTransfer::new_with_wake_and_cancel(b"", None, b"protocol-cancel");
        transfer.write_all(b"frame").unwrap();
        let bytes = transfer.take_server_write().expect("queued frame");
        let mut writing = Writing::new_modem(bytes, transfer.clone());
        writing.advance(1);

        drop(writing);

        assert_eq!(
            transfer.take_server_write().as_deref(),
            Some(b"protocol-cancel".as_slice())
        );
    }
}
