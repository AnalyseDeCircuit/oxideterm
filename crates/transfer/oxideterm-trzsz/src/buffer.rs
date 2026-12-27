// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

use std::time::{Duration, Instant};

use crate::{MAX_TRANSFER_CHUNK_SIZE, TrzszError};

pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(100);
// Binary escaping can double the payload. Text mode also has to allow for
// compression overhead, base64, and terminal decoration around the record.
pub(crate) const MAX_BINARY: usize = 2 * MAX_TRANSFER_CHUNK_SIZE;
pub(crate) const MAX_LINE: usize = 4 * MAX_TRANSFER_CHUNK_SIZE;

#[derive(Clone, Default)]
pub struct TrzszBuffer {
    inner: Arc<BufferInner>,
}

#[derive(Default)]
struct BufferInner {
    state: Mutex<BufferState>,
    notify: Condvar,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

#[derive(Debug, Default)]
struct BufferState {
    queue: VecDeque<Vec<u8>>,
    next_buffer: Vec<u8>,
    next_index: usize,
    stopped: bool,
    buffered_bytes: usize,
}

impl std::fmt::Debug for TrzszBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrzszBuffer")
            .field("buffered_bytes", &self.buffered_bytes())
            .finish_non_exhaustive()
    }
}

impl TrzszBuffer {
    pub fn buffered_bytes(&self) -> usize {
        self.inner
            .state
            .lock()
            .expect("trzsz buffer mutex")
            .buffered_bytes
    }

    pub fn set_wake_callback(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.wake.lock().expect("trzsz buffer wake") = Some(wake);
    }

    fn wake_host(&self) {
        if let Some(wake) = &*self.inner.wake.lock().expect("trzsz buffer wake") {
            wake();
        }
    }

    pub fn add_buffer(&self, buffer: impl AsRef<[u8]>) {
        self.push_owned(buffer.as_ref().to_vec());
    }

    pub(crate) fn push_owned(&self, mut buffer: Vec<u8>) {
        let mut state = self.inner.state.lock().expect("trzsz buffer mutex");
        if state.stopped {
            zeroize::Zeroize::zeroize(&mut buffer);
            return;
        }
        state.buffered_bytes += buffer.len();
        state.queue.push_back(buffer);
        self.inner.notify.notify_all();
    }

    pub fn stop_buffer(&self) {
        let mut state = self.inner.state.lock().expect("trzsz buffer mutex");
        state.stopped = true;
        for mut bytes in state.queue.drain(..) {
            zeroize::Zeroize::zeroize(&mut bytes);
        }
        zeroize::Zeroize::zeroize(&mut state.next_buffer);
        state.next_index = 0;
        state.buffered_bytes = 0;
        self.inner.notify.notify_all();
        drop(state);
        self.wake_host();
    }

    pub fn drain_buffer(&self) {
        let mut state = self.inner.state.lock().expect("trzsz buffer mutex");
        for mut bytes in state.queue.drain(..) {
            zeroize::Zeroize::zeroize(&mut bytes);
        }
        zeroize::Zeroize::zeroize(&mut state.next_buffer);
        state.next_index = 0;
        state.buffered_bytes = 0;
        drop(state);
        self.wake_host();
    }

    pub fn read_line(&self) -> Result<String, TrzszError> {
        self.read_line_until(Instant::now() + DEFAULT_TIMEOUT, MAX_LINE)
    }

