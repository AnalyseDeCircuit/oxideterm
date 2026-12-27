use crate::{
    MediaError, MediaFrame, MediaInfo, MemoryBudget, OutputParams, decoder::Decoder, pixels,
};
use image::{ImageDecoder, ImageFormat};
use std::io::{BufRead, BufReader, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{colorspace::ColorSpace, options::DecoderOptions},
};

const POSTER_INPUT_BYTES: usize = 128 * 1024;

// The image crate's JPEG adapter reads the entire file even for dimensions.
// Use its underlying codec directly so a cache probe only needs the header.
fn jpeg_header<R: BufRead + Seek>(input: R) -> Result<(JpegDecoder<R>, (u32, u32)), MediaError> {
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(input, options);
    decoder
        .decode_headers()
        .map_err(|error| MediaError::Decode(error.to_string()))?;
    let (width, height) = decoder.dimensions().ok_or(MediaError::InvalidOutput)?;
    Ok((decoder, (width as u32, height as u32)))
}

/// Inspect the raw canvas used for poster admission without decoding pixels.
pub fn poster_dimensions(path: &Path) -> Result<(u32, u32), MediaError> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    if reader.format() == Some(ImageFormat::Jpeg) {
        return Ok(jpeg_header(reader.into_inner())?.1);
    }
    Ok(reader.into_dimensions()?)
}

fn still_info((width, height): (u32, u32)) -> MediaInfo {
    MediaInfo {
        width,
        height,
        animated: false,
        frame_count: Some(1),
        loops: crate::LoopCount::Finite(1),
    }
}

type Still = (MediaInfo, image::DynamicImage, crate::PixelLease);

fn thumbnail_target(
    source: (u32, u32),
    output: OutputParams,
) -> Result<Option<(u32, u32)>, MediaError> {
    if output.fit == crate::BackgroundFit::Tile {
        return Ok(None);
    }
    // Fill can change the aspect ratio. Decode enough pixels for both axes.
    let desired = crate::output_dimensions(source, output)?;
    let ratio = (desired.0 as f64 / source.0 as f64).max(desired.1 as f64 / source.1 as f64);
    Ok((ratio < 1.0).then(|| {
        (
            (source.0 as f64 * ratio).ceil() as u32,
            (source.1 as f64 * ratio).ceil() as u32,
        )
    }))
}

fn native_rgb(
    source: (u32, u32),
    budget: &MemoryBudget,
    decode: impl FnOnce(&mut [u8], usize) -> Result<(), MediaError>,
) -> Result<Option<Still>, MediaError> {
    let bytes = pixels::pixel_bytes(source.0, source.1)?;
    let work = bytes.checked_mul(3).ok_or(MediaError::ResourceExhausted)?;
    let _scratch = budget.reserve(work)?;
    let lease = budget.reserve(bytes)?;
    let mut rgba = vec![0; bytes];
    let count = bytes / 4;
    decode(&mut rgba[..count * 3], work)?;
    // Expanding backward keeps unread triples intact without a second canvas.
    for pixel in (0..count).rev() {
        let start = pixel * 3;
        let color = [rgba[start], rgba[start + 1], rgba[start + 2], 255];
        rgba[pixel * 4..pixel * 4 + 4].copy_from_slice(&color);
    }
    let image =
        image::RgbaImage::from_raw(source.0, source.1, rgba).ok_or(MediaError::InvalidOutput)?;
    Ok(Some((
        still_info(source),
        image::DynamicImage::ImageRgba8(image),
        lease,
    )))
}

fn native_jpeg(
    mut decoder: JpegDecoder<impl BufRead + Seek>,
    source: (u32, u32),
    output: OutputParams,
    budget: &MemoryBudget,
) -> Result<Option<Still>, MediaError> {
    let grayscale = match decoder.input_colorspace() {
        Some(ColorSpace::Luma) => true,
        Some(ColorSpace::LumaA | ColorSpace::RGBA) | None => return Ok(None),
        _ => false,
    };
    if !grayscale && output.blur <= 0.01 {
        return native_rgb(source, budget, |rgb, _| {
            decoder
                .decode_into(rgb)
                .map_err(|error| MediaError::Decode(error.to_string()))
        });
    }
    // Keep the original channels for the blur kernel, just like the image adapter.
    let bytes = pixels::pixel_bytes(source.0, source.1)?;
    let _scratch = budget.reserve(bytes.checked_mul(3).ok_or(MediaError::ResourceExhausted)?)?;
    let lease = budget.reserve(bytes)?;
    if grayscale {
        decoder.set_options(decoder.options().jpeg_set_out_colorspace(ColorSpace::Luma));
    }
    let pixels = decoder
        .decode()
        .map_err(|error| MediaError::Decode(error.to_string()))?;
    let image = if grayscale {
        image::GrayImage::from_raw(source.0, source.1, pixels).map(image::DynamicImage::ImageLuma8)
    } else {
        image::RgbImage::from_raw(source.0, source.1, pixels).map(image::DynamicImage::ImageRgb8)
    }
    .ok_or(MediaError::InvalidOutput)?;
    Ok(Some((still_info(source), image, lease)))
}

