// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::ModemError;

use super::{CR, KermitTransferMode, ctl, unchar};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KermitEncodingParams {
    pub qctl: u8,
    pub qbin: Option<u8>,
    pub rept: Option<u8>,
    pub mode: KermitTransferMode,
    pub max_data_len: usize,
}

impl KermitEncodingParams {
    fn quote(&self, byte: u8, out: &mut Vec<u8>) {
        let mut value = byte;
        if byte >= 128
            && let Some(prefix) = self.qbin
        {
            out.push(prefix);
            value &= 127;
        }
        // On an eight-bit link the quoted operand retains its high bit.
        let low = value & 127;
        if low.is_ascii_control() {
            out.extend([self.qctl, ctl(value)]);
        } else {
            if low == self.qctl || Some(low) == self.qbin || Some(low) == self.rept {
                out.push(self.qctl);
            }
            out.push(value);
        }
    }
}

pub fn encode_packet_data(
    input: &[u8],
    params: &KermitEncodingParams,
    prev_was_cr: &mut bool,
) -> (Vec<u8>, usize) {
    encode_shifted(input, params, prev_was_cr, None)
}

pub(super) fn encode_shifted(
    input: &[u8],
    params: &KermitEncodingParams,
    prev_was_cr: &mut bool,
    mut shift: Option<&mut bool>,
) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(input.len().min(params.max_data_len));
    let mut used = 0;
    let text = params.mode == KermitTransferMode::Text;
    while let Some(&byte) = input.get(used) {
        let start = out.len();
        let expand_lf = text && byte == b'\n' && !*prev_was_cr;
        let mut shifted = shift.as_deref().copied().unwrap_or(false);
        if shift.is_some()
            && (byte >= 128) != shifted
            && input[used..]
                .get(..4)
                .is_some_and(|run| run.iter().all(|&b| (b >= 128) != shifted))
        {
            shifted = !shifted;
            params.quote(if shifted { 14 } else { 15 }, &mut out);
        }
        let invert = if shifted { 128 } else { 0 };
        if expand_lf {
            params.quote(CR ^ invert, &mut out);
        }
        let literal = shift.is_some() && matches!(byte & 127, 14..=16);
        if literal {
            params.quote(16, &mut out);
        }
        let unit = out.len();
        params.quote(byte ^ invert, &mut out);
        if out.len() > params.max_data_len {
            out.truncate(start);
            break;
        }
        let mut count = 1;
        // Each source LF can require a separate CR, so it is not a single repeat unit.
        if let Some(prefix) = params.rept
            && !literal
            && !(text && byte == b'\n')
            && params.max_data_len - out.len() >= 2
        {
            let run = input[used..]
                .iter()
                .take(94)
                .take_while(|&&b| b == byte)
                .count();
            if run >= 4 || (run == 3 && out.len() - start >= 2) {
                out.truncate(unit);
                out.extend([prefix, 32 + run as u8]);
                params.quote(byte ^ invert, &mut out);
                count = run;
            }
        }
        if let Some(state) = shift.as_deref_mut() {
            *state = shifted;
        }
        used += count;
        *prev_was_cr = text && byte == CR;
    }
    (out, used)
}

fn take(input: &mut &[u8]) -> Result<u8, ModemError> {
    let (&byte, rest) = input.split_first().ok_or(ModemError::InvalidEscape)?;
    *input = rest;
    Ok(byte)
}

pub fn decode_packet_data(
    encoded: &[u8],
    params: &KermitEncodingParams,
    pending_cr: &mut bool,
) -> Result<Vec<u8>, ModemError> {
    decode_shifted(encoded, params, pending_cr, None)
}

