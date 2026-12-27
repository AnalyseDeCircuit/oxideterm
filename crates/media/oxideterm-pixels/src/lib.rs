// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Packed four-byte pixels. The owner decides whether alpha is data or padding.

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
mod neon;
#[cfg(target_arch = "x86_64")]
mod x86;

/// The source and destination may be unaligned. Only complete pixels are transformed.
#[derive(Clone, Copy)]
pub enum Transform {
    SwapRedBlue,
    RgbaToOpaqueBgra,
    ForceOpaque,
}

impl Transform {
    pub fn apply(self, pixels: &mut [u8]) {
        if matches!(self, Self::ForceOpaque) {
            force_opaque(pixels);
            return;
        }
        let ptr = pixels.as_mut_ptr();
        // SAFETY: each block is loaded before overwriting the same bytes.
        unsafe { self.run(ptr, ptr, pixels.len()) }
    }

    pub fn copy(self, src: &[u8], dst: &mut [u8]) {
        assert_eq!(src.len(), dst.len());
        // SAFETY: the two slices are disjoint and equally sized.
        unsafe { self.copy_from_ptr(src.as_ptr(), dst) }
    }

    /// Copy without creating a reference into a peer's mapping.
    ///
    /// # Safety
    /// The source must be readable for dst.len() initialized bytes, disjoint
    /// from dst and kept mapped for the entire call.
    pub unsafe fn copy_from_ptr(self, src: *const u8, dst: &mut [u8]) {
        // SAFETY: the caller guarantees the input range and non-overlap.
        unsafe { self.run(src, dst.as_mut_ptr(), dst.len()) }
    }

    #[inline]
    unsafe fn run(self, src: *const u8, dst: *mut u8, len: usize) {
        // SAFETY: the source and destination are either identical or disjoint.
        unsafe {
            match self {
                Self::SwapRedBlue => convert::<true, false>(src, dst, len),
                Self::RgbaToOpaqueBgra => convert::<true, true>(src, dst, len),
                Self::ForceOpaque => convert::<false, true>(src, dst, len),
            }
        }
    }
}

// Already opaque frames need no stores. Check one cache line at a time.
fn force_opaque(bytes: &mut [u8]) {
    const ALPHA: u128 =
        u128::from_ne_bytes([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    let (lines, tail) = bytes.as_chunks_mut::<64>();
    for line in lines {
        let (words, _) = line.as_chunks_mut::<16>();
        let mask = words
            .iter()
            .fold(ALPHA, |mask, w| mask & u128::from_ne_bytes(*w));
        if mask != ALPHA {
            for w in words {
                *w = (u128::from_ne_bytes(*w) | ALPHA).to_ne_bytes();
            }
        }
    }
    for pixel in tail.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
}

#[cfg(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
))]
const SWIZZLE: [u8; 16] = [2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15];

#[inline]
unsafe fn convert<const SWAP: bool, const OPAQUE: bool>(src: *const u8, dst: *mut u8, len: usize) {
    // SAFETY: kernels only process complete vectors, with no alignment requirement.
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    let start = unsafe { neon::blocks::<SWAP, OPAQUE>(src, dst, len) };
    #[cfg(target_arch = "x86_64")]
    let start = unsafe { x86::blocks::<SWAP, OPAQUE>(src, dst, len) };
    #[cfg(not(any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_feature = "neon")
    )))]
    let start = 0;
    for i in (start..len / 4 * 4).step_by(4) {
        // SAFETY: the bounds above leave at least four bytes in both ranges.
        unsafe {
            let mut pixel = src.add(i).cast::<[u8; 4]>().read();
            if SWAP {
                pixel.swap(0, 2);
            }
            if OPAQUE {
                pixel[3] = 255;
            }
            dst.add(i).cast::<[u8; 4]>().write(pixel);
        }
    }
}

#[cfg(test)]
mod tests;
