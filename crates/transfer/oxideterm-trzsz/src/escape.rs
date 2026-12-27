// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

pub type EscapeCode = [u8; 3];

pub fn escape_chars_to_codes(escape_chars: &[Vec<String>]) -> Vec<EscapeCode> {
    escape_chars
        .iter()
        .filter_map(|escape_char| {
            let from = escape_char.first()?.as_bytes().first().copied()?;
            let to = escape_char.get(1)?.as_bytes();
            if to.len() < 2 {
                return None;
            }
            Some([from, to[0], to[1]])
        })
        .collect()
}

pub fn escape_data(data: &[u8], escape_codes: &[EscapeCode]) -> Vec<u8> {
    escaped(data, escape_codes).unwrap_or_else(|| data.to_vec())
}

// The sender already owns the chunk. Keep it when no byte needs quoting.
pub(crate) fn escaped(data: &[u8], codes: &[EscapeCode]) -> Option<Vec<u8>> {
    if codes.is_empty() {
        return None;
    }
    let mut table = [None; 256];
    for &[from, a, b] in codes.iter().rev() {
        table[from as usize] = Some([a, b]);
    }
    // Most binary records quote only a few bytes. Leave room for sparse
    // expansion without a second scan; dense input grows at most once.
    let mut start = 0;
    let spare = data.len().div_ceil(32);
    let mut out = Vec::new();
    let mut quote = |i: usize| {
        if start == 0 {
            out.reserve_exact(data.len() + spare);
        } else if out.len() - start == spare {
            out.reserve_exact(data.len() * 2 - out.len());
        }
        out.extend_from_slice(&data[start..i]);
        out.extend_from_slice(&table[data[i] as usize].unwrap());
        start = i + 1;
    };
    match codes {
        [a] => memchr::memchr_iter(a[0], data).for_each(quote),
        [a, b] => memchr::memchr2_iter(a[0], b[0], data).for_each(quote),
        [a, b, c] => memchr::memchr3_iter(a[0], b[0], c[0], data).for_each(quote),
        _ => {
            for (i, &byte) in data.iter().enumerate() {
                if table[byte as usize].is_some() {
                    quote(i);
                }
            }
        }
    }
    if start == 0 {
        return None;
    }
    out.extend_from_slice(&data[start..]);
    Some(out)
}

pub fn unescape_data(data: &[u8], escape_codes: &[EscapeCode]) -> Vec<u8> {
    unescape_owned(data.to_vec(), escape_codes)
}

pub(crate) fn unescape_owned(mut data: Vec<u8>, codes: &[EscapeCode]) -> Vec<u8> {
    let Some(first) = codes.first() else {
        return data;
    };
    let prefix = first[1];
    let mut suffixes = [None; 256];
    let mut prefixes = [false; 256];
    let mut single_prefix = true;
    for &[from, a, b] in codes.iter().rev() {
        single_prefix &= a == prefix;
        prefixes[a as usize] = true;
        suffixes[b as usize] = Some(from);
    }

    // A failed match consumes only the prefix: its suffix may start the next pair.
    let (mut search, mut start, mut dest) = (0, 0, 0);
    while search < data.len() {
        let tail = &data[search..];
        let offset = if single_prefix {
            memchr::memchr(prefix, tail)
        } else {
            tail.iter().position(|&b| prefixes[b as usize])
        };
        let Some(offset) = offset else { break };
        let i = search + offset;
        let Some(&suffix) = data.get(i + 1) else {
            break;
        };
        let decoded = if single_prefix {
            suffixes[suffix as usize]
        } else {
            codes
                .iter()
                .find(|c| c[1] == data[i] && c[2] == suffix)
                .map(|c| c[0])
        };
        if let Some(byte) = decoded {
            data.copy_within(start..i, dest);
            dest += i - start;
            data[dest] = byte;
            dest += 1;
            start = i + 2;
            search = start;
        } else {
            search = i + 1;
        }
    }
    if start != 0 {
        data.copy_within(start.., dest);
        data.truncate(dest + data.len() - start);
    }
    data
}
