//! The kitty graphics protocol's escape sequences. Every one is quiet
//! (`q=2`), as a reply may come after the app has gone, into the shell; only
//! [`offer`] asks for one.

use std::path::Path;

use super::marks::MARKS;

/// The most base64 bytes in one escape sequence.
const CHUNK: usize = 4096;

/// The pixels of an image to send.
pub(super) struct Pixels {
    pub(super) size: (u32, u32),
    /// Red, green, blue and, unless every pixel is opaque, alpha.
    pub(super) bytes: Vec<u8>,
    alpha: bool,
}

impl Pixels {
    pub(super) fn new(size: (u32, u32), rgba: Vec<u8>) -> Self {
        let alpha = rgba.chunks_exact(4).any(|p| p[3] != u8::MAX);
        let bytes = match alpha {
            true => rgba,
            false => {
                let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
                for p in rgba.chunks_exact(4) {
                    rgb.extend_from_slice(&p[..3]);
                }
                rgb
            }
        };
        Pixels { size, bytes, alpha }
    }

    /// The keys that say what they are.
    fn keys(&self) -> String {
        let format = if self.alpha { 32 } else { 24 };
        format!("f={format},s={},v={}", self.size.0, self.size.1)
    }
}

/// Send `pixels` as the image `id`, to be shown in placeholders `cells`
/// (columns, rows) large.
pub(super) fn send(id: u32, pixels: &Pixels, cells: (u16, u16)) -> Vec<u8> {
    let deflated = deflate(&pixels.bytes);
    let (bytes, how) = match deflated.len() < pixels.bytes.len() {
        true => (&deflated, ",o=z"),
        false => (&pixels.bytes, ""),
    };
    let data = base64(bytes);
    let mut out = Vec::with_capacity(data.len() + data.len() / CHUNK * 16 + 128);
    let mut chunks = data.chunks(CHUNK).peekable();
    let mut keys = format!("a=t,{}{how},i={id},", pixels.keys());
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        out.extend_from_slice(format!("\x1b_G{keys}q=2,m={more};").as_bytes());
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\x1b\\");
        keys.clear();
    }
    out.extend_from_slice(place(id, cells).as_bytes());
    out
}

/// [`send`], the pixels being in the file at `path`, which the terminal
/// deletes.
pub(super) fn send_file(id: u32, pixels: &Pixels, path: &Path, cells: (u16, u16)) -> Vec<u8> {
    let mut out = format!("\x1b_Ga=t,t=t,{},i={id},q=2;", pixels.keys()).into_bytes();
    out.extend_from_slice(&base64(path.as_os_str().as_encoded_bytes()));
    out.extend_from_slice(b"\x1b\\");
    out.extend_from_slice(place(id, cells).as_bytes());
    out
}

/// Ask, as `id`, whether the terminal can read the file at `path`, which
/// holds one opaque pixel. The one command with a reply.
pub(super) fn offer(id: u32, path: &Path) -> Vec<u8> {
    let mut out = format!("\x1b_Ga=q,t=t,f=24,s=1,v=1,i={id};").into_bytes();
    out.extend_from_slice(&base64(path.as_os_str().as_encoded_bytes()));
    out.extend_from_slice(b"\x1b\\");
    out
}

/// Where to stop writing `bytes`, escape sequences, after `least` more than
/// `from`: at the end of one.
pub(super) fn cut(bytes: &[u8], from: usize, least: usize) -> usize {
    let from = bytes.len().min(from + least);
    let end = bytes[from..].windows(2).position(|w| w == b"\x1b\\");
    end.map_or(bytes.len(), |i| from + i + 2)
}

fn place(id: u32, (columns, rows): (u16, u16)) -> String {
    format!("\x1b_Ga=p,U=1,i={id},c={columns},r={rows},q=2\x1b\\")
}

/// Free the image `id`, its placements with it.
pub(super) fn free(id: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\")
}

/// The text of the cell at `row`, `column` of an image: numbered in full,
/// since the cell to its left may show another. A tile has fewer cells a
/// side than there are marks.
pub(super) fn placeholder(row: u16, column: u16) -> String {
    let mark = |n: u16| MARKS[usize::from(n)];
    ['\u{10EEEE}', mark(row), mark(column)].iter().collect()
}

/// `bytes` as zlib (RFC 1950), which every terminal that draws placeholders
/// reads. The fastest level: the next ones take three times as long for a
/// twentieth less of a photo.
fn deflate(bytes: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(bytes, 1)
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

    /// Alpha is sent only where it says something.
    #[test]
    fn an_opaque_image_is_sent_without_alpha() {
        let opaque = Pixels::new((2, 1), vec![1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(opaque.bytes, [1, 2, 3, 4, 5, 6]);
        assert_eq!(opaque.keys(), "f=24,s=2,v=1");
        let clear = Pixels::new((2, 1), vec![1, 2, 3, 255, 4, 5, 6, 254]);
        assert_eq!(clear.bytes.len(), 8);
        assert_eq!(clear.keys(), "f=32,s=2,v=1");
    }

    /// Bytes that do not repeat: they do not compress.
    fn noise(n: usize) -> Vec<u8> {
        let next = |x: &u32| Some(x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
        let all = std::iter::successors(Some(7), next);
        all.map(|x| (x >> 24) as u8).take(n).collect()
    }

    /// Chunks of 4096 bytes, the keys in the first alone.
    #[test]
    fn a_large_image_is_sent_in_chunks() {
        let out = send(7, &Pixels::new((40, 40), noise(6400)), (5, 3));
        let text = String::from_utf8(out).unwrap();
        let parts: Vec<&str> = text.split_terminator("\x1b\\").collect();
        assert_eq!(parts.len(), 4, "8536 bytes in three chunks, one placement");
        assert!(parts[0].starts_with("\x1b_Ga=t,f=32,s=40,v=40,i=7,q=2,m=1;"));
        assert!(parts[1].starts_with("\x1b_Gq=2,m=1;"));
        assert!(parts[2].starts_with("\x1b_Gq=2,m=0;"));
        assert_eq!(parts[3], "\x1b_Ga=p,U=1,i=7,c=5,r=3,q=2");
    }

    /// Compressed where that is shorter, which it was not above.
    #[test]
    fn an_image_is_compressed() {
        let pixels = Pixels::new((40, 40), [1, 2, 3, 4].repeat(1600));
        let text = String::from_utf8(send(7, &pixels, (5, 3))).unwrap();
        let data = text.strip_prefix("\x1b_Ga=t,f=32,s=40,v=40,o=z,i=7,q=2,m=0;");
        let data = data.unwrap().split_once('\x1b').unwrap().0;
        assert_eq!(data.as_bytes(), base64(&deflate(&pixels.bytes)));
        let back = miniz_oxide::inflate::decompress_to_vec_zlib(&deflate(&pixels.bytes));
        assert_eq!(back.unwrap(), pixels.bytes);
    }
}
