// SPDX-License-Identifier: Apache-2.0

//! Cloneable remote terminal state for reconstructing SSP updates from history.

use fernomade_wire::{
    ByteRun, Instruction, InstructionBatch, Marker, SessionControl, ViewportSize,
};
use oxideterm_terminal_engine_core::parser::ByteParser;
use std::fmt;
use std::sync::{Arc, Weak};

mod snapshot;
pub use snapshot::{Cell, Color, MouseProtocolEncoding, MouseProtocolMode, Screen};

/// Maximum `HostBytes` retained by one logical terminal history.
pub const MAX_RETAINED_HOST_BYTES: usize = 16 * 1024 * 1024;
/// Maximum parser-affecting operations retained by one logical terminal history.
pub const MAX_RETAINED_OPERATIONS: usize = 65_536;

// Bound both buffers before allocating rows, independently of the wire integer width.
const MAX_VIEWPORT_CELLS: u64 = 1 << 20;

/// Operations retained for incremental delivery between SSP states.
#[derive(Clone, Debug, Eq, PartialEq)]
enum StateOperation {
    HostBytes(Vec<u8>),
    Resize { columns: u16, rows: u16 },
    SessionControl(SessionControl),
}

struct HistoryNode {
    parent: Option<Arc<Self>>,
    operation: StateOperation,
}

impl Drop for HistoryNode {
    fn drop(&mut self) {
        // A full history can exceed the thread stack when the last branch retires.
        let mut parent = self.parent.take();
        while let Some(mut node) = parent.and_then(Arc::into_inner) {
            parent = node.parent.take();
        }
    }
}

#[derive(Clone, Default)]
struct StateHistory {
    tail: Option<Arc<HistoryNode>>,
    checkpoint: Option<Weak<HistoryNode>>,
    operation_count: usize,
    retained_bytes: usize,
}

impl StateHistory {
    fn push(&mut self, operation: StateOperation) {
        self.tail = Some(Arc::new(HistoryNode {
            parent: self.tail.take(),
            operation,
        }));
        self.operation_count += 1;
    }

    fn same_checkpoint(&self, other: &Self) -> bool {
        match (&self.checkpoint, &other.checkpoint) {
            (None, None) => true,
            (Some(a), Some(b)) => a.ptr_eq(b),
            _ => false,
        }
    }

    // Stop at the first shared node. Rebuilding from an older SSP base may
    // split the same byte run differently, so normalize only the two tails.
    fn divergent_tails(&self, base: &Self) -> (Vec<StateOperation>, Vec<StateOperation>, bool) {
        let mut left = self.tail.as_deref();
        let mut right = base.tail.as_deref();
        let mut target = Vec::new();
        let mut delivered = Vec::new();
        let common_checkpoint = self.same_checkpoint(base);
        if !common_checkpoint {
            // Compaction does not keep the old chain alive. An older delivered
            // branch can still own the exact node that became our checkpoint.
            if let Some(checkpoint) = &self.checkpoint {
                while let Some(node) = right {
                    if std::ptr::eq(node, checkpoint.as_ptr()) {
                        break;
                    }
                    delivered.push(&node.operation);
                    right = node.parent.as_deref();
                }
            }
            let matched = self.checkpoint.is_some() && right.is_some();
            while let Some(node) = left {
                target.push(&node.operation);
                left = node.parent.as_deref();
            }
            if !matched {
                while let Some(node) = right {
                    delivered.push(&node.operation);
                    right = node.parent.as_deref();
                }
            }
            return (Self::canonical(target), Self::canonical(delivered), matched);
        }

        let mut a = self.operation_count;
        let mut b = base.operation_count;
        while a != 0 || b != 0 {
            if a == b && left.zip(right).is_some_and(|(l, r)| std::ptr::eq(l, r)) {
                break;
            }
            if a >= b
                && let Some(node) = left
            {
                target.push(&node.operation);
                left = node.parent.as_deref();
                a -= 1;
            } else if let Some(node) = right {
                delivered.push(&node.operation);
                right = node.parent.as_deref();
                b -= 1;
            }
        }
        (Self::canonical(target), Self::canonical(delivered), true)
    }

