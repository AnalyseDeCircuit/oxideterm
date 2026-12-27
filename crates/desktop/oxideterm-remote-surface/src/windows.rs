// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{OPEN_TIMEOUT, invalid};
use std::{
    io::{self, PipeReader, PipeWriter, Read, Write},
    os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    process::{Child, Command},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, INVALID_HANDLE_VALUE},
    System::{
        Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        },
        Pipes::{PIPE_NOWAIT, PeekNamedPipe, SetNamedPipeHandleState},
        Threading::GetCurrentProcess,
    },
};

pub struct HostChannel {
    process: OwnedHandle,
    output: PipeWriter,
}

pub struct ChildChannel(PipeReader);

pub(super) struct Mapping {
    address: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// SAFETY: a mapped view belongs to the process, not the mapping thread.
// Ownership is transferred to one worker; this type is not Sync.
unsafe impl Send for Mapping {}

impl Mapping {
    fn map(handle: &OwnedHandle, len: usize) -> io::Result<Self> {
        // SAFETY: map the exact range from the host-created page-file section.
        let address = unsafe { MapViewOfFile(handle.as_raw_handle(), FILE_MAP_WRITE, 0, 0, len) };
        if address.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { address, len })
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn ptr(&self) -> *mut u8 {
        self.address.Value.cast()
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of a successful MapViewOfFile.
        unsafe { UnmapViewOfFile(self.address) };
    }
}

fn duplicate(process: &OwnedHandle, source: RawHandle) -> io::Result<u64> {
    let mut remote = null_mut();
    // SAFETY: both handles remain live for this call. The result belongs
    // exclusively to the child and must not be closed in this process.
    if unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            source,
            process.as_raw_handle(),
            &mut remote,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(remote as usize as u64)
}

impl HostChannel {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Option<(Self, u64)>)> {
        let child = command.spawn()?;
        let channel = Self::connect(&child).ok();
        Ok((child, channel))
    }

    fn connect(child: &Child) -> io::Result<(Self, u64)> {
        let process = child.as_handle().try_clone_to_owned()?;
        let (input, output) = io::pipe()?;
        // SAFETY: a slow or disconnected helper must never block the stdout
        // reader on a full return pipe. Only this endpoint changes mode.
        if unsafe { SetNamedPipeHandleState(output.as_raw_handle(), &PIPE_NOWAIT, null(), null()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        let remote = duplicate(&process, input.as_raw_handle())?;
        Ok((Self { process, output }, remote))
    }

    pub(super) fn send_mapping(&mut self, len: usize) -> io::Result<Mapping> {
        // SAFETY: the unnamed section has no filesystem path or inherited
        // handle. The logical frame budget bounds the allocation size.
        let raw = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null(),
                PAGE_READWRITE,
                ((len as u64) >> 32) as u32,
                len as u32,
                null(),
            )
        };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the preceding call created this process-local handle.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mapping = Mapping::map(&handle, len)?;
        self.send_handle(&handle)?;
        Ok(mapping)
    }

    pub(crate) fn send_handle(&mut self, handle: &OwnedHandle) -> io::Result<()> {
        let remote = duplicate(&self.process, handle.as_raw_handle())?;
        self.output.write_all(&remote.to_le_bytes())
    }

    pub fn decline(&mut self) -> io::Result<()> {
        self.output.write_all(&[0; 8])
    }
}

impl ChildChannel {
    /// # Safety
    /// `raw` must be the pipe handle transferred by HostChannel::spawn, taken once.
    pub unsafe fn take(raw: u64) -> io::Result<Self> {
        let handle = raw as usize as RawHandle;
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(invalid());
        }
        // SAFETY: ownership is transferred by the host at process startup.
        Ok(Self(unsafe { PipeReader::from_raw_handle(handle) }))
    }

    pub(super) fn receive_mapping(&mut self, len: usize) -> io::Result<Mapping> {
        Mapping::map(&self.receive_handle()?, len)
    }

    pub(crate) fn receive_handle(&mut self) -> io::Result<OwnedHandle> {
        let start = Instant::now();
        let mut bytes = [0; 8];
        loop {
            let mut available = 0;
            // SAFETY: only query the available count on our private pipe.
            if unsafe {
                PeekNamedPipe(
                    self.0.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            if available >= bytes.len() as u32 {
                break;
            }
            if start.elapsed() >= OPEN_TIMEOUT {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.0.read_exact(&mut bytes)?;
        let raw = u64::from_le_bytes(bytes) as usize as RawHandle;
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            return Err(invalid());
        }
        // SAFETY: only the host has the write end; it duplicates one section
        // handle into this process for every nonzero response.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        Ok(handle)
    }
}
