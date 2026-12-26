// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;

/// Decodes the byte escaping used by `%output` and `%extended-output`.
///
/// Plain payloads remain borrowed. Escaped payloads allocate exactly one
/// destination buffer, which can then move directly into a terminal emulator.
pub fn decode_output(source: &[u8]) -> Cow<'_, [u8]> {
    let mut decoded = Vec::new();
    if decode_into(source, &mut decoded) {
        Cow::Owned(decoded)
    } else {
        Cow::Borrowed(source)
    }
}

fn escape(bytes: &[u8]) -> (u8, usize) {
    match bytes {
        [b'\\', b'\\', ..] => (b'\\', 2),
        [b'\\', a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7', ..] => {
            (((a - b'0') << 6) | ((b - b'0') << 3) | (c - b'0'), 4)
        }
        // Unknown escapes must survive byte-for-byte.
        _ => (b'\\', 1),
    }
}

pub(crate) fn decode_into(source: &[u8], decoded: &mut Vec<u8>) -> bool {
    let Some(mut pos) = memchr::memchr(b'\\', source) else {
        return false;
    };
    decoded.clear();
    decoded.reserve(source.len());
    decoded.extend_from_slice(&source[..pos]);
    while pos < source.len() {
        let (byte, consumed) = escape(&source[pos..]);
        decoded.push(byte);
        pos += consumed;
        let next = memchr::memchr(b'\\', &source[pos..]).map_or(source.len(), |i| pos + i);
        decoded.extend_from_slice(&source[pos..next]);
        pos = next;
    }
    true
}

pub(crate) fn decode_in_place(bytes: &mut [u8]) -> &[u8] {
    let Some(mut read) = memchr::memchr(b'\\', bytes) else {
        return bytes;
    };
    let mut write = read;
    while read < bytes.len() {
        let (byte, consumed) = escape(&bytes[read..]);
        bytes[write] = byte;
        write += 1;
        read += consumed;
        let len = memchr::memchr(b'\\', &bytes[read..]).unwrap_or(bytes.len() - read);
        bytes.copy_within(read..read + len, write);
        read += len;
        write += len;
    }
    &bytes[..write]
}