    fn canonical(operations: Vec<&StateOperation>) -> Vec<StateOperation> {
        let mut canonical = Vec::new();
        for operation in operations.into_iter().rev() {
            match (canonical.last_mut(), operation) {
                (Some(StateOperation::HostBytes(previous)), StateOperation::HostBytes(bytes)) => {
                    previous.extend_from_slice(bytes);
                }
                _ => canonical.push(operation.clone()),
            }
        }
        canonical
    }
}

/// A cloneable logical terminal state, including incomplete parser input.
#[derive(Clone)]
pub struct RemoteTerminalState {
    parser: ByteParser,
    screen: Screen,
    history: StateHistory,
    viewport: ViewportSize,
    echo_ack: Option<u64>,
}

impl RemoteTerminalState {
    /// Creates an empty state with a nonzero initial viewport.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidViewport`] for empty or oversized grids.
    pub fn new(columns: u16, rows: u16) -> Result<Self, StateError> {
        validate_viewport(u64::from(columns), u64::from(rows))?;
        Ok(Self {
            parser: ByteParser::default(),
            screen: Screen::empty(rows, columns),
            history: StateHistory::default(),
            viewport: ViewportSize {
                columns: u64::from(columns),
                rows: u64::from(rows),
            },
            echo_ack: None,
        })
    }

    /// Applies one decoded instruction batch in instruction order.
    ///
    /// The batch is validated before mutation, so an invalid viewport cannot
    /// leave a partially applied state.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid viewport, a history limit, or a
    /// decreasing echo acknowledgement.
    pub fn apply(&mut self, batch: &InstructionBatch) -> Result<(), StateError> {
        for instruction in &batch.instructions {
            if let Some(viewport) = instruction.viewport {
                validate_viewport(viewport.columns, viewport.rows)?;
            }
        }
        let mut echo_ack = self.echo_ack;
        for marker in batch
            .instructions
            .iter()
            .filter_map(|instruction| instruction.marker)
        {
            if echo_ack.is_some_and(|current| marker.value < current) {
                return Err(StateError::EchoAckRegression);
            }
            echo_ack = Some(marker.value);
        }

        let (bytes, operations) = history_growth(batch, self.viewport)?;
        if validate_history_size(
            self.history.retained_bytes,
            self.history.operation_count,
            bytes,
            operations,
        )
        .is_err()
        {
            validate_history_size(0, 0, bytes, operations)?;
            // The live parser and both grids are the checkpoint, including partial controls.
            self.history = StateHistory {
                checkpoint: self.history.tail.as_ref().map(Arc::downgrade),
                ..StateHistory::default()
            };
        }

        for instruction in &batch.instructions {
            if let Some(bytes) = &instruction.bytes {
                self.apply_host_bytes(&bytes.value);
            }
            if let Some(viewport) = instruction.viewport {
                let columns =
                    u16::try_from(viewport.columns).map_err(|_| StateError::InvalidViewport)?;
                let rows = u16::try_from(viewport.rows).map_err(|_| StateError::InvalidViewport)?;
                self.apply_resize(columns, rows);
            }
            if let Some(marker) = instruction.marker {
                self.echo_ack = Some(marker.value);
            }
            if let Some(session_control) = &instruction.session_control {
                self.history.retained_bytes += session_control.payload.len();
                self.history
                    .push(StateOperation::SessionControl(session_control.clone()));
            }
        }
        Ok(())
    }

    /// Returns the modeled terminal screen.
    #[must_use]
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Returns the latest viewport applied to the state.
    #[must_use]
    pub const fn viewport(&self) -> ViewportSize {
        self.viewport
    }

    /// Returns the latest server echo acknowledgement, if any.
    #[must_use]
    pub const fn echo_ack(&self) -> Option<u64> {
        self.echo_ack
    }

    /// Returns the number of host and control payload bytes retained for incremental delivery.
    #[must_use]
    pub const fn retained_bytes(&self) -> usize {
        self.history.retained_bytes
    }

    /// Returns the number of parser-affecting operations in this history.
    #[must_use]
    pub const fn operation_count(&self) -> usize {
        self.history.operation_count
    }

