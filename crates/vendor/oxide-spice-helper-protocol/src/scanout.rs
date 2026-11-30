//! Private datagram channel: one complete layout and its owned DMA-BUFs per draw.
use crate::HelperRect;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::{
        fd::{BorrowedFd, OwnedFd},
        unix::net::UnixDatagram,
    },
    path::{Path, PathBuf},
};

const DRAW_MAGIC: [u8; 4] = *b"OXGL";
const DRAW_WIRE_VERSION: u8 = 1;
const DRAW_HEADER_BYTES: usize = 60;
const DRAW_PLANE_BYTES: usize = 8;
const MAX_DRAW_PLANES: usize = 4;
const MAX_DRAW_WIRE_BYTES: usize = DRAW_HEADER_BYTES + DRAW_PLANE_BYTES * MAX_DRAW_PLANES;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Plane {
    pub offset: u32,
    pub stride: u32,
}
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Draw {
    pub frame_id: u64,
    pub connection_generation: u64,
    pub channel: u8,
    pub width: u32,
    pub height: u32,
    pub fourcc: u32,
    pub modifier: u64,
    pub top_down: bool,
    pub dirty: HelperRect,
    pub planes: Vec<Plane>,
}
impl Draw {
    fn valid(&self, count: usize) -> bool {
        (1..=MAX_DRAW_PLANES).contains(&count)
            && self.planes.len() == count
            && self.width > 0
            && self.height > 0
            && self.planes.iter().all(|p| p.stride != 0)
            && self
                .dirty
                .x
                .checked_add(self.dirty.width)
                .is_some_and(|x| x <= self.width)
            && self
                .dirty
                .y
                .checked_add(self.dirty.height)
                .is_some_and(|y| y <= self.height)
    }

    /// Encodes the fixed-layout metadata into a stack buffer with zero heap allocation.
    fn encode_binary(&self, out: &mut [u8; MAX_DRAW_WIRE_BYTES]) -> usize {
        out[0..4].copy_from_slice(&DRAW_MAGIC);
        out[4] = DRAW_WIRE_VERSION;
        out[5] = self.channel;
        out[6] = u8::from(self.top_down);
        out[7] = self.planes.len() as u8;
        out[8..16].copy_from_slice(&self.frame_id.to_le_bytes());
        out[16..24].copy_from_slice(&self.connection_generation.to_le_bytes());
        out[24..28].copy_from_slice(&self.width.to_le_bytes());
        out[28..32].copy_from_slice(&self.height.to_le_bytes());
        out[32..36].copy_from_slice(&self.fourcc.to_le_bytes());
        out[36..44].copy_from_slice(&self.modifier.to_le_bytes());
        out[44..48].copy_from_slice(&self.dirty.x.to_le_bytes());
        out[48..52].copy_from_slice(&self.dirty.y.to_le_bytes());
        out[52..56].copy_from_slice(&self.dirty.width.to_le_bytes());
        out[56..60].copy_from_slice(&self.dirty.height.to_le_bytes());
        let mut cursor = DRAW_HEADER_BYTES;
        for plane in &self.planes {
            out[cursor..cursor + 4].copy_from_slice(&plane.offset.to_le_bytes());
            out[cursor + 4..cursor + 8].copy_from_slice(&plane.stride.to_le_bytes());
            cursor += DRAW_PLANE_BYTES;
        }
        cursor
    }

