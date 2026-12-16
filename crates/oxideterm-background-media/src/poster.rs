use crate::{
    MediaError, MediaFrame, MediaInfo, MemoryBudget, OutputParams, decoder::Decoder, pixels,
};
use image::ImageDecoder;
use std::io::Read;
use std::path::Path;

fn sized_still(
    path: &Path,
    output: OutputParams,
    budget: &MemoryBudget,
) -> Result<Option<(MediaInfo, image::DynamicImage, crate::PixelLease)>, MediaError> {
    if output.fit == crate::BackgroundFit::Tile {
        return Ok(None);
    }
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Ok(None);
    }
    let mut decoder = reader.into_decoder()?;
    let source = decoder.dimensions();
    let desired = crate::output_dimensions(source, output)?;
    let ratio = (desired.0 as f64 / source.0 as f64)
        .max(desired.1 as f64 / source.1 as f64)
        .min(1.0);
    if ratio >= 1.0 {
        if decoder.color_type() != image::ColorType::Rgb8 || output.blur > 0.01 {
            return Ok(None);
        }
        // Decode RGB directly into the beginning of the final allocation. Expanding
        // backward keeps unread triples intact and avoids a second full-size canvas.
        let bytes = pixels::pixel_bytes(source.0, source.1)?;
        let work = bytes.checked_mul(3).ok_or(MediaError::ResourceExhausted)?;
        let _scratch = budget.reserve(work)?;
        let lease = budget.reserve(bytes)?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(work as u64);
        decoder.set_limits(limits)?;
        let mut rgba = vec![0; bytes];
        let count = bytes / 4;
        decoder.read_image(&mut rgba[..count * 3])?;
        for pixel in (0..count).rev() {
            let start = pixel * 3;
            let color = [rgba[start], rgba[start + 1], rgba[start + 2], 255];
            rgba[pixel * 4..pixel * 4 + 4].copy_from_slice(&color);
        }
        let image = image::RgbaImage::from_raw(source.0, source.1, rgba)
            .ok_or(MediaError::InvalidOutput)?;
        return Ok(Some((
            MediaInfo {
                width: source.0,
                height: source.1,
                animated: false,
                frame_count: Some(1),
                loops: crate::LoopCount::Finite(1),
            },
            image::DynamicImage::ImageRgba8(image),
            lease,
        )));
    }
    // Some codecs keep the compressed input until their decoder is dropped.
    drop(decoder);
    // Fill may change the aspect ratio. Decode enough pixels for both axes, then
    // let the existing processor apply fit, blur and output limits once more.
    let target = (
        (source.0 as f64 * ratio).ceil() as u32,
        (source.1 as f64 * ratio).ceil() as u32,
    );
    let file = std::fs::File::open(path)?;
    let length =
        usize::try_from(file.metadata()?.len()).map_err(|_| MediaError::ResourceExhausted)?;
    let capacity = length.checked_add(1).ok_or(MediaError::ResourceExhausted)?;
    let _input = budget.reserve(capacity)?;
    let mut bytes = Vec::with_capacity(capacity);
    file.take(length as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > length {
        return Err(MediaError::ResourceExhausted);
    }
    let Some(info) = oxideterm_image_decoder::ImageInfo::read(&bytes, None)
        .map_err(|error| MediaError::Decode(error.to_string()))?
    else {
        return Ok(None);
    };
    let info = info.without_orientation();
    let scratch = if info.format == image::ImageFormat::Jpeg {
        // Account for native JPEG coefficient storage, even when IDCT output is reduced.
        pixels::pixel_bytes(source.0, source.1)?
            .checked_mul(3)
            .and_then(|n| n.checked_div(2))
    } else {
        (source.0 as usize)
            .checked_mul(16)
            .and_then(|n| n.checked_add(target.0 as usize * 128 + 65536))
    }
    .ok_or(MediaError::ResourceExhausted)?;
    let target_bytes = pixels::pixel_bytes(target.0, target.1)?;
    let scratch_lease = budget.reserve(
        scratch
            .checked_add(
                target_bytes
                    .checked_mul(2)
                    .ok_or(MediaError::ResourceExhausted)?,
            )
            .ok_or(MediaError::ResourceExhausted)?,
    )?;
    let output_lease = budget.reserve(target_bytes)?;
    let Some(pixels) = info
        .decode(&bytes, target)
        .map_err(|error| MediaError::Decode(error.to_string()))?
    else {
        return Ok(None);
    };
    // Release codec working buffers and file bytes now that only the downscaled
    // RGBA frame remains, so post-processing blur does not stack on top of them.
    drop(scratch_lease);
    drop(bytes);
    drop(_input);
    Ok(Some((
        MediaInfo {
            width: source.0,
            height: source.1,
            animated: false,
            frame_count: Some(1),
            loops: crate::LoopCount::Finite(1),
        },
        image::DynamicImage::ImageRgba8(pixels),
        output_lease,
    )))
}

// Galleries request many covers together. Admit one full-resolution poster decode at a time.
static POSTER_DECODE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Inspect playback capability without decoding pixels. Call on a background thread.
pub fn is_animated_media(path: &Path) -> Result<bool, MediaError> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    match reader.format() {
        Some(image::ImageFormat::Gif) => Ok(crate::gif_metadata::inspect(
            &mut std::io::BufReader::new(std::fs::File::open(path)?),
        )?
        .animated),
        Some(image::ImageFormat::WebP) => Ok(image_webp::WebPDecoder::new(
            std::io::BufReader::new(std::fs::File::open(path)?),
        )?
        .num_frames()
            > 1),
        Some(_) => Ok(false),
        None => {
            if path
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| {
                    value.eq_ignore_ascii_case("mp4") || value.eq_ignore_ascii_case("m4v")
                })
            {
                Ok(true)
            } else {
                Err(MediaError::Unsupported)
            }
        }
    }
}