    /// Produces only effects not already present in `delivered`.
    ///
    /// SSP reconstruction normally yields a target whose operation history
    /// extends the last delivered state, even when it was rebuilt from an older
    /// base. A diverged history can use a screen diff only when both parsers are
    /// at a ground boundary and their histories contain no state that a screen
    /// diff cannot reconstruct. Otherwise the conservative prefix rule remains
    /// in effect.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::DivergedHistory`] when histories diverge outside
    /// the conservative screen-diff boundary described above.
    pub fn diff_from(&self, delivered: &Self) -> Result<StateDiff, StateError> {
        let (target_operations, delivered_operations, comparable) =
            self.history.divergent_tails(&delivered.history);
        let prefix = if comparable {
            history_suffix_start(&target_operations, &delivered_operations)
        } else {
            Err(StateError::DivergedHistory)
        };
        let mut instructions = match prefix {
            Ok((suffix_start, first_byte_offset)) => target_operations
                .into_iter()
                .skip(suffix_start)
                .enumerate()
                .filter_map(|(index, operation)| match operation {
                    StateOperation::HostBytes(value) => {
                        let offset = if index == 0 { first_byte_offset } else { 0 };
                        let value = if offset == 0 {
                            value
                        } else {
                            value[offset..].to_vec()
                        };
                        (!value.is_empty()).then_some(host_bytes_instruction(value))
                    }
                    StateOperation::Resize { columns, rows } => {
                        Some(viewport_instruction(columns, rows))
                    }
                    StateOperation::SessionControl(control) => {
                        Some(session_control_instruction(control))
                    }
                })
                .collect::<Vec<_>>(),
            Err(StateError::DivergedHistory)
                if self.viewport == delivered.viewport
                    && self.parser.at_boundary()
                    && delivered.parser.at_boundary()
                    && !has_divergent_control(&target_operations, &delivered_operations) =>
            {
                let value = self.screen().state_diff(delivered.screen());
                (!value.is_empty())
                    .then(|| host_bytes_instruction(value))
                    .into_iter()
                    .collect()
            }
            Err(error) => return Err(error),
        };
        if self.echo_ack != delivered.echo_ack {
            if let Some(value) = self.echo_ack {
                instructions.insert(
                    0,
                    Instruction {
                        bytes: None,
                        viewport: None,
                        marker: Some(Marker { value }),
                        session_control: None,
                    },
                );
            }
        }
        Ok(StateDiff {
            batch: InstructionBatch { instructions },
        })
    }

    fn apply_host_bytes(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.screen, bytes);
        if bytes.is_empty() {
            return;
        }
        self.history.retained_bytes += bytes.len();
        self.history.push(StateOperation::HostBytes(bytes.to_vec()));
    }

    fn apply_resize(&mut self, columns: u16, rows: u16) {
        if self.viewport.columns == u64::from(columns) && self.viewport.rows == u64::from(rows) {
            return;
        }
        self.screen.set_size(rows, columns);
        self.viewport = ViewportSize {
            columns: u64::from(columns),
            rows: u64::from(rows),
        };
        self.history.push(StateOperation::Resize { columns, rows });
    }
}

fn history_growth(
    batch: &InstructionBatch,
    initial_viewport: ViewportSize,
) -> Result<(usize, usize), StateError> {
    let mut additional_bytes = 0_usize;
    let mut additional_operations = 0_usize;
    let mut viewport = initial_viewport;
    for instruction in &batch.instructions {
        if let Some(bytes) = &instruction.bytes {
            additional_bytes = additional_bytes
                .checked_add(bytes.value.len())
                .ok_or(StateError::HistoryLimitExceeded)?;
            additional_operations += usize::from(!bytes.value.is_empty());
        }
        if let Some(next_viewport) = instruction.viewport {
            if viewport != next_viewport {
                additional_operations += 1;
                viewport = next_viewport;
            }
        }
        if let Some(control) = &instruction.session_control {
            additional_bytes = additional_bytes
                .checked_add(control.payload.len())
                .ok_or(StateError::HistoryLimitExceeded)?;
            additional_operations += 1;
        }
    }
    Ok((additional_bytes, additional_operations))
}

fn validate_history_size(
    retained_bytes: usize,
    operation_count: usize,
    additional_bytes: usize,
    additional_operations: usize,
) -> Result<(), StateError> {
    let retained_bytes = retained_bytes
        .checked_add(additional_bytes)
        .ok_or(StateError::HistoryLimitExceeded)?;
    let operation_count = operation_count
        .checked_add(additional_operations)
        .ok_or(StateError::HistoryLimitExceeded)?;
    if retained_bytes > MAX_RETAINED_HOST_BYTES || operation_count > MAX_RETAINED_OPERATIONS {
        return Err(StateError::HistoryLimitExceeded);
    }
    Ok(())
}