    pub(crate) fn read_line_until(
        &self,
        deadline: Instant,
        limit: usize,
    ) -> Result<String, TrzszError> {
        let mut buffer = Vec::new();
        while !self.take_chunk(&mut buffer, Some(b'\n'), limit, deadline)? {}
        Ok(String::from_utf8(buffer)
            .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()))
    }

    pub fn read_binary(&self, length: usize) -> Result<Vec<u8>, TrzszError> {
        self.read_binary_until(length, Instant::now() + DEFAULT_TIMEOUT)
    }

    pub(crate) fn read_binary_until(
        &self,
        length: usize,
        deadline: Instant,
    ) -> Result<Vec<u8>, TrzszError> {
        if length > MAX_BINARY {
            return Err(TrzszError::ChunkTooLarge {
                requested: length,
                max: MAX_BINARY,
            });
        }
        let mut buffer = Vec::new();
        while buffer.len() < length {
            self.take_chunk(&mut buffer, None, length, deadline)?;
        }
        Ok(buffer)
    }

    pub fn read_line_on_windows(&self) -> Result<String, TrzszError> {
        self.read_windows_until(Instant::now() + DEFAULT_TIMEOUT)
    }

    pub(crate) fn read_windows_until(&self, deadline: Instant) -> Result<String, TrzszError> {
        let mut buffer = Vec::new();
        let mut next = Vec::new();
        let mut remaining = MAX_LINE;
        let mut last_byte: u8 = 0x1b;
        let mut skip_vt100 = false;
        let mut has_newline = false;
        let mut may_duplicate = false;
        let mut has_cursor_home = false;
        let mut previous_has_cursor_home = false;

        loop {
            next.clear();
            let had_bang = self.take_chunk(&mut next, Some(b'!'), remaining, deadline)?;
            remaining -= next.len();
            for &char_code in &next {
                if char_code == b'\n' {
                    has_newline = true;
                }

                if skip_vt100 {
                    if is_vt100_end(char_code) {
                        skip_vt100 = false;
                        if char_code == b'H' && last_byte.is_ascii_digit() {
                            may_duplicate = true;
                        }
                    }
                    if last_byte == b'[' && char_code == b'H' {
                        has_cursor_home = true;
                    }
                    last_byte = char_code;
                    continue;
                }

                if char_code == 0x1b {
                    skip_vt100 = true;
                    last_byte = char_code;
                    continue;
                }

                if !is_trzsz_letter(char_code) {
                    continue;
                }

                if may_duplicate {
                    may_duplicate = false;
                    if has_newline
                        && !buffer.is_empty()
                        && (char_code == *buffer.last().expect("non-empty")
                            || previous_has_cursor_home)
                    {
                        *buffer.last_mut().expect("non-empty") = char_code;
                        continue;
                    }
                }

                buffer.push(char_code);
                previous_has_cursor_home = has_cursor_home;
                has_cursor_home = false;
                has_newline = false;
            }

            if had_bang && !buffer.is_empty() && !skip_vt100 {
                return Ok(String::from_utf8(buffer).expect("filtered ASCII"));
            }
        }
    }

    // Consume exactly one contiguous prefix under the lock. Never clone the unread
    // suffix: a single SSH packet may contain many short protocol records.
    fn take_chunk(
        &self,
        out: &mut Vec<u8>,
        delimiter: Option<u8>,
        limit: usize,
        deadline: Instant,
    ) -> Result<bool, TrzszError> {
        let mut state = self.inner.state.lock().expect("trzsz buffer mutex");
        loop {
            if state.stopped {
                return Err(TrzszError::InvalidState("Stopped".to_string()));
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return Err(TrzszError::InvalidState("Transfer timed out".into()));
            };
            if state.next_index < state.next_buffer.len() {
                break;
            }
            if let Some(next) = state.queue.pop_front() {
                state.next_buffer = next;
                state.next_index = 0;
                continue;
            }
            (state, _) = self
                .inner
                .notify
                .wait_timeout(state, left)
                .expect("trzsz buffer condvar");
        }

        let bytes = &state.next_buffer[state.next_index..];
        let remaining = limit - out.len();
        // In the common case a single scan finds the complete record. Even
        // after Ctrl-C, consume through its delimiter and prioritize the size limit.
        let mut interrupted = false;
        let end = delimiter.and_then(|d| {
            let first = memchr::memchr2(d, 0x03, bytes)?;
            if bytes[first] == d {
                return Some(first);
            }
            interrupted = true;
            memchr::memchr(d, &bytes[first + 1..]).map(|i| first + 1 + i)
        });
        let len = match delimiter {
            Some(_) => end.unwrap_or(bytes.len()),
            None => bytes.len().min(remaining),
        };
        if len > remaining {
            return Err(TrzszError::ChunkTooLarge {
                requested: out.len().saturating_add(len),
                max: limit,
            });
        }
        let consumed = len + usize::from(end.is_some());
        if out.is_empty() && state.next_index == 0 && consumed == bytes.len() {
            *out = std::mem::take(&mut state.next_buffer);
            out.truncate(len);
        } else {
            if delimiter.is_none() && out.is_empty() {
                out.reserve_exact(limit);
            }
            out.extend_from_slice(&bytes[..len]);
            state.next_index += consumed;
        }
        state.buffered_bytes -= consumed;
        drop(state);
        self.wake_host();
        if interrupted {
            return Err(TrzszError::InvalidState("Interrupted".to_string()));
        }
        Ok(end.is_some())
    }
}

