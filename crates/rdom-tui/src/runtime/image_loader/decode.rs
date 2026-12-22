//! Encoded bytes to pixels. The format is read off the bytes, never the
//! file's name; an animation's first frame is the picture; a photo is
//! turned as its Exif orientation says (CSS Images 3 §6.2
//! `image-orientation: from-image`, the initial value). Color profiles
//! are not applied.

use super::ImageLoadError;
use crate::runtime::builtins::image::ImageData;

/// The most pixels a picture may have, which is 256 MiB of them as RGBA.
#[cfg(feature = "image-decoding")]
const MAX_PIXELS: u64 = 64 << 20;

/// The most bytes a decoder may return them in: a picture of 16 bits a
/// channel may have half as many. Never more than two such buffers are
/// alive, so a picture takes 512 MiB at most while it loads, besides what
/// its decoder works in.
#[cfg(feature = "image-decoding")]
const MAX_DECODED_BYTES: u64 = 4 * MAX_PIXELS;

#[cfg(feature = "image-decoding")]
pub(super) fn check_size(width: u32, height: u32) -> Result<(), ImageLoadError> {
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ImageLoadError::TooManyPixels { width, height });
    }
    Ok(())
}

#[cfg(not(feature = "image-decoding"))]
pub(super) fn decode(_bytes: &[u8]) -> Result<ImageData, ImageLoadError> {
    Err(ImageLoadError::NoDecoder)
}

#[cfg(feature = "image-decoding")]
pub(super) fn decode(bytes: &[u8]) -> Result<ImageData, ImageLoadError> {
    use image::metadata::Orientation;
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

    let format = match image::guess_format(bytes) {
        // By name: another crate of the build may turn on more formats.
        Ok(f @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)) => f,
        _ => return Err(ImageLoadError::UnknownFormat),
    };
    if format == ImageFormat::WebP {
        super::webp::check(bytes)?;
    }
    let failed = |e: image::ImageError| ImageLoadError::Decode(e.to_string());
    let mut decoder = ImageReader::with_format(std::io::Cursor::new(bytes), format)
        .into_decoder()
        .map_err(failed)?;
    // The header's word, before a byte is allocated for the pixels.
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err(ImageLoadError::TooManyPixels { width, height });
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = DynamicImage::from_decoder(decoder).map_err(failed)?;
    // RGBA first: turning it copies it.
    let mut picture = DynamicImage::ImageRgba8(picture.into_rgba8());
    picture.apply_orientation(orientation);
    let picture = picture.into_rgba8();
    let (width, height) = picture.dimensions();
    ImageData::new(width, height, picture.into_raw())
        .map_err(|e| ImageLoadError::Decode(e.to_string()))
}
