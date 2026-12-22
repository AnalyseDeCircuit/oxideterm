// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Scan full vectors only. Short tails belong to the portable scanners.
//! A candidate is not a consumed byte: the parser still owns the boundary.

pub(super) const ASCII: u8 = 0;
pub(super) const OSC: u8 = 1;
pub(super) const UTF8: u8 = 2;

#[inline]
pub(super) fn prefix<const KIND: u8>(bytes: &[u8]) -> usize {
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
        #[cfg(feature = "std")]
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

    #[cfg(feature = "std")]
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
