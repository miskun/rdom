//! What a WebP claims, checked before its decoder believes it: `image-webp`
//! allocates a metadata chunk, and a frame's planes, by the size written
//! in the file, before it finds out whether the bytes are there or the
//! frame fits the canvas. An allocation the system refuses ends the
//! process, which no `catch_unwind` stops.

use super::ImageLoadError;
use super::decode::check_size;

/// The chunks the decoder reads by their size. It skips the others, so one
/// of those that runs past the end (bytes after the picture) only ends it.
const READ: [&[u8]; 8] = [
    b"ANIM", b"ANMF", b"ALPH", b"VP8 ", b"VP8L", b"EXIF", b"ICCP", b"XMP ",
];

/// Refuse a WebP with a chunk longer than the file, or a frame of more
/// pixels than rdom decodes.
pub(super) fn check(bytes: &[u8]) -> Result<(), ImageLoadError> {
    // `RIFF`, a size, `WEBP`.
    check_chunks(bytes.get(12..).unwrap_or_default(), true)
}

fn check_chunks(mut rest: &[u8], frames: bool) -> Result<(), ImageLoadError> {
    while let Some((header, body)) = rest.split_at_checked(8) {
        let name = &header[..4];
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let Some(chunk) = body.get(..size) else {
            if READ.contains(&name) {
                return Err(ImageLoadError::Decode("a chunk runs past its end".into()));
            }
            return Ok(());
        };
        match name {
            // A frame tag, a start code, and two 14-bit sides.
            b"VP8 " => {
                if let [_, _, _, _, _, _, w0, w1, h0, h1, ..] = *chunk {
                    let side = |lo, hi| u32::from(u16::from_le_bytes([lo, hi]) & 0x3FFF);
                    check_size(side(w0, w1), side(h0, h1))?;
                }
            }
            // A signature byte, then two 14-bit sides, each less one.
            b"VP8L" => {
                if let [_, a, b, c, d, ..] = *chunk {
                    let bits = u32::from_le_bytes([a, b, c, d]);
                    check_size((bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1)?;
                }
            }
            // An animation's frame: its place and duration, then chunks.
            b"ANMF" if frames => check_chunks(chunk.get(16..).unwrap_or_default(), false)?,
            _ => {}
        }
        // Chunks start at even offsets.
        rest = body.get(size + size % 2..).unwrap_or_default();
    }
    Ok(())
}