fn is_trzsz_letter(char_code: u8) -> bool {
    char_code.is_ascii_alphanumeric() || matches!(char_code, b'#' | b':' | b'+' | b'/' | b'=')
}

fn is_vt100_end(char_code: u8) -> bool {
    char_code.is_ascii_alphabetic()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_line_across_chunks_and_keeps_remainder() {
        let buffer = TrzszBuffer::default();
        buffer.add_buffer(b"#NUM:1");
        buffer.add_buffer(b"2\n#SUCC:12\n");
        assert_eq!(buffer.read_line().unwrap(), "#NUM:12");
        assert_eq!(buffer.read_line().unwrap(), "#SUCC:12");
        buffer.add_buffer(b"a\x03b\nnext\n");
        assert!(matches!(
            buffer.read_line_until(Instant::now() + DEFAULT_TIMEOUT, 2),
            Err(TrzszError::ChunkTooLarge {
                requested: 3,
                max: 2
            })
        ));
        assert!(
            matches!(buffer.read_line(), Err(TrzszError::InvalidState(s)) if s == "Interrupted")
        );
        assert_eq!(buffer.read_line().unwrap(), "next");
    }

    #[test]
    fn reads_binary_without_losing_remainder() {
        let buffer = TrzszBuffer::default();
        buffer.add_buffer(b"abcdef");
        assert_eq!(buffer.read_binary(4).unwrap(), b"abcd");
        assert_eq!(buffer.read_binary(2).unwrap(), b"ef");
    }

    #[test]
    fn partial_records_do_not_extend_deadlines_or_exceed_limits() {
        let buffer = TrzszBuffer::default();
        buffer.add_buffer(b"abc");
        assert!(
            matches!(buffer.read_line_until(Instant::now() + Duration::from_millis(20), 8),
            Err(TrzszError::InvalidState(msg)) if msg == "Transfer timed out")
        );
        buffer.add_buffer(b"ab");
        buffer.add_buffer(b"cd\n");
        assert!(matches!(
            buffer.read_line_until(Instant::now() + DEFAULT_TIMEOUT, 3),
            Err(TrzszError::ChunkTooLarge {
                requested: 4,
                max: 3
            })
        ));
        assert!(matches!(
            buffer.read_binary(usize::MAX),
            Err(TrzszError::ChunkTooLarge { .. })
        ));
    }

    #[test]
    fn stopped_buffer_rejects_further_line_and_binary_reads() {
        let buffer = TrzszBuffer::default();
        buffer.stop_buffer();
        assert!(
            matches!(buffer.read_line(), Err(TrzszError::InvalidState(reason)) if reason == "Stopped")
        );
        assert!(
            matches!(buffer.read_binary(1), Err(TrzszError::InvalidState(reason)) if reason == "Stopped")
        );
    }
}