fn host_bytes_instruction(value: Vec<u8>) -> Instruction {
    Instruction {
        bytes: Some(ByteRun { value }),
        viewport: None,
        marker: None,
        session_control: None,
    }
}

fn viewport_instruction(columns: u16, rows: u16) -> Instruction {
    Instruction {
        bytes: None,
        viewport: Some(ViewportSize {
            columns: u64::from(columns),
            rows: u64::from(rows),
        }),
        marker: None,
        session_control: None,
    }
}

fn session_control_instruction(session_control: SessionControl) -> Instruction {
    Instruction {
        bytes: None,
        viewport: None,
        marker: None,
        session_control: Some(session_control),
    }
}

/// Effects required to advance a host from one delivered state to another.
#[derive(Clone, PartialEq)]
pub struct StateDiff {
    batch: InstructionBatch,
}

impl fmt::Debug for StateDiff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host_bytes = self
            .batch
            .instructions
            .iter()
            .filter_map(|instruction| instruction.bytes.as_ref())
            .map(|bytes| bytes.value.len())
            .sum::<usize>();
        formatter
            .debug_struct("StateDiff")
            .field("instructions", &self.batch.instructions.len())
            .field("host_bytes", &host_bytes)
            .finish()
    }
}

impl StateDiff {
    /// Borrows the ordered `HostBytes` and `EchoAck` instructions.
    #[must_use]
    pub const fn instructions(&self) -> &InstructionBatch {
        &self.batch
    }

    /// Consumes the diff and returns its ordered instructions.
    #[must_use]
    pub fn into_instructions(self) -> InstructionBatch {
        self.batch
    }
}

/// Failure to construct or compare logical terminal states safely.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateError {
    InvalidViewport,
    HistoryLimitExceeded,
    DivergedHistory,
    EchoAckRegression,
}

fn validate_viewport(columns: u64, rows: u64) -> Result<(), StateError> {
    if columns == 0
        || rows == 0
        || u16::try_from(columns).is_err()
        || u16::try_from(rows).is_err()
        || columns * rows > MAX_VIEWPORT_CELLS
    {
        return Err(StateError::InvalidViewport);
    }
    Ok(())
}

fn history_suffix_start(
    target: &[StateOperation],
    delivered: &[StateOperation],
) -> Result<(usize, usize), StateError> {
    for (index, delivered_operation) in delivered.iter().enumerate() {
        let Some(target_operation) = target.get(index) else {
            return Err(StateError::DivergedHistory);
        };
        match (target_operation, delivered_operation) {
            (
                StateOperation::HostBytes(target_bytes),
                StateOperation::HostBytes(delivered_bytes),
            ) if target_bytes.starts_with(delivered_bytes) => {
                if target_bytes.len() != delivered_bytes.len() {
                    if index + 1 != delivered.len() {
                        return Err(StateError::DivergedHistory);
                    }
                    return Ok((index, delivered_bytes.len()));
                }
            }
            (target_operation, delivered_operation) if target_operation == delivered_operation => {}
            _ => return Err(StateError::DivergedHistory),
        }
    }
    Ok((delivered.len(), 0))
}

fn has_divergent_control(target: &[StateOperation], delivered: &[StateOperation]) -> bool {
    // A screen delta cannot replay resizes or session controls. A partial common byte run
    // contains no resize, so the first unequal operation is enough.
    let common = target
        .iter()
        .zip(delivered)
        .take_while(|(a, b)| a == b)
        .count();
    target[common..]
        .iter()
        .chain(&delivered[common..])
        .any(|op| !matches!(op, StateOperation::HostBytes(_)))
}

#[cfg(test)]
mod tests {
    use super::{MAX_RETAINED_HOST_BYTES, RemoteTerminalState, StateError};
    use fernomade_wire::{ByteRun, Instruction, InstructionBatch, Marker, ViewportSize};

