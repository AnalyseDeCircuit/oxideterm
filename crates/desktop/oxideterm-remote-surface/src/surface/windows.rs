// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ChildChannel, HostChannel, Inbox, Layout, invalid};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HMODULE},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, PCWSTR},
};

fn device() -> io::Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: no borrowed context escapes. A software adapter isn't a
    // substitute for a failed hardware import.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
        .map_err(io::Error::other)?;
    }
    device.ok_or_else(invalid)
}

fn open(device: &ID3D11Device, handle: &OwnedHandle) -> io::Result<ID3D11Texture2D> {
    let device: ID3D11Device1 = device.cast().map_err(io::Error::other)?;
    // SAFETY: only an NT handle transferred by this pool can be opened.
    unsafe {
        device
            .OpenSharedResource1(HANDLE(handle.as_raw_handle()))
            .map_err(io::Error::other)
    }
}

fn description(layout: Layout) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: layout.width,
        Height: layout.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
        ..Default::default()
    }
}

fn create(device: &ID3D11Device, desc: &D3D11_TEXTURE2D_DESC) -> io::Result<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: a single non-multisampled BGRA texture with an owned out parameter.
    unsafe {
        device
            .CreateTexture2D(desc, None, Some(&mut texture))
            .map_err(io::Error::other)?;
    }
    texture.ok_or_else(invalid)
}

fn acquire(texture: &ID3D11Texture2D) -> io::Result<IDXGIKeyedMutex> {
    let mutex: IDXGIKeyedMutex = texture.cast().map_err(io::Error::other)?;
    // SAFETY: the mapped slot ticket controls turn-taking, while the mutex
    // orders the two GPUs' command streams. WAIT_TIMEOUT and WAIT_ABANDONED
    // are positive HRESULTs, so Result::is_ok is not a sufficient test.
    unsafe {
        let status = (Interface::vtable(&mutex).AcquireSync)(Interface::as_raw(&mutex), 0, 0);
        if status.0 != 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(mutex)
    }
}

struct Consumer<T> {
    mutex: IDXGIKeyedMutex,
    _ticket: T,
}

impl<T> Drop for Consumer<T> {
    fn drop(&mut self) {
        // SAFETY: ReleaseSync orders pending draws before the next successful
        // producer AcquireSync. Return the ticket only after releasing the key.
        unsafe {
            let _ = self.mutex.ReleaseSync(0);
        }
    }
}

pub struct Surface {
    handle: OwnedHandle,
    texture: ID3D11Texture2D,
    layout: Layout,
}

impl Surface {
    pub fn shared_handle(&self) -> std::os::windows::io::RawHandle {
        self.handle.as_raw_handle()
    }

    // Snapshot into a device-local texture while holding the key only for
    // CopyResource. Retained GPUI scenes must not block a later MCP capture.
    fn copy_to(&self, device: &ID3D11Device, staging: bool) -> io::Result<ID3D11Texture2D> {
        let shared = open(device, &self.handle)?;
        let mut desc = description(self.layout);
        if staging {
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        }
        let texture = create(device, &desc)?;
        // SAFETY: both resources have identical dimensions and format on this device.
        unsafe {
            let context = device.GetImmediateContext().map_err(io::Error::other)?;
            let key = acquire(&shared)?;
            context.CopyResource(&texture, &shared);
            key.ReleaseSync(0).map_err(io::Error::other)?;
        }
        Ok(texture)
    }

