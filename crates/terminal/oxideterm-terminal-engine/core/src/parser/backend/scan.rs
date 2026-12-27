// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Adapted from the OxideTerm VTE fork (fe40ce349). Scan full vectors only.
//! Short tails belong to the portable scanners.
//! A candidate is not a consumed byte: the parser still owns the boundary.

const ASCII: u8 = 0;
const OSC: u8 = 1;
const UTF8: u8 = 2;

// Each space in the template accepts printable ASCII; CR and LF are literals.
// Reducing byte differences lets the compiler vectorize without a per-lane branch.
#[inline]
pub(super) fn matches_lines(bytes: &[u8], pattern: &[u8]) -> bool {
    debug_assert_eq!(bytes.len(), pattern.len());
    let mut diff = 0u8;
    for (&b, &p) in bytes.iter().zip(pattern) {
        let normalized = if matches!(b, b' '..=b'~') { b' ' } else { b };
        diff |= normalized ^ p;
    }
    diff == 0
}

#[inline]
fn prefix<const KIND: u8>(bytes: &[u8]) -> usize {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon", target_endian = "little"))]
    return neon::prefix::<KIND>(bytes);
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    return x86::prefix::<KIND>(bytes);
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon", target_endian = "little"),
        all(target_arch = "x86_64", target_feature = "sse2")
    )))]
    {
        let _ = bytes;
        0
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon", target_endian = "little"))]
mod neon {
    use super::{ASCII, OSC};
    use core::arch::aarch64::*;

    #[inline]
    pub(super) fn prefix<const KIND: u8>(bytes: &[u8]) -> usize {
        let mut i = 0;
        for chunk in bytes.chunks_exact(16) {
            // SAFETY: NEON is enabled and each unaligned load has 16 readable bytes.
            unsafe {
                let v = vld1q_u8(chunk.as_ptr());
                let stop = if KIND == ASCII {
                    vcgeq_u8(vsubq_u8(v, vdupq_n_u8(32)), vdupq_n_u8(95))
                } else {
                    let controls = vcltq_u8(v, vdupq_n_u8(32));
                    if KIND == OSC {
                        vorrq_u8(controls, vceqq_u8(v, vdupq_n_u8(b';')))
                    } else {
                        // C2 may introduce C1; confirm its second byte in the caller.
                        vorrq_u8(controls, vorrq_u8(
                            vceqq_u8(v, vdupq_n_u8(127)), vceqq_u8(v, vdupq_n_u8(194)),
                        ))
                    }
                };
                // Each original byte contributes four identical bits, in input order.
                let nibbles = vshrn_n_u16::<4>(vreinterpretq_u16_u8(stop));
                let mask = vget_lane_u64::<0>(vreinterpret_u64_u8(nibbles));
                if mask != 0 {
                    return i + mask.trailing_zeros() as usize / 4;
                }
            }
            i += 16;
        }
        i
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
mod x86 {
    use super::{ASCII, OSC};
    use core::arch::x86_64::*;

    #[inline]
    pub(super) fn prefix<const KIND: u8>(bytes: &[u8]) -> usize {
        if bytes.len() >= 32 && std::is_x86_feature_detected!("avx2") {
            // SAFETY: the entire loop runs only on AVX2 hosts.
            return unsafe { avx2::<KIND>(bytes) };
        }
        sse2::<KIND>(bytes)
    }

    #[inline]
    fn sse2<const KIND: u8>(bytes: &[u8]) -> usize {
        let mut i = 0;
        for chunk in bytes.chunks_exact(16) {
            // SAFETY: SSE2 is enabled and the load stays inside the chunk.
            let mask = unsafe {
                let v = _mm_loadu_si128(chunk.as_ptr().cast());
                let stop = if KIND == ASCII {
                    // 0x20..=0x7e becomes -128..=-34 after wrapping addition.
                    _mm_cmpgt_epi8(_mm_add_epi8(v, _mm_set1_epi8(96)), _mm_set1_epi8(-34))
                } else {
                    let controls = _mm_cmpeq_epi8(_mm_min_epu8(v, _mm_set1_epi8(31)), v);
                    if KIND == OSC {
                        _mm_or_si128(controls, _mm_cmpeq_epi8(v, _mm_set1_epi8(59)))
                    } else {
                        _mm_or_si128(controls, _mm_or_si128(
                            _mm_cmpeq_epi8(v, _mm_set1_epi8(127)),
                            _mm_cmpeq_epi8(v, _mm_set1_epi8(-62)),
                        ))
                    }
                };
                _mm_movemask_epi8(stop) as u32
            };
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 16;
        }
        i
    }

    #[target_feature(enable = "avx2")]
    unsafe fn avx2<const KIND: u8>(bytes: &[u8]) -> usize {
        let mut i = 0;
        for chunk in bytes.chunks_exact(32) {
            // SAFETY: the feature check is outside this loop; no tail overread.
            let mask = unsafe {
                let v = _mm256_loadu_si256(chunk.as_ptr().cast());
                let stop = if KIND == ASCII {
                    _mm256_cmpgt_epi8(_mm256_add_epi8(v, _mm256_set1_epi8(96)), _mm256_set1_epi8(-34))
                } else {
                    let controls = _mm256_cmpeq_epi8(_mm256_min_epu8(v, _mm256_set1_epi8(31)), v);
                    if KIND == OSC {
                        _mm256_or_si256(controls, _mm256_cmpeq_epi8(v, _mm256_set1_epi8(59)))
                    } else {
                        _mm256_or_si256(controls, _mm256_or_si256(
                            _mm256_cmpeq_epi8(v, _mm256_set1_epi8(127)),
                            _mm256_cmpeq_epi8(v, _mm256_set1_epi8(-62)),
                        ))
                    }
                };
                _mm256_movemask_epi8(stop) as u32
            };
            if mask != 0 {
                return i + mask.trailing_zeros() as usize;
            }
            i += 32;
        }
        i + sse2::<KIND>(&bytes[i..])
    }
}

// The high bits make the two range tests independent in each byte lane.
// Non-ASCII words are rejected before the additions, so no lane can carry into its neighbor.
#[inline]
pub(super) fn printable_ascii_prefix(bytes: &[u8]) -> usize {
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const BELOW_SPACE: u64 = 0x6060_6060_6060_6060;
    const DEL: u64 = 0x0101_0101_0101_0101;

    let mut offset = prefix::<ASCII>(bytes);
    if offset == bytes.len() || !matches!(bytes[offset], b' '..=b'~') {
        return offset;
    }
    let mut words = bytes[offset..].chunks_exact(8);
    for chunk in &mut words {
        let word = u64::from_ne_bytes(chunk.try_into().unwrap());
        if (word & HIGH) != 0
            || (word.wrapping_add(BELOW_SPACE) & HIGH) != HIGH
            || (word.wrapping_add(DEL) & HIGH) != 0
        {
            return offset
                + chunk.iter().copied().take_while(|&byte| matches!(byte, b' '..=b'~')).count();
        }
        offset += 8;
    }
    offset
        + words.remainder().iter().copied().take_while(|&byte| matches!(byte, b' '..=b'~')).count()
}

/// Counts leading bytes of a valid UTF-8 slice that contain no C0 (`0x00..=0x1f`),
/// DEL (`0x7f`), or C1 (`[0xC2, 0x80..=0x9F]`) control sequences.
#[inline]
pub(super) fn printable_utf8_prefix(bytes: &[u8]) -> usize {
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const LOW_MASK: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const BELOW_SPACE: u64 = 0x6060_6060_6060_6060;
    const ONES: u64 = 0x0101_0101_0101_0101;
    const DEL_MASK: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const C2_MASK: u64 = 0xc2c2_c2c2_c2c2_c2c2;

    let mut offset = prefix::<UTF8>(bytes);
    while offset + 8 <= bytes.len() {
        let word = u64::from_ne_bytes(bytes[offset..offset + 8].try_into().unwrap());
        let has_c0 = (((word & LOW_MASK).wrapping_add(BELOW_SPACE) | word) & HIGH) != HIGH;
        let x_del = word ^ DEL_MASK;
        let has_del = (x_del.wrapping_sub(ONES) & !x_del & HIGH) != 0;
        let x_c2 = word ^ C2_MASK;
        let has_c2 = (x_c2.wrapping_sub(ONES) & !x_c2 & HIGH) != 0;
        if has_c0 || has_del || has_c2 {
            break;
        }
        offset += 8;
    }

    while offset < bytes.len() {
        let byte = bytes[offset];
        if byte < 0x20 || byte == 0x7f {
            break;
        }
        if byte == 0xc2 && matches!(bytes.get(offset + 1), Some(0x80..=0x9f)) {
            break;
        }
        offset += 1;
    }
    offset
}

// OSC accepts high bytes and DEL as data. Only C0 and parameter separators
// require the scalar transition, including at the end of a partial packet.
#[inline]
pub(super) fn osc_prefix(bytes: &[u8]) -> usize {
    let i = prefix::<OSC>(bytes);
    i + bytes[i..].iter().take_while(|&&b| b >= 0x20 && b != b';').count()
}
