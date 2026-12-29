// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

//! ANSI synchronized updates. Graphics ingress shares the wire constants,
//! but keeps its own pending frame so text and placements commit in order.

use std::{mem, time::Duration};
use web_time::Instant;

use crate::stream::TextObserver;
use super::processor::{Performer, Processor};
use super::{Handler, NamedPrivateMode};

/// Maximum time before a synchronized update is aborted.
pub const SYNC_UPDATE_TIMEOUT: Duration = Duration::from_millis(150);

/// Maximum number of bytes read in one synchronized update (2MiB).
pub const SYNC_BUFFER_SIZE: usize = 0x20_0000;

/// Capacity cap retained after a large synchronized update completes so
/// idle terminals do not hold up to 2 MiB forever.
pub(super) const SYNC_BUFFER_RETAIN_CAPACITY: usize = 64 * 1024;

/// BSU CSI sequence for beginning or extending synchronized updates.
pub const SYNC_BEGIN: &[u8] = b"\x1b[?2026h";

/// ESU CSI sequence for terminating synchronized updates.
pub const SYNC_END: &[u8] = b"\x1b[?2026l";

const SYNC_ESCAPE_LEN: usize = SYNC_BEGIN.len();

#[derive(Debug)]
pub(super) struct SyncState<T: Timeout> {
    /// Handler for synchronized updates.
    pub(super) timeout: T,

    /// Bytes read during the synchronized update.
    pub(super) buffer: Vec<u8>,
}

impl<T: Timeout> Default for SyncState<T> {
    fn default() -> Self {
        // Allocate on demand when a synchronized update arrives so non-sync
        // terminals do not reserve a 2 MiB buffer up front.
        Self { buffer: Vec::new(), timeout: Default::default() }
    }
}

impl<T: Timeout> Processor<T> {
    /// Synchronized update timeout.
    pub fn sync_timeout(&self) -> &T {
        &self.state.sync_state.timeout
    }

    /// End a synchronized update.
    pub fn stop_sync<H>(&mut self, handler: &mut H)
    where
        H: Handler,
    {
        self.stop_sync_observed(handler, &mut ());
    }

    pub(crate) fn stop_sync_observed<H: Handler>(&mut self, handler: &mut H, observer: &mut impl TextObserver) {
        self.stop_sync_internal(handler, None, observer);
    }

    /// End a synchronized update.
    ///
    /// The `bsu_offset` parameter should be passed if the sync buffer contains
    /// a new BSU escape that is not part of the current synchronized
    /// update.
    fn stop_sync_internal<H>(&mut self, handler: &mut H, bsu_offset: Option<usize>, observer: &mut impl TextObserver)
    where
        H: Handler,
    {
        let _batch = crate::grid::OutputBatch::begin();
        // Process all synchronized bytes.
        //
        // NOTE: We do not use `advance_until_terminated` here since BSU sequences are
        // processed automatically during the synchronized update.
        let buffer = mem::take(&mut self.state.sync_state.buffer);
        let offset = bsu_offset.unwrap_or(buffer.len());
        let mut performer = Performer::new(&mut self.state, handler, observer);
        self.parser.advance(&mut performer, &buffer[..offset]);
        self.state.sync_state.buffer = buffer;

        match bsu_offset {
            // Just clear processed bytes if there is a new BSU.
            //
            // NOTE: We do not need to re-process for a new ESU since the `advance_sync`
            // function checks for BSUs in reverse.
            Some(bsu_offset) => {
                let new_len = self.state.sync_state.buffer.len() - bsu_offset;
                self.state.sync_state.buffer.copy_within(bsu_offset.., 0);
                self.state.sync_state.buffer.truncate(new_len);
            },
            // Report mode and clear state if no new BSU is present.
            None => {
                handler.unset_private_mode(NamedPrivateMode::SyncUpdate.into());
                self.state.sync_state.timeout.clear_timeout();
                self.state.sync_state.buffer.clear();
                if self.state.sync_state.buffer.capacity() > SYNC_BUFFER_RETAIN_CAPACITY {
                    self.state.sync_state.buffer.shrink_to(SYNC_BUFFER_RETAIN_CAPACITY);
                }
            },
        }
    }

