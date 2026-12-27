// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use core::arch::aarch64::*;

#[inline]
pub(super) unsafe fn blocks<const SWAP: bool, const OPAQUE: bool>(
    src: *const u8,
    dst: *mut u8,
    len: usize,
) -> usize {
    let end = len / 16 * 16;
    // SAFETY: NEON is enabled and the unaligned accesses stay in complete blocks.
    unsafe {
        let order = vld1q_u8(super::SWIZZLE.as_ptr());
        let alpha = vreinterpretq_u8_u32(vdupq_n_u32(u32::from_ne_bytes([0, 0, 0, 255])));
        for i in (0..end).step_by(16) {
            let mut pixels = vld1q_u8(src.add(i));
            if SWAP {
                pixels = vqtbl1q_u8(pixels, order);
            }
            if OPAQUE {
                pixels = vorrq_u8(pixels, alpha);
            }
            vst1q_u8(dst.add(i), pixels);
        }
    }
    end
}
