// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ChildChannel, HostChannel, Inbox, Layout, invalid};
use memmap2::{MmapOptions, MmapRaw};
use rustix::ioctl::opcode;
use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};

// Linux UAPI: dma-heap.h, udmabuf.h and dma-buf.h. Both allocations are
// single-plane linear ARGB8888, with no unknown tiling or compression.
#[repr(C)]
struct HeapAllocation {
    len: u64,
    fd: u32,
    fd_flags: u32,
    heap_flags: u64,
}

#[repr(C)]
struct Udmabuf {
    memfd: u32,
    flags: u32,
    offset: u64,
    size: u64,
}

fn allocate(bytes: usize) -> io::Result<OwnedFd> {
    if let Ok(heap) = File::open("/dev/dma_heap/system") {
        let mut data = HeapAllocation {
            len: bytes as u64,
            fd: 0,
            fd_flags: (libc::O_RDWR | libc::O_CLOEXEC) as u32,
            heap_flags: 0,
        };
        // SAFETY: DMA_HEAP_IOCTL_ALLOC returns one new descriptor on success.
        unsafe {
            if libc::ioctl(
                heap.as_raw_fd(),
                opcode::read_write::<HeapAllocation>(b'H', 0) as _,
                &mut data,
            ) == 0
            {
                return Ok(OwnedFd::from_raw_fd(data.fd as i32));
            }
        }
    }
    let device = File::open("/dev/udmabuf")?;
    let mem = crate::native::allocate(bytes)?;
    let data = Udmabuf {
        memfd: mem.as_raw_fd() as u32,
        flags: 1,
        offset: 0,
        size: bytes as u64,
    };
    // SAFETY: the range covers a page-aligned sealed memfd. UDMABUF_CREATE
    // transfers a new CLOEXEC descriptor, not the backing memfd.
    let raw = unsafe {
        libc::ioctl(
            device.as_raw_fd(),
            opcode::write::<Udmabuf>(b'u', 0x42) as _,
            &data,
        )
    };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

pub struct Surface {
    fd: OwnedFd,
    mapping: MmapRaw,
    layout: Layout,
}

impl Surface {
    fn len(layout: Layout) -> io::Result<usize> {
        // SAFETY: sysconf has no pointer arguments. Large-page ARM hosts
        // must round the allocation to the actual kernel page size.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page <= 0 {
            return Err(invalid());
        }
        layout
            .bytes
            .checked_next_multiple_of(page as usize)
            .ok_or_else(invalid)
    }

    fn map(fd: OwnedFd, layout: Layout) -> io::Result<Self> {
        let len = Self::len(layout)?;
        if rustix::fs::fstat(&fd)?.st_size < len as i64 {
            return Err(invalid());
        }
        let mapping = MmapOptions::new().len(len).map_raw(fd.as_raw_fd())?;
        Ok(Self {
            fd,
            mapping,
            layout,
        })
    }

    pub(super) fn grant(
        channel: &mut HostChannel,
        layout: Layout,
        _: [u8; 16],
    ) -> io::Result<Self> {
        let surface = Self::map(allocate(Self::len(layout)?)?, layout)?;
        channel.send_fd(&surface.fd, surface.mapping.len())?;
        Ok(surface)
    }

    pub(super) fn receive(
        channel: &mut ChildChannel,
        layout: Layout,
        _: &Inbox,
    ) -> io::Result<Self> {
        Self::map(channel.receive_fd(Self::len(layout)?)?, layout)
    }

    pub fn dma_buf(&self) -> (&OwnedFd, usize, u32, u32) {
        (
            &self.fd,
            self.mapping.len(),
            self.layout.width,
            self.layout.height,
        )
    }

    fn sync(&self, flags: u64) -> io::Result<()> {
        loop {
            // SAFETY: DMA_BUF_IOCTL_SYNC takes one u64 flags field.
            let result = unsafe {
                libc::ioctl(
                    self.fd.as_raw_fd(),
                    opcode::write::<u64>(b'b', 0) as _,
                    &flags,
                )
            };
            if result == 0 {
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if !matches!(err.raw_os_error(), Some(libc::EAGAIN | libc::EINTR)) {
                return Err(err);
            }
        }
    }

    pub fn write(&mut self, input: &[u8]) -> io::Result<()> {
        if input.len() != self.layout.bytes {
            return Err(invalid());
        }
        self.sync(2)?;
        // SAFETY: the writer owns the unpublished slot and the CPU write interval.
        unsafe {
            let output = std::slice::from_raw_parts_mut(self.mapping.as_mut_ptr(), input.len());
            oxideterm_pixels::Transform::ForceOpaque.copy_from_ptr(input.as_ptr(), output);
        }
        self.sync(2 | 4)
    }

    pub fn read(&self, output: &mut [u8]) -> io::Result<()> {
        if output.len() != self.layout.bytes {
            return Err(invalid());
        }
        self.sync(1)?;
        // SAFETY: the reader retains the ticket until this private copy ends.
        unsafe {
            oxideterm_pixels::Transform::ForceOpaque.copy_from_ptr(self.mapping.as_ptr(), output)
        };
        self.sync(1 | 4)
    }
}