    #[test]
    fn old_baseline_reconstruction_does_not_repeat_host_bytes() {
        let mut baseline = state();
        baseline.apply(&bytes_batch(b"A")).expect("A must apply");

        let mut delivered = baseline.clone();
        delivered.apply(&bytes_batch(b"B")).expect("B must apply");

        let mut rebuilt = baseline.clone();
        rebuilt.apply(&bytes_batch(b"BC")).expect("BC must apply");
        let diff = rebuilt
            .diff_from(&delivered)
            .expect("rebuilt history extends delivered history");
        assert_eq!(host_bytes(diff.instructions()), b"C");
        assert_eq!(rebuilt.screen().contents(), "ABC");
    }

    #[test]
    fn clone_preserves_incomplete_utf8_and_csi_input() {
        let mut utf8 = state();
        utf8.apply(&bytes_batch(&[0xe7, 0x95]))
            .expect("UTF-8 prefix must apply");
        let mut utf8_branch = utf8.clone();
        utf8_branch
            .apply(&bytes_batch(&[0x8c]))
            .expect("UTF-8 suffix must apply");
        assert_eq!(utf8_branch.screen().contents(), "界");

        // The old four-byte lookahead could swallow the space after é
        // when the following scalar was incomplete in that lookahead.
        utf8_branch.apply(&bytes_batch(b"\xc3")).unwrap();
        let mut resumed = utf8_branch.clone();
        resumed
            .apply(&bytes_batch(b"\xa9 \xf0\x9f\x9a\x80"))
            .unwrap();
        assert_eq!(resumed.screen().contents(), "界é 🚀");

        let mut csi = state();
        csi.apply(&bytes_batch(b"\x1b[?"))
            .expect("CSI prefix must apply");
        let mut csi_branch = csi.clone();
        csi_branch
            .apply(&bytes_batch(b"1h"))
            .expect("CSI suffix must apply");
        assert!(csi_branch.screen().application_cursor());
    }

    #[test]
    fn clone_preserves_incomplete_osc_input() {
        let mut state = state();
        state
            .apply(&bytes_batch(b"\x1b]2;partial"))
            .expect("OSC prefix must apply");
        let mut branch = state.clone();
        branch
            .apply(&bytes_batch(b" title\x07visible"))
            .expect("OSC suffix must apply");
        assert_eq!(branch.screen().contents(), "visible");
    }

    #[test]
    fn viewport_modes_and_echo_ack_survive_cloning() {
        let mut state = state();
        state
            .apply(&InstructionBatch {
                instructions: vec![Instruction {
                    bytes: Some(ByteRun {
                        value: b"\x1b[?1;2004h".to_vec(),
                    }),
                    viewport: Some(ViewportSize {
                        columns: 100,
                        rows: 40,
                    }),
                    marker: Some(Marker { value: 23 }),
                    session_control: None,
                }],
            })
            .expect("combined instruction must apply");
        let cloned = state.clone();
        assert_eq!(cloned.viewport().columns, 100);
        assert_eq!(cloned.viewport().rows, 40);
        assert_eq!(cloned.echo_ack(), Some(23));
        assert!(cloned.screen().application_cursor());
        assert!(cloned.screen().bracketed_paste());

        let diff = cloned.diff_from(&state).expect("equal states must diff");
        assert!(diff.instructions().instructions.is_empty());

        // Equal final dimensions do not make a resize on one branch replayable.
        let mut other = RemoteTerminalState::new(100, 40).unwrap();
        other.apply(&bytes_batch(b"other")).unwrap();
        assert_eq!(cloned.diff_from(&other), Err(StateError::DivergedHistory));
        assert_eq!(other.diff_from(&cloned), Err(StateError::DivergedHistory));
    }

    #[test]
    fn changed_echo_ack_is_emitted_without_repeating_host_bytes() {
        let mut delivered = state();
        delivered
            .apply(&bytes_batch(b"ready"))
            .expect("bytes apply");
        let mut target = delivered.clone();
        target
            .apply(&InstructionBatch {
                instructions: vec![Instruction {
                    bytes: None,
                    viewport: None,
                    marker: Some(Marker { value: 41 }),
                    session_control: None,
                }],
            })
            .expect("marker applies");
        let instructions = target
            .diff_from(&delivered)
            .expect("target extends delivered")
            .into_instructions()
            .instructions;
        assert_eq!(instructions.len(), 1);
        assert_eq!(instructions[0].marker, Some(Marker { value: 41 }));
        assert!(instructions[0].bytes.is_none());
    }

