// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{OPEN_TIMEOUT, invalid};
use memmap2::{MmapOptions, MmapRaw};
use rustix::{
    io::{FdFlags, fcntl_setfd},
    net::{
        RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
        SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
    },
};
use std::{
    io::{self, IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
        unix::{net::UnixDatagram, process::CommandExt},
    },
    process::{Child, Command},
};

pub struct HostChannel(UnixDatagram);
pub struct ChildChannel(UnixDatagram);

pub(super) struct Mapping(MmapRaw);

impl Mapping {
    fn map(fd: &OwnedFd, len: usize) -> io::Result<Self> {
        if rustix::fs::fstat(fd)?.st_size < len as i64 {
            return Err(invalid());
        }
        MmapOptions::new()
            .len(len)
            .map_raw(fd.as_raw_fd())
            .map(Self)
    }

    pub(super) fn ptr(&self) -> *mut u8 {
        self.0.as_mut_ptr()
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn allocate(len: usize) -> io::Result<OwnedFd> {
    use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
    let fd = memfd_create(
        "oxideterm-frame",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?;
    rustix::fs::ftruncate(&fd, len as u64)?;
    // A writable peer must not be able to truncate a live reader's mapping.
    fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
    Ok(fd)
}

#[cfg(target_os = "macos")]
fn allocate(len: usize) -> io::Result<OwnedFd> {
    use rustix::shm::{self, Mode, OFlags};
    // Darwin limits POSIX shm names to 31 bytes. Remove the name before
    // allocating storage; only this descriptor and its transferred copy remain.
    let name = format!("/ot-{:024x}", uuid::Uuid::new_v4().as_u128() >> 32);
    let fd = shm::open(
        name.as_str(),
        OFlags::CREATE | OFlags::EXCL | OFlags::RDWR,
        Mode::RUSR | Mode::WUSR,
    )?;
    shm::unlink(name.as_str())?;
    rustix::fs::ftruncate(&fd, len as u64)?;
    Ok(fd)
}

impl HostChannel {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Option<(Self, u64)>)> {
        let Ok((host, peer)) = UnixDatagram::pair() else {
            return command.spawn().map(|child| (child, None));
        };
        if host.set_nonblocking(true).is_err() || peer.as_raw_fd() <= 2 {
            return command.spawn().map(|child| (child, None));
        }
        let raw = peer.as_raw_fd();
        // SAFETY: change only the child's descriptor table, never the parent's.
        // The closure owns the socket and uses only async-signal-safe fcntl.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(peer.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok((command.spawn()?, Some((Self(host), raw as u64))))
    }

    pub(super) fn send_mapping(&self, len: usize) -> io::Result<Mapping> {
        let fd = allocate(len)?;
        let mapping = Mapping::map(&fd, len)?;
        self.send_fd(&fd, len)?;
        Ok(mapping)
    }

    pub(crate) fn send_fd(&self, fd: &OwnedFd, len: usize) -> io::Result<()> {
        let fds = [fd.as_fd()];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
            return Err(invalid());
        }
        let bytes = (len as u64).to_le_bytes();
        if sendmsg(
            &self.0,
            &[IoSlice::new(&bytes)],
            &mut control,
            SendFlags::empty(),
        )? != bytes.len()
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn decline(&self) -> io::Result<()> {
        self.0.send(&[0; 8]).map(|_| ())
    }
}

impl ChildChannel {
    /// # Safety
    /// `raw` must be the uniquely owned socket inherited from HostChannel::spawn.
    pub unsafe fn take(raw: u64) -> io::Result<Self> {
        let raw = i32::try_from(raw).map_err(|_| invalid())?;
        if raw <= 2 {
            return Err(invalid());
        }
        // SAFETY: ownership transfers once, before any helper subprocess can run.
        let socket = unsafe { UnixDatagram::from_raw_fd(raw) };
        fcntl_setfd(&socket, FdFlags::CLOEXEC)?;
        socket.set_read_timeout(Some(OPEN_TIMEOUT))?;
        Ok(Self(socket))
    }

    pub(super) fn receive_mapping(&self, len: usize) -> io::Result<Mapping> {
        Mapping::map(&self.receive_fd(len)?, len)
    }

    pub(crate) fn receive_fd(&self, len: usize) -> io::Result<OwnedFd> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut bytes = [0; 8];
        #[cfg(target_os = "linux")]
        let flags = RecvFlags::CMSG_CLOEXEC;
        #[cfg(target_os = "macos")]
        let flags = RecvFlags::empty();
        let msg = recvmsg(
            &self.0,
            &mut [IoSliceMut::new(&mut bytes)],
            &mut control,
            flags,
        )?;
        if msg.bytes != bytes.len() || u64::from_le_bytes(bytes) != len as u64 {
            return Err(invalid());
        }
        let Some(RecvAncillaryMessage::ScmRights(mut fds)) = control.drain().next() else {
            return Err(invalid());
        };
        let fd = fds.next().ok_or_else(invalid)?;
        fcntl_setfd(&fd, FdFlags::CLOEXEC)?;
        Ok(fd)
    }
}
