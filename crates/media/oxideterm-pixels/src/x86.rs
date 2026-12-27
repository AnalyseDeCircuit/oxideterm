// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use core::arch::x86_64::*;

#[inline]
pub(super) unsafe fn blocks<const SWAP: bool, const OPAQUE: bool>(
    src: *const u8,
    dst: *mut u8,
    len: usize,
) -> usize {
    // SAFETY: only enter kernels supported by this CPU.
    unsafe {
        if len >= 32 && std::is_x86_feature_detected!("avx2") {
            avx2::<SWAP, OPAQUE>(src, dst, len)
        } else if len >= 16 && std::is_x86_feature_detected!("ssse3") {
            ssse3::<SWAP, OPAQUE>(src, dst, len)
        } else {
            0
        }
    }
}

#[target_feature(enable = "avx2")]
unsafe fn avx2<const SWAP: bool, const OPAQUE: bool>(
    src: *const u8,
    dst: *mut u8,
    len: usize,
) -> usize {
    let end = len / 32 * 32;
    // SAFETY: the shuffle operates within each 128-bit lane. No tail is read.
    unsafe {
        let order = _mm256_broadcastsi128_si256(_mm_loadu_si128(super::SWIZZLE.as_ptr().cast()));
        let alpha = _mm256_set1_epi32(-0x0100_0000);
        for i in (0..end).step_by(32) {
            let mut v = _mm256_loadu_si256(src.add(i).cast());
            if SWAP {
                v = _mm256_shuffle_epi8(v, order);
            }
            if OPAQUE {
                v = _mm256_or_si256(v, alpha);
            }
            _mm256_storeu_si256(dst.add(i).cast(), v);
        }
    }
    end
}

#[target_feature(enable = "ssse3")]
unsafe fn ssse3<const SWAP: bool, const OPAQUE: bool>(
    src: *const u8,
    dst: *mut u8,
    len: usize,
) -> usize {
    let end = len / 16 * 16;
    // SAFETY: unaligned loads and stores are restricted to complete vectors.
    unsafe {
        let order = _mm_loadu_si128(super::SWIZZLE.as_ptr().cast());
        let alpha = _mm_set1_epi32(-0x0100_0000);
        for i in (0..end).step_by(16) {
            let mut v = _mm_loadu_si128(src.add(i).cast());
            if SWAP {
                v = _mm_shuffle_epi8(v, order);
            }
            if OPAQUE {
                v = _mm_or_si128(v, alpha);
            }
            _mm_storeu_si128(dst.add(i).cast(), v);
        }
    }
    end
}
