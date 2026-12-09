// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::TrzszError;

pub type EscapeCode = [u8; 3];

pub fn escape_chars_to_codes(escape_chars: &[Vec<String>]) -> Result<Vec<EscapeCode>, TrzszError> {
    let mut escape_codes = Vec::with_capacity(escape_chars.len());
    for escape_char in escape_chars {
        let [from, to, ..] = escape_char.as_slice() else {
            continue;
        };
        let (from, to) = (latin1_bytes(from)?, latin1_bytes(to)?);
        if let ([from, ..], [leader, code, ..]) = (from.as_slice(), to.as_slice()) {
            escape_codes.push([*from, *leader, *code]);
        }
    }
    Ok(escape_codes)
}

// Each char of the JSON escape table stands for one wire byte: trzsz-go decodes
// the strings as ISO-8859-1 and rejects the table when a char does not fit,
// and trzsz.js reads them with `charCodeAt`. UTF-8 bytes would turn U+00EE
// into C3 AE instead of the EE escape leader.
fn latin1_bytes(text: &str) -> Result<Vec<u8>, TrzszError> {
    text.chars()
        .map(|character| {
            u8::try_from(character)
                .map_err(|_| TrzszError::InvalidState(format!("Escape chars invalid: {text:?}")))
        })
        .collect()
}

pub fn escape_data(data: &[u8], escape_codes: &[EscapeCode]) -> Vec<u8> {
    if escape_codes.is_empty() {
        return data.to_vec();
    }

    let mut buffer = Vec::with_capacity(data.len() * 2);
    for value in data {
        if let Some(escape_code) = escape_codes
            .iter()
            .find(|escape_code| *value == escape_code[0])
        {
            buffer.push(escape_code[1]);
            buffer.push(escape_code[2]);
        } else {
            buffer.push(*value);
        }
    }
    buffer
}

pub fn unescape_data(data: &[u8], escape_codes: &[EscapeCode]) -> Vec<u8> {
    if escape_codes.is_empty() {
        return data.to_vec();
    }

    let mut buffer = Vec::with_capacity(data.len());
    let mut source_index = 0;
    while source_index < data.len() {
        let escape_code = if source_index < data.len() - 1 {
            escape_codes.iter().find(|escape_code| {
                data[source_index] == escape_code[1] && data[source_index + 1] == escape_code[2]
            })
        } else {
            None
        };

        if let Some(escape_code) = escape_code {
            buffer.push(escape_code[0]);
            source_index += 2;
        } else {
            buffer.push(data[source_index]);
            source_index += 1;
        }
    }
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;

    // Default table exactly as trzsz-go marshals it into `#CFG:`.
    const TRZSZ_GO_ESCAPE_CHARS: &str = r#"[["\u00ee","\u00ee\u00ee"],["~","\u00ee1"]]"#;

    #[test]
    fn trzsz_go_escape_table_maps_chars_to_latin1_wire_bytes() {
        let escape_chars: Vec<Vec<String>> = serde_json::from_str(TRZSZ_GO_ESCAPE_CHARS).unwrap();
        let escape_codes = escape_chars_to_codes(&escape_chars).unwrap();
        assert_eq!(escape_codes, vec![[0xee, 0xee, 0xee], [0x7e, 0xee, 0x31]]);

        let data = [b'a', b'~', 0xee, b'b'];
        let escaped = [b'a', 0xee, 0x31, 0xee, 0xee, b'b'];
        assert_eq!(escape_data(&data, &escape_codes), escaped);
        assert_eq!(unescape_data(&escaped, &escape_codes), data);
    }

    #[test]
    fn escape_table_with_char_outside_latin1_is_rejected() {
        let escape_chars = vec![vec!["\u{100}".to_string(), "\u{ee}A".to_string()]];
        assert!(matches!(
            escape_chars_to_codes(&escape_chars),
            Err(TrzszError::InvalidState(_))
        ));
    }
}
