// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{Bounds, DevicePixels, Pixels, Size, Window};
use oxideterm_remote_desktop::graphics::NativeFrame;
use std::sync::{Arc, OnceLock, Weak};
use tokio::sync::Notify;

#[cfg(not(target_os = "macos"))]
type Texture = Arc<dyn std::any::Any + Send + Sync>;

/// Retained by a presentation packet, never by the transport pool itself.
#[cfg_attr(target_os = "macos", derive(Debug))]
pub(crate) struct NativeDisplay {
    frame: NativeFrame,
    input: OnceLock<Weak<Notify>>,
    #[cfg(not(target_os = "macos"))]
    imported: std::sync::Mutex<Option<(gpui::AnyWindowHandle, u64, Texture)>>,
}

#[cfg(target_os = "macos")]
impl gpui::SurfaceLease for NativeDisplay {
    fn failed(&self) {
        self.fail();
    }
}

impl NativeDisplay {
    fn fail(&self) {
        self.frame.disable_pool();
        if let Some(input) = self.input.get().and_then(Weak::upgrade) {
            input.notify_one();
        }
    }
    pub(super) fn new(frame: NativeFrame) -> Self {
        Self {
            frame,
            input: OnceLock::new(),
            #[cfg(not(target_os = "macos"))]
            imported: Default::default(),
        }
    }

    pub(super) fn route(&self, input: &Arc<Notify>) {
        self.input.get_or_init(|| Arc::downgrade(input));
    }

    pub(super) fn disabled(&self) -> bool {
        self.frame.disabled()
    }

    pub(super) fn pixels(&self) -> Option<Vec<u8>> {
        self.frame
            .pixels()
            .map_err(|e| {
                self.frame.disable_pool();
                tracing::warn!(kind = ?e.kind(), "Native desktop readback failed");
            })
            .ok()
    }

    #[cfg(windows)]
    fn import(&self, window: &Window) -> Option<Texture> {
        use windows::Win32::Graphics::Direct3D11::ID3D11Device;
        let device = window.gpu_context()?.downcast::<ID3D11Device>().ok()?;
        if self.frame.gpu_produced() {
            let view = self.frame.surface().import_canvas(&device).ok()?;
            return Some(Arc::new(gpui::LeasedTexture {
                view,
                lease: Box::new(self.frame.clone()),
            }));
        }
        let (view, lease) = self
            .frame
            .surface()
            .import(&device, self.frame.clone())
            .ok()?;
        Some(Arc::new(gpui::LeasedTexture { view, lease }))
    }

    #[cfg(target_os = "linux")]
    fn import(&self, window: &Window) -> Option<Texture> {
        use oxideterm_remote_surface::dma_buf::Importer;
        if window.gpu_device_lost() == Some(true) {
            return None;
        }
        let importer = Importer::new(window.gpu_context()?)?;
        Some(
            importer
                .desktop(self.frame.surface(), self.frame.clone())
                .ok()?,
        )
    }

    pub(crate) fn paint(
        self: &Arc<Self>,
        window: &mut Window,
        bounds: Bounds<Pixels>,
        size: Size<DevicePixels>,
    ) {
        #[cfg(target_os = "macos")]
        window.paint_leased_video_surface(
            bounds,
            self.frame.surface().pixel_buffer(),
            0,
            size,
            Some(self.clone()),
        );

        #[cfg(not(target_os = "macos"))]
        {
            let owner = window.window_handle();
            let generation = window.renderer_resource_generation();
            let mut cache = self.imported.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((previous, resource, texture)) = cache.as_ref()
                && *previous == owner
                && *resource == generation
            {
                window.paint_video_texture(bounds, texture.clone(), size, 0, size);
                return;
            }
            if !self.disabled()
                && let Some(texture) = self.import(window)
            {
                *cache = Some((owner, generation, texture.clone()));
                window.paint_video_texture(bounds, texture, size, 0, size);
                return;
            }
            // Rebuild from the current ticket on the compositor, even if this
            // is the very last frame. Paint must never wait for a CPU copy.
            self.fail();
        }
    }
}
