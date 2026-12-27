use oxideterm_background_media::{MediaError, MediaFrame};
use oxideterm_remote_surface::dma_buf::{self, LinearBgra};
use std::sync::Arc;

pub(crate) struct Importer(dma_buf::Importer);

impl Importer {
    pub fn new(context: Box<dyn std::any::Any>) -> Option<Self> {
        dma_buf::Importer::new(context).map(Self)
    }

    pub fn import(
        &self,
        frame: Arc<MediaFrame>,
        lease: Arc<crate::gpu_budget::GpuLease>,
    ) -> Result<Arc<wgpu::TextureView>, MediaError> {
        let native = frame.native.as_ref().ok_or(MediaError::Unsupported)?;
        let plane = LinearBgra {
            fd: &native.fd,
            width: native.width,
            height: native.height,
            offset: native.offset,
            stride: native.stride,
            bytes: native.byte_len(),
        };
        // SAFETY: the media reader validated the linear layout and waited on
        // the write fence. Retaining the sample prevents decoder pool reuse.
        unsafe { self.0.import(plane, (frame.clone(), lease)) }.map_err(|error| {
            if error.kind() == std::io::ErrorKind::Unsupported {
                MediaError::Unsupported
            } else {
                MediaError::Decode(error.to_string())
            }
        })
    }
}
