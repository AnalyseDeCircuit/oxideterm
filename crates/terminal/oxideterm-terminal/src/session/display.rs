use super::*;
use std::borrow::Cow;

/// Session-owned observers for a single dispatch. The engine has no access
/// to transport writers, recording sinks, or the SSH connection registry.
pub(super) struct SessionDisplay<'a> {
    pub(super) shell: &'a mut TerminalShellIntegration,
    pub(super) graphics: &'a mut TerminalGraphicsState,
    pub(super) events: &'a mut Vec<TerminalEvent>,
    pub(super) triggers: Option<&'a mut oxideterm_terminal_triggers::TerminalTriggerStream>,
    pub(super) decoder: Option<(
        &'a mut EncodingMismatchDetector,
        &'a mut TerminalOutputDecoder,
    )>,
    pub(super) line_endings: Option<(&'a mut LineEndingIngress, SerialLineEnding)>,
    pub(super) prompts: Option<&'a mut crate::privilege_prompt::TerminalPrivilegePromptStream>,
    pub(super) recording: Option<&'a oxideterm_audit::RecordingSink>,
    pub(super) manual: &'a crate::output::ManualCapture,
    pub(super) capture: crate::OutputCapture,
}

/// Host notices are complete UTF-8, not wire fragments. Keep them separate
/// from the peer parser, output decoder and recording policy.
pub(super) fn display_notice(
    shell: &mut TerminalShellIntegration,
    term: &FairMutex<Term<LocalEventListener>>,
    events: &mut Vec<TerminalEvent>,
    bytes: &[u8],
    capture: crate::OutputCapture,
    manual: &crate::output::ManualCapture,
) {
    TerminalEngine::dispatch_notice(&mut term.lock(), bytes, |parser, term, bytes| {
        if !capture.printable && !capture.raw && !manual.enabled() {
            shell.advance(parser, term, bytes, |event| events.push(event));
            return;
        }
        let wire = shell.advance_display(
            parser,
            term,
            oxideterm_terminal_engine::ShellInput::new(bytes, None, None),
            capture.raw || manual.enabled(),
            None,
            capture.printable,
            &mut crate::output::Delivery::new(None, &mut |event| events.push(event)),
        );
        if !wire.is_empty() {
            if capture.raw {
                manual.output(&wire);
                events.push(TerminalEvent::Output(wire));
            } else {
                manual.output_owned(wire);
            }
        }
    });
}