    pub fn import_canvas(&self, device: &ID3D11Device) -> io::Result<ID3D11ShaderResourceView> {
        let texture = self.copy_to(device, false)?;
        let mut view = None;
        // SAFETY: the view retains the private copy after this call.
        unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut view)) }
            .map_err(io::Error::other)?;
        view.ok_or_else(invalid)
    }

    pub fn read(&self, output: &mut [u8]) -> io::Result<()> {
        if output.len() != self.layout.bytes {
            return Err(invalid());
        }
        // Only explicit capture or recovery pays for a CPU staging allocation.
        unsafe {
            let device = self.texture.GetDevice().map_err(io::Error::other)?;
            let staging = self.copy_to(&device, true)?;
            let context = device.GetImmediateContext().map_err(io::Error::other)?;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .map_err(io::Error::other)?;
            let pitch = map.RowPitch as usize;
            let width = self.layout.width as usize * 4;
            if map.pData.is_null() || pitch < width {
                context.Unmap(&staging, 0);
                return Err(invalid());
            }
            for (y, row) in output.chunks_exact_mut(width).enumerate() {
                oxideterm_pixels::Transform::ForceOpaque
                    .copy_from_ptr(map.pData.cast::<u8>().add(y * pitch), row);
            }
            context.Unmap(&staging, 0);
        }
        Ok(())
    }

    pub(super) fn grant(
        channel: &mut HostChannel,
        layout: Layout,
        _: [u8; 16],
    ) -> io::Result<Self> {
        let mut desc = description(layout);
        desc.MiscFlags =
            (D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX).0 as u32;
        let texture = create(&device()?, &desc)?;
        let resource: IDXGIResource1 = texture.cast().map_err(io::Error::other)?;
        // SAFETY: CreateSharedHandle returns a new, unnamed, closeable NT handle.
        let handle = unsafe {
            let raw = resource
                .CreateSharedHandle(
                    None,
                    DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
                    PCWSTR::null(),
                )
                .map_err(io::Error::other)?;
            OwnedHandle::from_raw_handle(raw.0)
        };
        channel.send_handle(&handle)?;
        Ok(Self {
            handle,
            texture,
            layout,
        })
    }

    pub(super) fn receive(
        channel: &mut ChildChannel,
        layout: Layout,
        _: &Inbox,
    ) -> io::Result<Self> {
        let handle = channel.receive_handle()?;
        let texture = open(&device()?, &handle)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: reject a mismatched row pitch before any upload.
        unsafe {
            texture.GetDesc(&mut desc);
        }
        if desc.Width != layout.width
            || desc.Height != layout.height
            || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        {
            return Err(invalid());
        }
        Ok(Self {
            handle,
            texture,
            layout,
        })
    }

    pub(crate) fn write(
        &mut self,
        mapping: &mut crate::ChildMapping,
        offset: usize,
        input: &[u8],
    ) -> io::Result<()> {
        if input.len() != self.layout.bytes {
            return Err(invalid());
        }
        let dst = mapping.0.pixels(offset, input.len())?;
        // SAFETY: use the unpublished L1 slot for normalization and recovery.
        // UpdateSubresource consumes the source before returning.
        unsafe {
            oxideterm_pixels::Transform::ForceOpaque.copy_from_ptr(
                input.as_ptr(),
                std::slice::from_raw_parts_mut(dst, input.len()),
            );
            let context = self
                .texture
                .GetDevice()
                .and_then(|d| d.GetImmediateContext())
                .map_err(io::Error::other)?;
            let mutex = acquire(&self.texture)?;
            context.UpdateSubresource(&self.texture, 0, None, dst.cast(), self.layout.width * 4, 0);
            mutex.ReleaseSync(0).map_err(io::Error::other)
        }
    }

    /// Open on the actual GPUI device. Incompatible adapters fail the import
    /// rather than accidentally sampling a different device's texture.
    pub fn import(
        &self,
        device: &ID3D11Device,
        ticket: impl Send + Sync + 'static,
    ) -> io::Result<(
        ID3D11ShaderResourceView,
        Box<dyn std::any::Any + Send + Sync>,
    )> {
        let shared = open(device, &self.handle)?;
        let mut view = None;
        // SAFETY: the shared texture is shader-readable and belongs to device.
        unsafe {
            device
                .CreateShaderResourceView(&shared, None, Some(&mut view))
                .map_err(io::Error::other)?;
        }
        Ok((
            view.ok_or_else(invalid)?,
            Box::new(Consumer {
                mutex: acquire(&shared)?,
                _ticket: ticket,
            }),
        ))
    }
}
