// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::KermitCheckType;

fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16))
}

pub fn type1(bytes: &[u8]) -> u8 {
    let s = sum(bytes) as u8;
    32 + (s.wrapping_add(s >> 6) & 63)
}

pub fn crc16_kermit(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        for nibble in [byte, byte >> 4] {
            let q = (crc ^ nibble as u16) & 15;
            crc = (crc >> 4) ^ (q * 0x1081);
        }
    }
    crc
}

// Six-bit groups are always within the printable digit range.
pub fn block_check(bytes: &[u8], kind: KermitCheckType) -> Vec<u8> {
    let digit = |n: u16| 32 + (n & 63) as u8;
    match kind {
        KermitCheckType::Type1 => vec![type1(bytes)],
        KermitCheckType::Type2 => {
            let s = sum(bytes);
            vec![digit(s >> 6), digit(s)]
        }
        KermitCheckType::Type3 => {
            let crc = crc16_kermit(bytes);
            vec![digit(crc >> 12), digit(crc >> 6), digit(crc)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_digits_match_arithmetic_and_reflected_crc_vectors() {
        let bytes = b"123456789";
        assert_eq!(type1(bytes), b'@');
        assert_eq!(block_check(bytes, KermitCheckType::Type2), b"'=");
        assert_eq!(crc16_kermit(bytes), 0x2189);
        assert_eq!(block_check(bytes, KermitCheckType::Type3), b"\"&)");
    }
}
