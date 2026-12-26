use anyhow::Result;
use image::{DynamicImage, RgbaImage};
use std::io::Read;

pub(crate) fn thumbnail(
    input: impl Read,
    source: (u32, u32),
    target: (u32, u32),
) -> Result<Option<RgbaImage>> {
    let mut decoder = jpeg_decoder::Decoder::new(input);
    if let Some(limit) = image::Limits::default().max_alloc {
        decoder.set_max_decoding_buffer_size(limit.try_into().unwrap_or(usize::MAX));
    }
    decoder.read_info()?;
    let info = decoder
        .info()
        .ok_or_else(|| anyhow::anyhow!("missing JPEG metadata"))?;
    anyhow::ensure!(
        (u32::from(info.width), u32::from(info.height)) == source,
        "JPEG dimensions changed"
    );
    if !matches!(
        info.pixel_format,
        jpeg_decoder::PixelFormat::L8 | jpeg_decoder::PixelFormat::RGB24
    ) || info.coding_process == jpeg_decoder::CodingProcess::Lossless
    {
        return Ok(None);
    }
    let (width, height) = decoder.scale(
        target.0.min(u16::MAX as u32) as u16,
        target.1.min(u16::MAX as u32) as u16,
    )?;
    let pixels = decoder.decode()?;
    let image = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(width as u32, height as u32, pixels)
                .ok_or_else(|| anyhow::anyhow!("invalid RGB JPEG buffer"))?,
        ),
        _ => DynamicImage::ImageLuma8(
            image::GrayImage::from_raw(width as u32, height as u32, pixels)
                .ok_or_else(|| anyhow::anyhow!("invalid grayscale JPEG buffer"))?,
        ),
    };
    Ok(Some(
        image
            .resize_exact(target.0, target.1, image::imageops::FilterType::Triangle)
            .into_rgba8(),
    ))
}
