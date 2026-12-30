//! Shared byte boundaries for terminal, graphics and tmux string parsers.

/// Zero means a boundary. Retain the lead byte until its restricted second
/// byte is checked; other states are counts of unrestricted continuations.
#[inline]
pub fn utf8_tail_pending(bytes: &[u8], pending: u8) -> u8 {
    if bytes.last().is_some_and(u8::is_ascii) {
        return 0;
    }
    let start = bytes.len().saturating_sub(4);
    let mut left = if start == 0 { pending } else { 0 };
    for &byte in &bytes[start..] {
        left = match byte {
            0x80..=0xbf if utf8_continues(left, byte) => match left {
                0xe0 | 0xed => 1,
                0xf0 | 0xf4 => 2,
                _ => left - 1,
            },
            0xc2..=0xdf => 1,
            0xe0 | 0xed | 0xf0 | 0xf4 => byte,
            0xe1..=0xec | 0xee..=0xef => 2,
            0xf1..=0xf3 => 3,
            _ => 0,
        };
    }
    left
}

/// A C1 byte is data only when it extends a legal UTF-8 prefix (RFC 3629).
#[inline]
pub fn utf8_continues(pending: u8, byte: u8) -> bool {
    match pending {
        1..=3 => matches!(byte, 0x80..=0xbf),
        0xe0 => matches!(byte, 0xa0..=0xbf),
        0xed => matches!(byte, 0x80..=0x9f),
        0xf0 => matches!(byte, 0x90..=0xbf),
        0xf4 => matches!(byte, 0x80..=0x8f),
        _ => false,
    }
}

/// A standalone ST ends a control string. A continuation belongs to the
/// payload only once the rest of the scalar is known to be valid.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum St {
    End,
    Data,
    Pending,
}

/// At most the candidate ST and one more continuation can straddle a read.
/// The final slot holds the deciding byte for replay in wire order.
#[derive(Clone, Default)]
pub struct StTail {
    bytes: [u8; 3],
    len: u8,
    needed: u8,
}

impl StTail {
    pub fn check(&mut self, pending: u8, tail: &[u8]) -> St {
        debug_assert_eq!(tail.first(), Some(&0x9c));
        if !utf8_continues(pending, 0x9c) {
            return St::End;
        }
        let needed = match pending {
            0xed => 2,
            0xf0 => 3,
            n => n as usize,
        };
        let n = needed.min(tail.len());
        if tail[1..n].iter().any(|b| !matches!(*b, 0x80..=0xbf)) {
            return St::End;
        }
        if n == needed {
            return St::Data;
        }
        self.bytes[..n].copy_from_slice(&tail[..n]);
        self.len = n as u8;
        self.needed = needed as u8;
        St::Pending
    }

    pub fn pending(&self) -> bool {
        self.len != 0
    }

    pub fn held(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    /// The caller replays this prefix with the same pre-ST parser state.
    pub fn resume(&mut self, input: &mut &[u8]) -> Option<([u8; 3], usize)> {
        while self.len < self.needed {
            let (&byte, rest) = input.split_first()?;
            *input = rest;
            self.bytes[self.len as usize] = byte;
            self.len += 1;
            if !matches!(byte, 0x80..=0xbf) {
                break;
            }
        }
        let ready = core::mem::take(self);
        Some((ready.bytes, ready.len as usize))
    }
}
