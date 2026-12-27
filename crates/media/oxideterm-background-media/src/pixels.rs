use crate::{BackgroundFit, MediaError, MemoryBudget, OutputParams, PixelLease};
use image::{DynamicImage, GenericImageView};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(crate) struct RecycledPixels {
    pub bytes: usize,
    pub buffers: Vec<(Vec<u8>, crate::PixelLease)>,
}

#[derive(Default)]
pub(crate) struct Processor {
    // The decoder's working-set lease covers one input even when output is scaled.
    video_input: Vec<u8>,
    resizer: fast_image_resize::Resizer,
    scratch: Option<crate::PixelLease>,
    shape: Option<((u32, u32), (u32, u32))>,
    pub pool: Arc<Mutex<RecycledPixels>>,
}

pub(crate) fn pixel_bytes(width: u32, height: u32) -> Result<usize, MediaError> {
    if width == 0 || height == 0 {
        return Err(MediaError::Decode("empty canvas".into()));
    }
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(MediaError::ResourceExhausted)
}

pub fn output_dimensions(
    source: (u32, u32),
    output: OutputParams,
) -> Result<(u32, u32), MediaError> {
    output.limits.validate()?;
    pixel_bytes(source.0, source.1)?;
    if output.width == 0 || output.height == 0 || !output.blur.is_finite() || output.blur < 0.0 {
        return Err(MediaError::InvalidOutput);
    }
    let (width, height) = source;
    let dimensions = if output.fit == BackgroundFit::Tile {
        source
    } else if output.fit == BackgroundFit::Fill {
        (width.min(output.width), height.min(output.height))
    } else {
        let width_limited = u64::from(output.width) * u64::from(height)
            <= u64::from(output.height) * u64::from(width);
        let (numerator, denominator) = if width_limited == (output.fit == BackgroundFit::Contain) {
            (output.width.min(width), width)
        } else {
            (output.height.min(height), height)
        };
        let scale = |edge: u32| {
            (u64::from(edge) * u64::from(numerator)).div_ceil(u64::from(denominator)) as u32
        };
        (scale(width), scale(height))
    };
    let max_width = output
        .limits
        .max_width
        .unwrap_or(dimensions.0)
        .min(dimensions.0);
    let max_height = output
        .limits
        .max_height
        .unwrap_or(dimensions.1)
        .min(dimensions.1);
    let scale =
        (max_width as f64 / dimensions.0 as f64).min(max_height as f64 / dimensions.1 as f64);
    Ok((
        (dimensions.0 as f64 * scale).floor().max(1.0) as u32,
        (dimensions.1 as f64 * scale).floor().max(1.0) as u32,
    ))
}

pub(crate) fn process_poster(
    image: DynamicImage,
    source_lease: PixelLease,
    output: OutputParams,
    budget: &MemoryBudget,
    bgra: bool,
) -> Result<(Vec<u8>, PixelLease, (u32, u32)), MediaError> {
    Processor::default().process_with_lease(image, Some(source_lease), output, budget, bgra, false)
}

impl Processor {
    pub(crate) fn take_video_input(&mut self) -> Vec<u8> {
        if !self.video_input.is_empty() {
            return std::mem::take(&mut self.video_input);
        }
        if self.shape.is_some_and(|(input, output)| input == output) {
            // A returned full-size GPU output becomes decoder workspace. Its
            // output lease ends here; process() admits it again on publication.
            let old = self
                .pool
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .buffers
                .pop();
            if let Some((pixels, _lease)) = old {
                return pixels;
            }
        }
        Vec::new()
    }

    pub(crate) fn recycle_video_input(&mut self, image: DynamicImage) {
        self.video_input = image.into_rgba8().into_raw();
    }

    pub fn process(
        &mut self,
        image: DynamicImage,
        output: OutputParams,
        budget: &MemoryBudget,
        bgra: bool,
    ) -> Result<(Vec<u8>, PixelLease, (u32, u32)), MediaError> {
        self.process_with_lease(image, None, output, budget, bgra, true)
    }