impl SessionDisplay<'_> {
    /// Return protocol replies in wire order, after releasing the grid lock.
    #[must_use]
    pub(super) fn dispatch(
        self,
        engine: &mut TerminalEngine,
        grid: &FairMutex<Term<LocalEventListener>>,
        resize: TerminalResize,
        input: Input<'_>,
        record: impl FnMut(&[u8]),
    ) -> Vec<Vec<u8>> {
        self.dispatch_with_login(engine, grid, resize, input, None, None, None, record)
    }

    pub(super) fn dispatch_with_login(
        mut self,
        engine: &mut TerminalEngine,
        grid: &FairMutex<Term<LocalEventListener>>,
        resize: TerminalResize,
        input: Input<'_>,
        checked: Option<crate::output::ScannedText<'_>>,
        login: Option<&mut crate::login::Run>,
        deferred: Option<&mut crate::output::PendingScans>,
        mut record: impl FnMut(&[u8]),
    ) -> Vec<Vec<u8>> {
        let size = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let manual = (!matches!(input, Input::Local(_))).then_some(self.manual);
        engine.set_utf8_wire(
            self.decoder
                .as_ref()
                .is_none_or(|(_, d)| d.encoding().is_utf8()),
        );
        let mut local_decoder = None;
        if matches!(input, Input::Local(_)) {
            self.recording = None;
            self.capture = crate::OutputCapture::default();
            if let Some((_, decoder)) = &self.decoder {
                local_decoder = Some(TerminalOutputDecoder::new(decoder.encoding()));
            }
        }
        let mut replies = Vec::new();
        let initial_events = self.events.len();
        let mut emit = |event| self.events.push(event);
        let mut delivery = crate::output::Delivery::new(self.triggers, &mut emit);
        if !matches!(input, Input::Local(_)) {
            delivery.login = login;
        }
        // One verbatim block has no embedded grid-dependent events. Preserve
        // the ingress proof and decode it before contending with the renderer.
        let mut prepared = None;
        let input = if let Input::Bytes(bytes) = input {
            let input = crate::output::prepare_output(engine, bytes, checked);
            if matches!(input, Input::Prepared(_))
                && let Some((detector, decoder)) = &mut self.decoder
            {
                let (hint, checked) = detector
                    .observe_with_text(bytes, checked.map(crate::output::ScannedText::text));
                if let Some(hint) = hint {
                    delivery.emit(TerminalEvent::EncodingHint(hint));
                }
                prepared = Some((decoder.decode_to_utf8_bytes(bytes), checked));
            }
            input
        } else {
            input
        };
        let term = engine.dispatch_locked(
            || grid.lock(),
            size,
            input,
            GraphicsTarget::Direct(self.graphics),
            |segment| match segment {
                Dispatch::Text {
                    parser,
                    term,
                    bytes,
                    proof,
                } => {
                    let mut valid = None;
                    let mut decoded = if let Some((decoded, checked)) = prepared.take() {
                        valid = checked;
                        decoded
                    } else if let Some(decoder) = &mut local_decoder {
                        decoder.decode_to_utf8_bytes(bytes)
                    } else if let Some((detector, decoder)) = &mut self.decoder {
                        let (hint, checked) = detector.observe_checked(bytes);
                        valid = checked;
                        if let Some(hint) = hint {
                            delivery.emit(TerminalEvent::EncodingHint(hint));
                        }
                        decoder.decode_to_utf8_bytes(bytes)
                    } else {
                        Cow::Borrowed(bytes)
                    };
                    // Telnet normalizes display text after graphics separation.
                    // Raw serial modes already normalize before display dispatch.
                    if let Some((ingress, ending)) = &mut self.line_endings
                        && *ending != SerialLineEnding::None
                    {
                        let normalized = ingress.normalize(&decoded, *ending);
                        if let Some((_, decoder)) = &mut self.decoder {
                            decoder.recycle(decoded);
                        }
                        decoded = Cow::Owned(normalized);
                        valid = None;
                    }
                    let input = oxideterm_terminal_engine::ShellInput::new(&decoded, valid, proof);
                    let capture = self.capture.raw
                        || manual.is_some_and(|m| m.enabled())
                        || self
                            .recording
                            .is_some_and(oxideterm_audit::RecordingSink::is_enabled);
                    let output = self.shell.advance_display(
                        parser,
                        term,
                        input,
                        capture,
                        self.prompts.as_deref_mut(),
                        self.capture.printable,
                        &mut delivery,
                    );
                    if let Some((_, decoder)) = &mut self.decoder {
                        decoder.recycle(decoded);
                    }
                    if !output.is_empty() {
                        record(&output);
                        if self.capture.raw {
                            if let Some(m) = manual {
                                m.output(&output);
                            }
                            delivery.emit(TerminalEvent::Output(output));
                        } else if let Some(m) = manual {
                            self.shell.recycle_capture(m.output_owned(output));
                        }
                    }
                }
                Dispatch::Flush { parser, term } => {
                    self.shell.advance_display(
                        parser,
                        term,
                        oxideterm_terminal_engine::ShellInput::sync_flush(),
                        false,
                        self.prompts.as_deref_mut(),
                        self.capture.printable,
                        &mut delivery,
                    );
                }
                Dispatch::Reply(bytes) => replies.push(bytes),
            },
        );
        drop(term);
        if let Some(queue) = deferred {
            delivery.defer(queue, initial_events);
        } else {
            delivery.finish();
        }
        replies
    }
}