    /// Number of bytes in the synchronization buffer.
    #[inline]
    pub fn sync_bytes_count(&self) -> usize {
        self.state.sync_state.buffer.len()
    }

    pub(crate) fn sync_buffer_capacity(&self) -> usize {
        self.state.sync_state.buffer.capacity()
    }

    pub(crate) fn release_idle_sync_buffer(&mut self) {
        let sync = &mut self.state.sync_state;
        if sync.buffer.is_empty() && !sync.timeout.pending_timeout() {
            sync.buffer = Vec::new();
        }
    }

    /// Process a new byte during a synchronized update.
    ///
    /// Returns the number of bytes processed.
    #[cold]
    pub(super) fn advance_sync<H>(&mut self, handler: &mut H, bytes: &[u8], observer: &mut impl TextObserver) -> usize
    where
        H: Handler,
    {
        // Advance sync parser or stop sync if we'd exceed the maximum buffer size.
        if self.state.sync_state.buffer.len() + bytes.len() >= SYNC_BUFFER_SIZE - 1 {
            // Terminate the synchronized update.
            self.stop_sync_internal(handler, None, observer);

            // Just parse the bytes normally.
            let mut performer = Performer::new(&mut self.state, handler, observer);
            self.parser.advance_until_terminated(&mut performer, bytes)
        } else {
            self.state.sync_state.buffer.extend(bytes);
            self.advance_sync_csi(handler, bytes.len(), observer);
            bytes.len()
        }
    }

    /// Handle BSU/ESU CSI sequences during synchronized update.
    fn advance_sync_csi<H>(&mut self, handler: &mut H, new_bytes: usize, observer: &mut impl TextObserver)
    where
        H: Handler,
    {
        // Get constraints within which a new escape character might be relevant.
        let buffer_len = self.state.sync_state.buffer.len();
        let start_offset = (buffer_len - new_bytes).saturating_sub(SYNC_ESCAPE_LEN - 1);
        let end_offset = buffer_len.saturating_sub(SYNC_ESCAPE_LEN - 1);
        let search_buffer = &self.state.sync_state.buffer[start_offset..end_offset];

        // Search for termination/extension escapes in the added bytes.
        //
        // NOTE: It is technically legal to specify multiple private modes in the same
        // escape, but we only allow EXACTLY `\e[?2026h`/`\e[?2026l` to keep the parser
        // more simple.
        let mut bsu_offset = None;
        for index in memchr::memchr_iter(0x1B, search_buffer).rev() {
            let offset = start_offset + index;
            let escape = &self.state.sync_state.buffer[offset..offset + SYNC_ESCAPE_LEN];

            if escape == SYNC_BEGIN {
                self.state.sync_state.timeout.set_timeout(SYNC_UPDATE_TIMEOUT);
                bsu_offset = Some(offset);
            } else if escape == SYNC_END {
                self.stop_sync_internal(handler, bsu_offset, observer);
                break;
            }
        }
    }
}

#[derive(Default)]
pub struct StdSyncHandler {
    timeout: Option<Instant>,
}

impl StdSyncHandler {
    /// Synchronized update expiration time.
    #[inline]
    pub fn sync_timeout(&self) -> Option<Instant> {
        self.timeout
    }
}

impl Timeout for StdSyncHandler {
    #[inline]
    fn set_timeout(&mut self, duration: Duration) {
        self.timeout = Some(Instant::now() + duration);
    }

    #[inline]
    fn clear_timeout(&mut self) {
        self.timeout = None;
    }

    #[inline]
    fn pending_timeout(&self) -> bool {
        self.timeout.is_some()
    }
}

/// Interface for creating timeouts and checking their expiry.
///
/// This is internally used by the [`Processor`] to handle synchronized
/// updates.
pub trait Timeout: Default {
    /// Sets the timeout for the next synchronized update.
    ///
    /// The `duration` parameter specifies the duration of the timeout. Once the
    /// specified duration has elapsed, the synchronized update routine can be
    /// performed.
    fn set_timeout(&mut self, duration: Duration);
    /// Clear the current timeout.
    fn clear_timeout(&mut self);
    /// Returns whether a timeout is currently active and has not yet expired.
    fn pending_timeout(&self) -> bool;
}