    #[test]
    fn state_diff_debug_redacts_host_bytes() {
        let delivered = state();
        let mut target = delivered.clone();
        target
            .apply(&bytes_batch(b"state-diff-sentinel"))
            .expect("bytes apply");
        let diff = target.diff_from(&delivered).expect("history extends");
        let output = format!("{diff:?}");
        assert!(!output.contains("state-diff-sentinel"));
        assert!(output.contains("host_bytes: 19"));
    }

    #[test]
    fn diverged_plain_text_converges_through_a_screen_diff() {
        let mut left = state();
        left.apply(&bytes_batch(b"left")).expect("left applies");
        let mut right = state();
        right.apply(&bytes_batch(b"right")).expect("right applies");

        let diff = right
            .diff_from(&left)
            .expect("ground-state text can use a screen diff");
        left.apply(diff.instructions())
            .expect("screen diff must apply to delivered state");
        assert_eq!(left.screen().contents(), right.screen().contents());
    }

    #[test]
    fn common_escape_setup_does_not_block_safe_text_convergence() {
        let mut baseline = state();
        baseline
            .apply(&bytes_batch(b"\x1b[31mcommon"))
            .expect("common styling applies");
        let mut left = baseline.clone();
        left.apply(&bytes_batch(b" left")).expect("left applies");
        let mut right = baseline;
        right.apply(&bytes_batch(b" right")).expect("right applies");

        let diff = right
            .diff_from(&left)
            .expect("only the safe divergent tails require reconstruction");
        left.apply(diff.instructions())
            .expect("screen diff must apply to delivered state");
        assert_eq!(left.screen().contents(), right.screen().contents());
    }

    #[test]
    fn diverged_incomplete_parser_input_remains_rejected() {
        let mut complete = state();
        complete.apply(&bytes_batch(b"ready")).unwrap();
        for prefix in [
            &b"\x1b["[..],
            b"\xe7\x95",
            b"\x1b]2;title",
            b"\x1bPqdata",
            b"\x1b_Gdata\x1b",
        ] {
            let mut left = state();
            left.apply(&bytes_batch(b"left")).unwrap();
            left.apply(&bytes_batch(prefix)).unwrap();
            let mut right = state();
            right.apply(&bytes_batch(b"right")).unwrap();
            right.apply(&bytes_batch(prefix)).unwrap();
            for diff in [
                right.diff_from(&left),
                left.diff_from(&complete),
                complete.diff_from(&right),
            ] {
                assert!(matches!(diff, Err(StateError::DivergedHistory)));
            }
        }
    }

    #[test]
    fn diverged_completed_escape_state_converges_through_screen_diff() {
        let mut left = state();
        left.apply(&bytes_batch(b"\x1b[31mleft"))
            .expect("styled text applies");
        let mut right = state();
        right
            .apply(&bytes_batch(b"\x1b[32mright"))
            .expect("styled text applies");
        let diff = right
            .diff_from(&left)
            .expect("completed terminal states must converge");
        left.apply(diff.instructions())
            .expect("screen diff must apply");
        assert_eq!(left.screen().contents(), "right");
        assert_eq!(
            left.screen().cell(0, 0).unwrap().fgcolor(),
            super::Color::Idx(2)
        );
        assert_eq!(
            left.screen().state_formatted(),
            right.screen().state_formatted()
        );

        // Indexed CRLF batches must move down and return to column zero once per line.
        right
            .apply(&bytes_batch(&b"\r\nabcdefgh".repeat(16)))
            .unwrap();
        let resumed = right.clone();
        assert_eq!(resumed.screen().cursor_position(), (16, 8));
        assert_eq!(resumed.screen().cell(16, 0).unwrap().contents(), "a");
        assert_eq!(resumed.screen().cell(16, 7).unwrap().contents(), "h");
    }

    #[test]
    fn clones_share_history_and_append_independent_tails() {
        let mut original = state();
        original
            .apply(&bytes_batch(b"shared"))
            .expect("shared bytes apply");
        let mut cloned = original.clone();
        assert!(std::sync::Arc::ptr_eq(
            original.history.tail.as_ref().expect("history has a tail"),
            cloned.history.tail.as_ref().expect("clone has a tail")
        ));
        cloned
            .apply(&bytes_batch(b" branch"))
            .expect("branch bytes apply");
        assert_eq!(original.retained_bytes(), 6);
        assert_eq!(original.operation_count(), 1);
        assert_eq!(cloned.retained_bytes(), 13);
        assert_eq!(cloned.operation_count(), 2);
        assert_eq!(original.screen().contents(), "shared");
        assert_eq!(cloned.screen().contents(), "shared branch");
    }