    fn process_with_lease(
        &mut self,
        image: DynamicImage,
        mut source_lease: Option<PixelLease>,
        output: OutputParams,
        budget: &MemoryBudget,
        bgra: bool,
        retain_scratch: bool,
    ) -> Result<(Vec<u8>, PixelLease, (u32, u32)), MediaError> {
        let dimensions = output_dimensions(image.dimensions(), output)?;
        let bytes = pixel_bytes(dimensions.0, dimensions.1)?;
        let shape = (image.dimensions(), dimensions);
        if self.shape != Some(shape) {
            self.resizer.reset_internal_buffers();
            self.scratch = None;
            let mut pool = self.pool.lock().unwrap_or_else(|error| error.into_inner());
            pool.buffers.clear();
            pool.bytes = if shape.0 != dimensions || bgra {
                bytes
            } else {
                0
            };
            self.shape = Some(shape);
        }
        let resizing = dimensions != image.dimensions();
        let reused = if resizing {
            self.pool
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .buffers
                .pop()
        } else {
            None
        };
        let (mut pixels, result_lease) = match reused {
            Some(buffer) => buffer,
            None if !resizing => {
                // When the decoded image already matches the output size, adopt
                // its existing lease instead of double-counting the same buffer.
                let lease = match source_lease.take() {
                    Some(lease) => lease,
                    None => budget.reserve(bytes)?,
                };
                (Vec::new(), lease)
            }
            None => {
                let lease = budget.reserve(bytes)?;
                (vec![0; bytes], lease)
            }
        };
        let image = if resizing {
            if self.scratch.is_none() {
                // Opaque video skips the full-size alpha buffer. U8x4 convolution runs
                // vertically first, retaining source-width × output-height pixels.
                let scratch_bytes = if bgra {
                    let coefficients = (shape.0.0 as usize + shape.0.1 as usize) * 128;
                    pixel_bytes(shape.0.0, dimensions.1)? + coefficients + 4
                } else {
                    pixel_bytes(shape.0.0, shape.0.1)? * 3
                };
                self.scratch = Some(budget.reserve(scratch_bytes)?);
            }
            let image = DynamicImage::ImageRgba8(image.into_rgba8());
            let mut target = fast_image_resize::images::Image::from_slice_u8(
                dimensions.0,
                dimensions.1,
                &mut pixels,
                fast_image_resize::PixelType::U8x4,
            )
            .map_err(|error| MediaError::Decode(error.to_string()))?;
            self.resizer
                .resize(
                    &image,
                    &mut target,
                    &fast_image_resize::ResizeOptions::new()
                        .use_alpha(!bgra)
                        .resize_alg(fast_image_resize::ResizeAlg::Convolution(
                            fast_image_resize::FilterType::Bilinear,
                        )),
                )
                .map_err(|error| MediaError::Decode(error.to_string()))?;
            if bgra && retain_scratch {
                self.recycle_video_input(image);
            } else {
                drop(image);
            }
            drop(source_lease);
            if !retain_scratch {
                // Poster processing is one-shot; release resize working memory
                // before reserving blur scratch so large 4K frames do not overlap.
                self.resizer.reset_internal_buffers();
                self.scratch = None;
            }
            DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(dimensions.0, dimensions.1, pixels)
                    .expect("validated frame dimensions"),
            )
        } else {
            // No processing needs a copy when the decoder already produced the requested size.
            drop(pixels);
            image
        };
        let _blur_scratch = budget.reserve(if output.blur > 0.01 { bytes * 4 } else { 0 })?;
        let image = if output.blur > 0.01 && bgra {
            // Video is opaque; the box-filter approximation avoids a radius-dependent convolution cost.
            let blurred = image.fast_blur(output.blur);
            if !resizing && retain_scratch {
                self.recycle_video_input(image);
            }
            blurred
        } else if output.blur > 0.01 {
            image.blur(output.blur)
        } else {
            image
        };
        let mut pixels = image.into_rgba8().into_raw();
        if !bgra {
            oxideterm_pixels::Transform::SwapRedBlue.apply(&mut pixels);
        }
        Ok((pixels, result_lease, dimensions))
    }
}
