// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Host-allocated full BGRA surfaces. The transport fixes the layout, so
//! a helper cannot supply arbitrary file names, GPU pointers or strides.

use super::{ChildChannel, HostChannel, invalid};
use std::io;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as backend;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as backend;

pub use backend::Surface;
#[cfg(target_os = "macos")]
pub use macos::Inbox;

#[cfg(not(target_os = "macos"))]
pub struct Inbox;

#[cfg(not(target_os = "macos"))]
impl Inbox {
    pub fn open() -> io::Result<Self> {
        Ok(Self)
    }

    pub fn endpoint(&self) -> [u8; 16] {
        [0; 16]
    }
}

#[derive(Clone, Copy)]
struct Layout {
    width: u32,
    height: u32,
    bytes: usize,
}

impl Layout {
    fn new(width: u32, height: u32) -> io::Result<Self> {
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n > 0 && n <= 128 * 1024 * 1024)
            .ok_or_else(invalid)?;
        Ok(Self {
            width,
            height,
            bytes,
        })
    }
}

impl HostChannel {
    pub fn grant_surface(
        &mut self,
        width: u32,
        height: u32,
        endpoint: [u8; 16],
    ) -> io::Result<Surface> {
        Surface::grant(self, Layout::new(width, height)?, endpoint)
    }

    pub fn decline_surface(&mut self, endpoint: [u8; 16]) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        return macos::send(endpoint, None);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = endpoint;
            self.decline()
        }
    }
}

impl ChildChannel {
    pub fn receive_surface(
        &mut self,
        width: u32,
        height: u32,
        inbox: &Inbox,
    ) -> io::Result<Surface> {
        Surface::receive(self, Layout::new(width, height)?, inbox)
    }
}