    #[test]
    fn narrow_grids_and_large_region_edits_stay_inside_the_viewport() {
        assert!(matches!(
            RemoteTerminalState::new(u16::MAX, u16::MAX),
            Err(StateError::InvalidViewport)
        ));
        let mut one = RemoteTerminalState::new(1, 1).unwrap();
        one.apply(&bytes_batch("a界".as_bytes())).unwrap();
        assert_eq!(one.screen().cell(0, 0).unwrap().contents(), "�");

        let mut model = RemoteTerminalState::new(4, 4).unwrap();
        model
            .apply(&bytes_batch(
                b"head\r\n2222\r\n3333\r\ntail\x1b[2;3r\x1b[2;1H\x1b[65535M",
            ))
            .unwrap();
        assert_eq!(model.screen().contents(), "head\n\n\ntail");
        model
            .apply(&bytes_batch("a界b\x1b[2;3H\x1b[P".as_bytes()))
            .unwrap();
        assert_eq!(model.screen().cell(1, 2).unwrap().contents(), "b");
        assert!(!model.screen().cell(1, 1).unwrap().is_wide());
        model.apply(&bytes_batch(b"\x1b[4;1H\x1b[65535L")).unwrap();
        assert_eq!(model.screen().cell(3, 0).unwrap().contents(), "t");
    }

    #[test]
    fn checkpoint_preserves_pending_control_and_primary_screen() {
        let mut model = state();
        model.apply(&bytes_batch(b"primary\x1b[?1049h")).unwrap();
        let cr = bytes_batch(b"\r");
        for _ in 2..super::MAX_RETAINED_OPERATIONS {
            model.apply(&cr).unwrap();
        }
        model.apply(&bytes_batch(b"\x1b[?")).unwrap();
        let before = model.clone();
        model.apply(&bytes_batch(b"1h")).unwrap();
        assert!(model.screen().application_cursor());
        assert_eq!(
            host_bytes(model.diff_from(&before).unwrap().instructions()),
            b"1h"
        );
        let mut clone = model.clone();
        clone.apply(&bytes_batch(b"\x1b[?1049l")).unwrap();
        assert_eq!(clone.screen().contents(), "primary");
        assert!(model.screen().alternate_screen());
    }

    #[test]
    fn history_limit_rejection_is_transactional() {
        let mut state = state();
        let oversized = vec![b'x'; MAX_RETAINED_HOST_BYTES + 1];
        assert_eq!(
            state.apply(&bytes_batch(&oversized)),
            Err(StateError::HistoryLimitExceeded)
        );
        assert_eq!(state.retained_bytes(), 0);
        assert_eq!(state.operation_count(), 0);
        assert!(state.screen().contents().is_empty());
    }

    #[test]
    fn long_running_ground_state_output_compacts_history() {
        let mut state = state();
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..17 {
            state
                .apply(&bytes_batch(&chunk))
                .expect("completed output must compact instead of ending the session");
        }

        assert!(state.retained_bytes() <= MAX_RETAINED_HOST_BYTES);
        let cloned = state.clone();
        assert_eq!(
            cloned.screen().state_formatted(),
            state.screen().state_formatted()
        );
    }

    fn state() -> RemoteTerminalState {
        RemoteTerminalState::new(80, 24).expect("test viewport is valid")
    }

    fn bytes_batch(bytes: &[u8]) -> InstructionBatch {
        InstructionBatch {
            instructions: vec![Instruction {
                bytes: Some(ByteRun {
                    value: bytes.to_vec(),
                }),
                viewport: None,
                marker: None,
                session_control: None,
            }],
        }
    }

    fn host_bytes(batch: &InstructionBatch) -> Vec<u8> {
        batch
            .instructions
            .iter()
            .filter_map(|instruction| instruction.bytes.as_ref())
            .flat_map(|bytes| bytes.value.iter().copied())
            .collect()
    }
}