/// Decode exactly one composed frame. Call on a background thread; video objects stay local.
pub fn decode_poster(
    path: &Path,
    output: OutputParams,
) -> Result<(MediaInfo, MediaFrame), MediaError> {
    let _decode = POSTER_DECODE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let budget = MemoryBudget::default();
    if let Some((info, image, lease)) = sized_still(path, output, &budget)? {
        return finish_poster(info, image, lease, output, &budget, false);
    }
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let (info, bgra, image) = {
        let mut decoder = Decoder::open(path, &budget, &cancelled)?;
        let (image, _, _) = decoder
            .next(&cancelled)?
            .ok_or_else(|| MediaError::Decode("media contains no frame".into()))?;
        (decoder.info.clone(), decoder.is_bgra(), image)
    };
    // Decoder working buffers are already released; account only for the
    // retained decoded frame while post-processing runs.
    let frame_lease = budget.reserve(pixels::pixel_bytes(image.width(), image.height())?)?;
    finish_poster(info, image, frame_lease, output, &budget, bgra)
}

fn finish_poster(
    info: MediaInfo,
    image: image::DynamicImage,
    source_lease: crate::PixelLease,
    output: OutputParams,
    budget: &MemoryBudget,
    bgra: bool,
) -> Result<(MediaInfo, MediaFrame), MediaError> {
    let (pixels, lease, (width, height)) =
        pixels::process_poster(image, source_lease, output, budget, bgra)?;
    Ok((
        info,
        MediaFrame {
            generation: 0,
            sequence: 1,
            timestamp: std::time::Duration::ZERO,
            duration: std::time::Duration::ZERO,
            processing_time: std::time::Duration::ZERO,
            width,
            height,
            pixels,
            native: None,
            _lease: Some(lease),
            recycle: None,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_png_poster_keeps_fit_pixels_and_native_tile_size() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("large.png");
        image::RgbaImage::from_pixel(3840, 2160, image::Rgba([20, 50, 80, 128]))
            .save(&path)
            .unwrap();
        for (fit, width, height, expected) in [
            (crate::BackgroundFit::Contain, 640, 360, (640, 360)),
            (crate::BackgroundFit::Fill, 384, 384, (384, 384)),
            (crate::BackgroundFit::Tile, 640, 360, (3840, 2160)),
        ] {
            let (info, frame) = decode_poster(
                &path,
                OutputParams {
                    width,
                    height,
                    fit,
                    blur: 0.0,
                    limits: Default::default(),
                },
            )
            .unwrap();
            assert_eq!((info.width, info.height), (3840, 2160));
            assert_eq!((frame.width, frame.height), expected);
            assert_eq!(&frame.pixels[..4], &[80, 50, 20, 128]);
            assert_eq!(&frame.pixels[frame.pixels.len() - 4..], &[80, 50, 20, 128]);
        }
        // Native RGB decoding expands in place. Distinct adjacent triples
        // expose a forward overwrite or a missing blue/red conversion.
        let rgb = image::RgbImage::from_raw(3, 1, vec![1, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
        rgb.save(&path).unwrap();
        let (_, frame) = decode_poster(
            &path,
            OutputParams {
                width: 3,
                height: 1,
                fit: crate::BackgroundFit::Cover,
                blur: 0.0,
                limits: Default::default(),
            },
        )
        .unwrap();
        assert_eq!(frame.pixels, [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255]);
    }

    #[test]
    fn poster_decodes_4k_static_webp_and_blurred_4k_png_within_budget() {
        let dir = tempfile::tempdir().unwrap();
        let canvas = image::RgbaImage::from_pixel(3840, 2160, image::Rgba([20, 50, 80, 255]));

        let webp_path = dir.path().join("4k.webp");
        canvas.save(&webp_path).unwrap();
        let (webp_info, webp_frame) = decode_poster(
            &webp_path,
            OutputParams {
                width: 1920,
                height: 1080,
                fit: crate::BackgroundFit::Cover,
                blur: 4.0,
                limits: Default::default(),
            },
        )
        .expect("4K static WebP should decode within the 192 MiB poster budget");
        assert_eq!((webp_info.width, webp_info.height), (3840, 2160));
        assert_eq!((webp_frame.width, webp_frame.height), (1920, 1080));
        assert_eq!(&webp_frame.pixels[..4], &[80, 50, 20, 255]);

        let png_path = dir.path().join("4k-blur.png");
        canvas.save(&png_path).unwrap();
        let (png_info, png_frame) = decode_poster(
            &png_path,
            OutputParams {
                width: 3840,
                height: 2160,
                fit: crate::BackgroundFit::Cover,
                blur: 6.0,
                limits: Default::default(),
            },
        )
        .expect("full-4K blurred PNG should decode within the 192 MiB poster budget");
        assert_eq!((png_info.width, png_info.height), (3840, 2160));
        assert_eq!((png_frame.width, png_frame.height), (3840, 2160));
        assert_eq!(&png_frame.pixels[..4], &[80, 50, 20, 255]);
    }
}
