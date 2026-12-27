// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ChildChannel, HostChannel, Layout, invalid};
use mach2::{
    bootstrap::{bootstrap_look_up, bootstrap_port, bootstrap_register},
    mach_port::{
        mach_port_allocate, mach_port_deallocate, mach_port_destroy, mach_port_insert_right,
    },
    message::*,
    port::MACH_PORT_RIGHT_RECEIVE,
    traps::mach_task_self,
};
use objc2_core_foundation::{CFDictionary, CFRetained, CFType};
use objc2_core_video::*;
use objc2_io_surface::IOSurfaceRef;
use std::{
    io,
    ptr::{self, NonNull},
};
use uuid::Uuid;

fn name(endpoint: [u8; 16]) -> [libc::c_char; 128] {
    let mut bytes = [0; 128];
    for (out, byte) in bytes
        .iter_mut()
        .zip(format!("org.oxideterm.frame.{}", Uuid::from_bytes(endpoint)).bytes())
    {
        *out = byte as libc::c_char;
    }
    bytes
}

/// Only a fresh receive right is registered, never the IOSurface itself.
/// Destroying it also invalidates the transient launchd registration.
pub struct Inbox {
    port: u32,
    endpoint: [u8; 16],
}

impl Inbox {
    pub fn open() -> io::Result<Self> {
        let mut port = 0;
        // SAFETY: each successful allocation is owned by the guard below.
        unsafe {
            let task = mach_task_self();
            if mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &mut port) != 0 {
                return Err(invalid());
            }
            let inbox = Self {
                port,
                endpoint: *Uuid::new_v4().as_bytes(),
            };
            if mach_port_insert_right(task, port, port, MACH_MSG_TYPE_MAKE_SEND) != 0
                || bootstrap_register(bootstrap_port, name(inbox.endpoint).as_mut_ptr(), port) != 0
            {
                return Err(invalid());
            }
            Ok(inbox)
        }
    }

    pub fn endpoint(&self) -> [u8; 16] {
        self.endpoint
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        // SAFETY: this task created both rights and did not transfer ownership.
        unsafe {
            mach_port_destroy(mach_task_self(), self.port);
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Packet {
    header: mach_msg_header_t,
    body: mach_msg_body_t,
    descriptor: mach_msg_port_descriptor_t,
    trailer: mach_msg_trailer_t,
}

const WIRE: u32 = std::mem::offset_of!(Packet, trailer) as u32;

pub(super) fn send(endpoint: [u8; 16], surface: Option<&IOSurfaceRef>) -> io::Result<()> {
    let mut msg = Packet::default();
    let h = &mut msg.header;
    h.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0);
    // SAFETY: both send rights are local references. COPY_SEND leaves the
    // originals ours on both success and failure. Never send a numeric port ID.
    unsafe {
        if bootstrap_look_up(
            bootstrap_port,
            name(endpoint).as_ptr(),
            &mut h.msgh_remote_port,
        ) != 0
        {
            return Err(invalid());
        }
        if let Some(buffer) = surface {
            h.msgh_bits |= MACH_MSGH_BITS_COMPLEX;
            msg.body.msgh_descriptor_count = 1;
            msg.descriptor =
                mach_msg_port_descriptor_t::new(buffer.create_mach_port(), MACH_MSG_TYPE_COPY_SEND);
        }
        let destination = h.msgh_remote_port;
        let result = mach_msg(
            ptr::from_mut(&mut msg).cast(),
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            WIRE,
            0,
            0,
            0,
            0,
        );
        mach_port_deallocate(mach_task_self(), destination);
        if msg.descriptor.name != 0 {
            mach_port_deallocate(mach_task_self(), msg.descriptor.name);
        }
        if result != 0 {
            return Err(invalid());
        }
    }
    Ok(())
}

pub struct Surface {
    buffer: CFRetained<CVPixelBuffer>,
    layout: Layout,
}

// SAFETY: the CoreVideo buffer is retained, has immutable dimensions and
// supports cross-thread locks. Only the exclusive producer can write it.
unsafe impl Send for Surface {}
unsafe impl Sync for Surface {}

impl Surface {
    pub(super) fn grant(
        _: &mut HostChannel,
        layout: Layout,
        endpoint: [u8; 16],
    ) -> io::Result<Self> {
        let options = CFDictionary::from_slices(
            &[unsafe { kCVPixelBufferIOSurfacePropertiesKey }],
            &[&*CFDictionary::<CFType, CFType>::empty()],
        );
        let mut raw = ptr::null_mut();
        // SAFETY: creation returns a +1 reference through this out parameter.
        let status = unsafe {
            CVPixelBufferCreate(
                None,
                layout.width as usize,
                layout.height as usize,
                kCVPixelFormatType_32BGRA,
                Some(options.as_opaque()),
                NonNull::from(&mut raw),
            )
        };
        let surface = Self::checked(status, raw, layout)?;
        let io = CVPixelBufferGetIOSurface(Some(&surface.buffer)).ok_or_else(invalid)?;
        send(endpoint, Some(&io))?;
        Ok(surface)
    }

    pub(super) fn receive(_: &mut ChildChannel, layout: Layout, inbox: &Inbox) -> io::Result<Self> {
        let mut msg = Packet::default();
        // SAFETY: the packet has room for one port and the default trailer.
        unsafe {
            if mach_msg(
                ptr::from_mut(&mut msg).cast(),
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                size_of::<Packet>() as u32,
                inbox.port,
                crate::OPEN_TIMEOUT.as_millis() as u32,
                0,
            ) != 0
            {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let surface = if msg.header.msgh_size == WIRE
                && msg.header.msgh_bits & MACH_MSGH_BITS_COMPLEX != 0
                && msg.body.msgh_descriptor_count == 1
                && msg.descriptor.type_ == MACH_MSG_PORT_DESCRIPTOR as u8
            {
                IOSurfaceRef::lookup_from_mach_port(msg.descriptor.name)
            } else {
                None
            };
            mach_msg_destroy(ptr::from_mut(&mut msg).cast());
            let surface = surface.ok_or_else(invalid)?;
            let mut raw = ptr::null_mut();
            let status =
                CVPixelBufferCreateWithIOSurface(None, &surface, None, NonNull::from(&mut raw));
            Self::checked(status, raw, layout)
        }
    }

    fn checked(status: i32, raw: *mut CVPixelBuffer, layout: Layout) -> io::Result<Self> {
        if status != kCVReturnSuccess {
            return Err(invalid());
        }
        // SAFETY: both callers use the CoreVideo Create convention.
        let buffer = unsafe { CFRetained::from_raw(NonNull::new(raw).ok_or_else(invalid)?) };
        let surface = CVPixelBufferGetIOSurface(Some(&buffer)).ok_or_else(invalid)?;
        if surface.width() != layout.width as usize
            || surface.height() != layout.height as usize
            || surface.pixel_format() != kCVPixelFormatType_32BGRA
            || surface.bytes_per_row() < layout.width as usize * 4
            || surface
                .bytes_per_row()
                .checked_mul(surface.height())
                .is_none_or(|n| n > surface.alloc_size())
        {
            return Err(invalid());
        }
        Ok(Self { buffer, layout })
    }

    pub fn pixel_buffer(&self) -> CFRetained<CVPixelBuffer> {
        self.buffer.clone()
    }

    pub fn pixel_buffer_ptr(&self) -> *const std::ffi::c_void {
        std::ptr::from_ref(&*self.buffer).cast()
    }

    fn access(
        &self,
        flags: CVPixelBufferLockFlags,
        f: impl FnOnce(*mut u8, usize),
    ) -> io::Result<()> {
        // SAFETY: pointers stay inside the lock and the verified IOSurface.
        unsafe {
            if CVPixelBufferLockBaseAddress(&self.buffer, flags) != 0 {
                return Err(invalid());
            }
            let base = CVPixelBufferGetBaseAddress(&self.buffer).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRow(&self.buffer);
            if !base.is_null() {
                f(base, stride);
            }
            if CVPixelBufferUnlockBaseAddress(&self.buffer, flags) != 0 || base.is_null() {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() != self.layout.bytes {
            return Err(invalid());
        }
        self.access(CVPixelBufferLockFlags::empty(), |base, stride| {
            for (y, row) in bytes
                .chunks_exact(self.layout.width as usize * 4)
                .enumerate()
            {
                // SAFETY: the unpublished slot is exclusively owned by this writer.
                unsafe {
                    let dst = std::slice::from_raw_parts_mut(base.add(y * stride), row.len());
                    oxideterm_pixels::Transform::ForceOpaque.copy_from_ptr(row.as_ptr(), dst);
                }
            }
        })
    }

    pub fn read(&self, bytes: &mut [u8]) -> io::Result<()> {
        if bytes.len() != self.layout.bytes {
            return Err(invalid());
        }
        self.access(CVPixelBufferLockFlags::ReadOnly, |base, stride| {
            for (y, row) in bytes
                .chunks_exact_mut(self.layout.width as usize * 4)
                .enumerate()
            {
                // SAFETY: copy the locked row into private memory; skip alignment padding.
                unsafe {
                    oxideterm_pixels::Transform::ForceOpaque
                        .copy_from_ptr(base.add(y * stride), row)
                };
            }
        })
    }
}