    fn decode_binary(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() < DRAW_HEADER_BYTES {
            return Err(io::Error::other("truncated scanout header"));
        }
        if bytes[0..4] != DRAW_MAGIC || bytes[4] != DRAW_WIRE_VERSION {
            return Err(io::Error::other("unsupported scanout wire header"));
        }
        let channel = bytes[5];
        let top_down = match bytes[6] {
            0 => false,
            1 => true,
            _ => return Err(io::Error::other("invalid scanout orientation flag")),
        };
        let plane_count = usize::from(bytes[7]);
        if !(1..=MAX_DRAW_PLANES).contains(&plane_count) {
            return Err(io::Error::other("invalid scanout plane count"));
        }
        let expected_len = DRAW_HEADER_BYTES + plane_count * DRAW_PLANE_BYTES;
        if bytes.len() != expected_len {
            return Err(io::Error::other("invalid scanout datagram length"));
        }
        let read_u32 = |offset: usize| {
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"))
        };
        let read_u64 = |offset: usize| {
            u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("8 bytes"))
        };
        let mut planes = Vec::with_capacity(plane_count);
        let mut cursor = DRAW_HEADER_BYTES;
        for _ in 0..plane_count {
            planes.push(Plane {
                offset: read_u32(cursor),
                stride: read_u32(cursor + 4),
            });
            cursor += DRAW_PLANE_BYTES;
        }
        Ok(Self {
            frame_id: read_u64(8),
            connection_generation: read_u64(16),
            channel,
            width: read_u32(24),
            height: read_u32(28),
            fourcc: read_u32(32),
            modifier: read_u64(36),
            top_down,
            dirty: HelperRect {
                x: read_u32(44),
                y: read_u32(48),
                width: read_u32(52),
                height: read_u32(56),
            },
            planes,
        })
    }
}
pub struct Sender(UnixDatagram, crate::WireEncoding);
impl Sender {
    pub fn connect(path: &Path) -> io::Result<Self> {
        Self::connect_with_encoding(path, crate::WireEncoding::Legacy)
    }
    pub fn connect_with_encoding(path: &Path, encoding: crate::WireEncoding) -> io::Result<Self> {
        let s = UnixDatagram::unbound()?;
        s.connect(path)?;
        s.set_nonblocking(true)?;
        Ok(Self(s, encoding))
    }
    pub fn send(&self, draw: &Draw, fds: &[BorrowedFd<'_>]) -> io::Result<()> {
        if !draw.valid(fds.len()) {
            return Err(io::Error::other("invalid scanout layout"));
        }
        let mut data = [0u8; MAX_DRAW_WIRE_BYTES];
        let json;
        let payload = match self.1 {
            crate::WireEncoding::Legacy => {
                json = serde_json::to_vec(draw)?;
                json.as_slice()
            }
            crate::WireEncoding::Compact => {
                let len = draw.encode_binary(&mut data);
                &data[..len]
            }
        };
        let mut storage = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
        let mut ancillary = SendAncillaryBuffer::new(&mut storage);
        if !ancillary.push(SendAncillaryMessage::ScmRights(fds)) {
            return Err(io::Error::other("too many DMA-BUF planes"));
        }
        let n = sendmsg(
            &self.0,
            &[IoSlice::new(payload)],
            &mut ancillary,
            SendFlags::empty(),
        )?;
        if n != payload.len() {
            return Err(io::Error::other("short scanout datagram"));
        }
        Ok(())
    }
}
pub struct Receiver {
    socket: UnixDatagram,
    _dir: tempfile::TempDir,
    path: PathBuf,
}
impl Receiver {
    pub fn bind() -> io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::Builder::new()
            .prefix("oxgl")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let path = dir.path().join("fd");
        let socket = UnixDatagram::bind(&path)?;
        Ok(Self {
            socket,
            _dir: dir,
            path,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn socket(&self) -> &UnixDatagram {
        &self.socket
    }
    pub fn recv(&self) -> io::Result<(Draw, Vec<OwnedFd>)> {
        let mut storage = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
        let mut ancillary = RecvAncillaryBuffer::new(&mut storage);
        let mut data = [0u8; 2048];
        #[cfg(target_os = "linux")]
        let flags = RecvFlags::CMSG_CLOEXEC;
        #[cfg(not(target_os = "linux"))]
        let flags = RecvFlags::empty();
        let msg = recvmsg(
            &self.socket,
            &mut [IoSliceMut::new(&mut data)],
            &mut ancillary,
            flags,
        )?;
        let mut fds = vec![];
        for c in ancillary.drain() {
            if let RecvAncillaryMessage::ScmRights(items) = c {
                for fd in items {
                    #[cfg(not(target_os = "linux"))]
                    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
                    fds.push(fd);
                }
            }
        }
        if msg
            .flags
            .intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC)
        {
            return Err(io::Error::other("truncated scanout datagram"));
        }
        let payload = &data[..msg.bytes];
        let draw = if payload.starts_with(&DRAW_MAGIC) {
            Draw::decode_binary(payload)?
        } else {
            serde_json::from_slice(payload)?
        };
        if !draw.valid(fds.len()) {
            return Err(io::Error::other("invalid scanout layout"));
        }
        Ok((draw, fds))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, Write};
    use std::os::fd::AsFd;
    #[test]
    fn transfers_owned_plane_with_its_layout() {
        let rx = Receiver::bind().unwrap();
        for mode in [crate::WireEncoding::Legacy, crate::WireEncoding::Compact] {
            let tx = Sender::connect_with_encoding(rx.path(), mode).unwrap();
            let mut f = tempfile::tempfile().unwrap();
            f.write_all(b"plane").unwrap();
            f.rewind().unwrap();
            tx.send(
                &Draw {
                    frame_id: 7,
                    connection_generation: 1,
                    channel: 2,
                    width: 1,
                    height: 1,
                    fourcc: 1,
                    modifier: 0,
                    top_down: true,
                    dirty: HelperRect {
                        x: 0,
                        y: 0,
                        width: 1,
                        height: 1,
                    },
                    planes: vec![Plane {
                        stride: 4,
                        offset: 0,
                    }],
                },
                &[f.as_fd()],
            )
            .unwrap();
            drop(f);
            let mut magic = [0; 4];
            rustix::net::recv(rx.socket(), &mut magic[..], RecvFlags::PEEK).unwrap();
            assert_eq!(
                &magic,
                if mode == crate::WireEncoding::Compact {
                    b"OXGL"
                } else {
                    b"{\"fr"
                }
            );
            let (d, mut fd) = rx.recv().unwrap();
            assert_eq!((d.frame_id, d.channel, d.planes[0].stride), (7, 2, 4));
            let mut bytes = vec![];
            std::fs::File::from(fd.pop().unwrap())
                .read_to_end(&mut bytes)
                .unwrap();
            assert_eq!(bytes, b"plane");
        }
    }
}
