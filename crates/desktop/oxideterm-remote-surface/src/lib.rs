// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Host-created pixel mappings. The native backends only transfer resources;
//! frame ordering, epochs and pixel formats live in oxideterm-remote-desktop.

#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use std::{
    io,
    num::NonZeroU64,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

#[cfg(unix)]
#[path = "unix.rs"]
mod native;
#[cfg(windows)]
#[path = "windows.rs"]
mod native;

pub use native::{ChildChannel, HostChannel};

pub const MAX_SLOTS: usize = 4;
// The mapping starts with a separate cache line for the publication counters.
// Each counter is zero until a writer publishes a non-zero sequence.
const HEADER: usize = 64;
const OPEN_TIMEOUT: Duration = Duration::from_millis(500);

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid graphics mapping")
}

fn total_len(bytes: usize) -> io::Result<usize> {
    bytes
        .checked_add(HEADER)
        .filter(|n| *n <= isize::MAX as usize)
        .ok_or_else(invalid)
}

struct View(native::Mapping);

impl View {
    fn counter(&self, slot: u8) -> io::Result<&AtomicU64> {
        let index = usize::from(slot);
        if index >= MAX_SLOTS {
            return Err(invalid());
        }
        // SAFETY: both backends map page-aligned, writable memory. The header
        // is reserved for atomics and never overlaps the pixel byte ranges.
        Ok(unsafe { AtomicU64::from_ptr(self.0.ptr().cast::<u64>().add(index)) })
    }

    fn pixels(&self, start: usize, count: usize) -> io::Result<*mut u8> {
        let offset = total_len(start)?;
        if count > self.0.len().checked_sub(offset).ok_or_else(invalid)? {
            return Err(invalid());
        }
        // SAFETY: the complete region is inside this live mapping.
        Ok(unsafe { self.0.ptr().add(offset) })
    }

    fn read(&self, offset: usize, output: &mut [u8]) -> io::Result<()> {
        let ptr = self.pixels(offset, output.len())?;
        // SAFETY: the destination is private and disjoint. No reference to
        // peer-writable memory escapes, and every bit pattern is valid for u8.
        unsafe { std::ptr::copy_nonoverlapping(ptr, output.as_mut_ptr(), output.len()) };
        Ok(())
    }
}

/// Exposes only copies into private storage. A helper mapping is never used
/// as a Rust slice, an allocator-owned Vec, or a deferred GPU upload source.
pub struct HostMapping(View);
pub struct ChildMapping(View);

impl HostChannel {
    pub fn grant(&mut self, bytes: usize) -> io::Result<HostMapping> {
        self.send_mapping(total_len(bytes)?)
            .map(|mapping| HostMapping(View(mapping)))
    }
}

impl ChildChannel {
    pub fn receive(&mut self, bytes: usize) -> io::Result<ChildMapping> {
        self.receive_mapping(total_len(bytes)?)
            .map(|mapping| ChildMapping(View(mapping)))
    }
}

impl HostMapping {
    pub fn ready(&self, slot: u8, sequence: NonZeroU64) -> io::Result<bool> {
        Ok(self.0.counter(slot)?.load(Ordering::Acquire) == sequence.get())
    }

    /// Fuse the private snapshot and channel normalization. Even on a
    /// compromised peer, no borrowed slice aliases the shared pixels.
    pub fn read_opaque_bgra(&self, offset: usize, output: &mut [u8], rgba: bool) -> io::Result<()> {
        let ptr = self.0.pixels(offset, output.len())?;
        let (pixels, tail) = output.as_chunks_mut::<4>();
        if !tail.is_empty() {
            return Err(invalid());
        }
        for (i, pixel) in pixels.iter_mut().enumerate() {
            // SAFETY: each four-byte load is within the checked range. The
            // value is copied before inspecting any component.
            let [a, g, b, _] = unsafe { ptr.add(i * 4).cast::<[u8; 4]>().read() };
            *pixel = if rgba { [b, g, a, 255] } else { [a, g, b, 255] };
        }
        Ok(())
    }

    pub fn release(&self, slot: u8, sequence: NonZeroU64) -> io::Result<()> {
        self.0
            .counter(slot)?
            .compare_exchange(sequence.get(), 0, Ordering::Release, Ordering::Relaxed)
            .map(|_| ())
            .map_err(|_| invalid())
    }
}

impl ChildMapping {
    pub fn clear(&mut self, offset: usize, count: usize) -> io::Result<()> {
        let ptr = self.0.pixels(offset, count)?;
        // SAFETY: the checked range is fully within an unpublished writable slot.
        unsafe { std::ptr::write_bytes(ptr, 0, count) };
        Ok(())
    }

    pub fn recover(&self, offset: usize, output: &mut [u8]) -> io::Result<()> {
        self.0.read(offset, output)
    }

    pub fn payload_len(&self) -> usize {
        self.0.0.len() - HEADER
    }

    pub fn released(&self, slot: u8) -> io::Result<bool> {
        Ok(self.0.counter(slot)?.load(Ordering::Acquire) == 0)
    }

    pub fn write(&mut self, offset: usize, input: &[u8]) -> io::Result<()> {
        let ptr = self.0.pixels(offset, input.len())?;
        // SAFETY: the source is a private slice. The writer owns the slot
        // until publication and the mapping is checked for the whole write.
        unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), ptr, input.len()) };
        Ok(())
    }

    pub fn publish(&mut self, slot: u8, sequence: NonZeroU64) -> io::Result<()> {
        self.0
            .counter(slot)?
            .compare_exchange(0, sequence.get(), Ordering::Release, Ordering::Relaxed)
            .map(|_| ())
            .map_err(|_| invalid())
    }
}
