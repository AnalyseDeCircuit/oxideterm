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
    pub(super) emit_output: bool,
}

/// Host notices are complete UTF-8, not wire fragments. Keep them separate
/// from the peer parser, output decoder and recording policy.
pub(super) fn display_notice(
    shell: &mut TerminalShellIntegration,
    term: &FairMutex<Term<LocalEventListener>>,
    events: &mut Vec<TerminalEvent>,
    bytes: &[u8],
) {
    TerminalEngine::dispatch_notice(&mut term.lock(), bytes, |parser, term, bytes| {
        shell.advance(parser, term, bytes, |event| events.push(event));
    });
}

impl SessionDisplay<'_> {
    /// Return protocol replies in wire order, after releasing the grid lock.
    #[must_use]
    pub(super) fn dispatch(
        mut self,
        engine: &mut TerminalEngine,
        grid: &FairMutex<Term<LocalEventListener>>,
        resize: TerminalResize,
        input: Input<'_>,
        mut record: impl FnMut(&[u8]),
    ) -> Vec<Vec<u8>> {
        let size = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let mut local_decoder = None;
        if matches!(input, Input::Local(_)) {
            self.recording = None;
            self.emit_output = false;
            if let Some((_, decoder)) = &self.decoder {
                local_decoder = Some(TerminalOutputDecoder::new(decoder.encoding()));
            }
        }
        let mut replies = Vec::new();
        let mut term = grid.lock();
        engine.dispatch(
            &mut term,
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
                    let mut decoded = if let Some(decoder) = &mut local_decoder {
                        decoder.decode_to_utf8_bytes(bytes)
                    } else if let Some((detector, decoder)) = &mut self.decoder {
                        let (hint, checked) = detector.observe_checked(bytes);
                        valid = checked;
                        if let Some(hint) = hint {
                            self.events.push(TerminalEvent::EncodingHint(hint));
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
                        decoded = Cow::Owned(ingress.normalize(&decoded, *ending));
                        valid = None;
                    }
                    if let Some(stream) = &mut self.triggers {
                        let matched = |m| self.events.push(TerminalEvent::TriggerMatched(m));
                        match valid {
                            Some(text) => stream.observe_validated(text, matched),
                            None => stream.observe_bytes(&decoded, matched),
                        }
                    }
                    if let Some(prompts) = &mut self.prompts {
                        let changes = match valid {
                            Some(text) => prompts.observe_validated(text),
                            None => prompts.observe(&decoded),
                        };
                        for change in changes {
                            self.events.push(TerminalEvent::PrivilegePrompt(change));
                        }
                    }
                    let emit = |event| self.events.push(event);
                    let capture = self.emit_output
                        || self
                            .recording
                            .is_some_and(oxideterm_audit::RecordingSink::is_enabled);
                    let input = oxideterm_terminal_engine::ShellInput::new(&decoded, valid, proof);
                    let output = self
                        .shell
                        .advance_observed(parser, term, input, capture, emit);
                    if !output.is_empty() {
                        record(&output);
                        if self.emit_output {
                            self.events.push(TerminalEvent::Output(output));
                        }
                    }
                }
                Dispatch::Reply(bytes) => replies.push(bytes),
            },
        );
        replies
    }
}
