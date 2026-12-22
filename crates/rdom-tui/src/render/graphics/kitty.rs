//! The kitty graphics protocol's escape sequences. Every one is quiet
//! (`q=2`): a reply would arrive as input.

use super::marks::MARKS;

/// The most base64 bytes in one escape sequence.
const CHUNK: usize = 4096;

/// Send `rgba`, `width` × `height` pixels, as the image `id`, to be shown
/// in placeholders `columns` × `rows` cells large.
pub(super) fn send(
    id: u32,
    (width, height): (u32, u32),
    rgba: &[u8],
    (columns, rows): (u16, u16),
) -> Vec<u8> {
    let data = base64(rgba);
    let mut out = Vec::with_capacity(data.len() + data.len() / CHUNK * 16 + 128);
    let mut chunks = data.chunks(CHUNK).peekable();
    let mut keys = format!("a=t,f=32,s={width},v={height},i={id},");
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        out.extend_from_slice(format!("\x1b_G{keys}q=2,m={more};").as_bytes());
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\x1b\\");
        keys.clear();
    }
    let place = format!("\x1b_Ga=p,U=1,i={id},c={columns},r={rows},q=2\x1b\\");
    out.extend_from_slice(place.as_bytes());
    out
}

/// Free the image `id`, its placements with it.
pub(super) fn free(id: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\")
}

/// The text of the cell at `row`, `column` of an image: numbered in full,
/// since the cell to its left may show another. A side past the marks has
/// no surface (`Surface::new`).
pub(super) fn placeholder(row: u16, column: u16) -> String {
    let mark = |n: u16| MARKS[usize::from(n)];
    ['\u{10EEEE}', mark(row), mark(column)].iter().collect()
}

/// RFC 4648 §4.
fn base64(bytes: &[u8]) -> Vec<u8> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let at = |i: usize| u32::from(group.get(i).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            out.push(match i <= group.len() {
                true => ALPHABET[(bits >> (18 - 6 * i) & 63) as usize],
                false => b'=',
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648 §10's vectors.
    #[test]
    fn base64_is_the_standard_one() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded.as_bytes());
        }
        assert_eq!(base64(&[0xFB, 0xFF, 0xFE]), b"+//+");
    }

    /// Chunks of 4096 bytes, the keys in the first alone.
    #[test]
    fn a_large_image_is_sent_in_chunks() {
        let out = send(7, (40, 40), &[1; 6400], (5, 3));
        let text = String::from_utf8(out).unwrap();
        let parts: Vec<&str> = text.split_terminator("\x1b\\").collect();
        assert_eq!(parts.len(), 4, "8536 bytes in three chunks, one placement");
        assert!(parts[0].starts_with("\x1b_Ga=t,f=32,s=40,v=40,i=7,q=2,m=1;"));
        assert!(parts[1].starts_with("\x1b_Gq=2,m=1;"));
        assert!(parts[2].starts_with("\x1b_Gq=2,m=0;"));
        assert_eq!(parts[3], "\x1b_Ga=p,U=1,i=7,c=5,r=3,q=2");
    }
}