pub(super) fn decode_shifted(
    mut encoded: &[u8],
    params: &KermitEncodingParams,
    pending_cr: &mut bool,
    shift: Option<&mut bool>,
) -> Result<Vec<u8>, ModemError> {
    let mut shifted = shift.as_deref().copied().unwrap_or(false);
    let mut literal = false;
    let mut out = Vec::with_capacity(encoded.len());
    // Commit text state only after the whole packet is valid, so retries are safe.
    let mut pending = *pending_cr;
    while !encoded.is_empty() {
        let mut byte = take(&mut encoded)?;
        let mut count = 1;
        if Some(byte) == params.rept {
            count = unchar(take(&mut encoded)?).map_err(|_| ModemError::InvalidEscape)?;
            if count == 0 {
                return Err(ModemError::InvalidEscape);
            }
            byte = take(&mut encoded)?;
        }
        let high = Some(byte) == params.qbin;
        if high {
            byte = take(&mut encoded)?;
        }
        if byte == params.qctl {
            byte = take(&mut encoded)?;
            if matches!(byte & 127, 63..=95) {
                byte = ctl(byte);
            }
        }
        if shift.is_some() && !literal && !high && matches!(byte, 14..=16) {
            if count != 1 {
                return Err(ModemError::InvalidEscape);
            }
            if byte == 16 {
                literal = true;
            } else {
                shifted = byte == 14;
            }
            continue;
        }
        literal = false;
        if high != shifted {
            byte |= 128;
        }
        for _ in 0..count {
            if params.mode == KermitTransferMode::Text {
                if pending && byte != b'\n' {
                    out.push(CR);
                }
                pending = byte == CR;
                if pending {
                    continue;
                }
            }
            out.push(byte);
        }
    }
    if literal {
        return Err(ModemError::InvalidEscape);
    }
    if let Some(state) = shift {
        *state = shifted;
    }
    *pending_cr = pending;
    Ok(out)
}

pub fn flush_pending_cr(pending_cr: &mut bool) -> Option<u8> {
    std::mem::take(pending_cr).then_some(CR)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARAMS: KermitEncodingParams = KermitEncodingParams {
        qctl: b'#',
        qbin: Some(b'&'),
        rept: Some(b'~'),
        mode: KermitTransferMode::Binary,
        max_data_len: 5,
    };

    #[test]
    fn seven_bit_runs_and_literal_prefixes_stay_atomic() {
        let mut state = false;
        let src = b"\x81\x81\x81#";
        assert_eq!(
            encode_packet_data(src, &PARAMS, &mut state),
            (b"~#&#A".to_vec(), 3)
        );
        assert_eq!(
            encode_packet_data(b"#&~", &PARAMS, &mut state),
            (b"###&".to_vec(), 2)
        );
        assert_eq!(
            decode_packet_data(b"~#&#A###&#~#?", &PARAMS, &mut state).unwrap(),
            b"\x81\x81\x81#&~\x7f"
        );
        for tail in [b"~".as_slice(), b"~#", b"~#&", b"~#&#"] {
            assert_eq!(
                decode_packet_data(tail, &PARAMS, &mut state),
                Err(ModemError::InvalidEscape)
            );
        }
    }

    #[test]
    fn text_preserves_split_crlf_and_final_lone_cr() {
        let params = KermitEncodingParams {
            mode: KermitTransferMode::Text,
            max_data_len: 4,
            ..PARAMS
        };
        let mut prev = false;
        assert_eq!(
            encode_packet_data(b"ab\r\n", &params, &mut prev),
            (b"ab#M".to_vec(), 3)
        );
        assert_eq!(
            encode_packet_data(b"\n\n", &params, &mut prev),
            (b"#J".to_vec(), 1)
        );
        assert_eq!(
            encode_packet_data(b"\n", &params, &mut prev),
            (b"#M#J".to_vec(), 1)
        );
        let mut pending = false;
        assert_eq!(
            decode_packet_data(b"ab#M", &params, &mut pending).unwrap(),
            b"ab"
        );
        assert_eq!(
            decode_packet_data(b"#J#M", &params, &mut pending).unwrap(),
            b"\n"
        );
        assert_eq!(flush_pending_cr(&mut pending), Some(CR));
        assert_eq!(flush_pending_cr(&mut pending), None);
    }
}