fn sized_still(
    path: &Path,
    output: OutputParams,
    budget: &MemoryBudget,
) -> Result<Option<Still>, MediaError> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let Some(format @ (ImageFormat::Png | ImageFormat::Jpeg)) = reader.format() else {
        return Ok(None);
    };
    if format == ImageFormat::Png && output.fit == crate::BackgroundFit::Tile {
        return Ok(None);
    }
    let file = reader.into_inner().into_inner();
    let length = file.metadata()?.len();
    let capacity = length.min(POSTER_INPUT_BYTES as u64) as usize;
    let _input = budget.reserve(capacity)?;
    let mut input = BufReader::with_capacity(capacity, &file);
    let (source, target) = if format == ImageFormat::Jpeg {
        let (decoder, source) = jpeg_header(&mut input)?;
        let Some(target) = thumbnail_target(source, output)? else {
            return native_jpeg(decoder, source, output, budget);
        };
        (source, target)
    } else {
        let mut decoder =
            image::codecs::png::PngDecoder::with_limits(&mut input, image::Limits::default())?;
        let source = decoder.dimensions();
        let Some(target) = thumbnail_target(source, output)? else {
            if output.blur > 0.01 || decoder.color_type() != image::ColorType::Rgb8 {
                return Ok(None);
            }
            return native_rgb(source, budget, |rgb, work| {
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(work as u64);
                decoder.set_limits(limits)?;
                Ok(decoder.read_image(rgb)?)
            });
        };
        (source, target)
    };
    // Keep the existing encoded-size admission limit even though the input is streamed.
    let remaining = usize::try_from(length)
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or(MediaError::ResourceExhausted)?
        - capacity;
    let _encoded = budget.reserve(remaining)?;
    let scratch = if format == ImageFormat::Jpeg {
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
    let _scratch = budget.reserve(
        scratch
            .checked_add(
                target_bytes
                    .checked_mul(2)
                    .ok_or(MediaError::ResourceExhausted)?,
            )
            .ok_or(MediaError::ResourceExhausted)?,
    )?;
    let output_lease = budget.reserve(target_bytes)?;
    // Reuse the buffered header when possible instead of reopening the file.
    let header =
        i64::try_from(input.stream_position()?).map_err(|_| MediaError::ResourceExhausted)?;
    input.seek_relative(-header)?;
    let pixels = oxideterm_image_decoder::ImageInfo::decode_unoriented_thumbnail(
        input, format, source, target,
    )
    .map_err(|error| MediaError::Decode(error.to_string()))?;
    if file.metadata()?.len() != length {
        return Err(MediaError::ResourceExhausted);
    }
    let Some(pixels) = pixels else {
        return Ok(None);
    };
    Ok(Some((
        still_info(source),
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
        Some(image::ImageFormat::Gif) => {
            Ok(crate::gif_metadata::inspect(&mut reader.into_inner())?.animated)
        }
        Some(image::ImageFormat::WebP) => {
            Ok(image_webp::WebPDecoder::new(reader.into_inner())?.num_frames() > 1)
        }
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
    decode_poster_cancellable(path, output, &AtomicBool::new(false))
}

/// A queued preview may lose its last owner while waiting for the decoder.
pub fn decode_poster_cancellable(
    path: &Path,
    output: OutputParams,
    cancelled: &AtomicBool,
) -> Result<(MediaInfo, MediaFrame), MediaError> {
    let _decode = POSTER_DECODE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if cancelled.load(Ordering::Acquire) {
        return Err(MediaError::Cancelled);
    }
    let budget = MemoryBudget::default();
    if let Some((info, image, lease)) = sized_still(path, output, &budget)? {
        if cancelled.load(Ordering::Acquire) {
            return Err(MediaError::Cancelled);
        }
        return finish_poster(info, image, lease, output, &budget, false);
    }
    let (info, bgra, image) = {
        let mut decoder = Decoder::open(path, &budget, cancelled)?;
        let (image, _, _) = decoder
            .next(cancelled, Vec::new())?
            .ok_or_else(|| MediaError::Decode("media contains no frame".into()))?;
        (decoder.info.clone(), decoder.is_bgra(), image)
    };
    if cancelled.load(Ordering::Acquire) {
        return Err(MediaError::Cancelled);
    }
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
    fn jpeg_poster_keeps_raw_orientation_and_bgra_at_both_sizes() {
        use image::ImageEncoder;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("poster.jpg");
        let rgb = image::RgbImage::from_fn(128, 64, |x, _| {
            image::Rgb(if x < 64 { [255, 0, 0] } else { [0, 0, 255] })
        });
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new(std::fs::File::create(&path).unwrap());
        // Orientation 6 rotates a viewer image but must not rotate a background.
        encoder
            .set_exif_metadata(vec![
                73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
            ])
            .unwrap();
        encoder
            .write_image(&rgb, 128, 64, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert_eq!(poster_dimensions(&path).unwrap(), (128, 64));
        for (width, height) in [(128, 64), (32, 16)] {
            let (_, frame) = decode_poster(
                &path,
                OutputParams {
                    width,
                    height,
                    fit: crate::BackgroundFit::Contain,
                    blur: 0.0,
                    limits: Default::default(),
                },
            )
            .unwrap();
            assert_eq!((frame.width, frame.height), (width, height));
            let mut row = frame.pixels[..width as usize * 4].chunks_exact(4);
            for (pixel, expected) in [
                (row.next().unwrap(), [0, 0, 255]),
                (row.next_back().unwrap(), [255, 0, 0]),
            ] {
                assert_eq!(pixel[3], 255);
                assert!(
                    pixel[..3]
                        .iter()
                        .zip(expected)
                        .all(|(&a, b)| a.abs_diff(b) <= 3),
                    "unexpected {width}px poster color: {pixel:?}"
                );
            }
        }
    }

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
