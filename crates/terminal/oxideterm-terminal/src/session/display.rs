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
        let mut replies = Vec::new();
        let mut term = grid.lock();
        engine.dispatch(&mut term, size, input, |segment| match segment {
            Dispatch::Text {
                parser,
                term,
                bytes,
            } => {
                let mut decoded = if let Some((detector, decoder)) = &mut self.decoder {
                    if let Some(hint) = detector.observe(bytes) {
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
                }
                if let Some(stream) = &mut self.triggers {
                    stream.observe_bytes(&decoded, |matched| {
                        self.events.push(TerminalEvent::TriggerMatched(matched))
                    });
                }
                if let Some(prompts) = &mut self.prompts {
                    for change in prompts.observe(&decoded) {
                        self.events.push(TerminalEvent::PrivilegePrompt(change));
                    }
                }
                let emit = |event| self.events.push(event);
                if self.emit_output
                    || self
                        .recording
                        .is_some_and(oxideterm_audit::RecordingSink::is_enabled)
                {
                    // Only the engine's filtered stream is safe to persist.
                    let (_, output) = self
                        .shell
                        .advance_with_recording(parser, term, &decoded, emit);
                    if !output.is_empty() {
                        record(&output);
                        if self.emit_output {
                            self.events.push(TerminalEvent::Output(output));
                        }
                    }
                } else {
                    self.shell.advance(parser, term, &decoded, emit);
                }
            }
            Dispatch::Graphics(event) => {
                if let Some(response) = self.graphics.handle_event(event) {
                    replies.push(response);
                }
            }
        });
        replies
    }
}
