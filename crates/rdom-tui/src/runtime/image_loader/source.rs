//! What a `src` names, and reading it.
//!
//! A `src` with no scheme is a **path**, taken as it is written — not a
//! URL reference: `100%.png` and `a b.png` name those files. `file:` and
//! `data:` are URLs, percent-encoded as such.

use std::borrow::Cow;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::{ImageLoadError, MAX_FILE_BYTES};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Source<'a> {
    Path(PathBuf),
    /// A `data:` URL past its scheme.
    Data(&'a str),
    /// Any other scheme, in lower case.
    Other {
        scheme: String,
    },
}

pub(super) fn parse(src: &str) -> Result<Source<'_>, ImageLoadError> {
    let src = src.trim_ascii();
    if src.is_empty() {
        return Err(ImageLoadError::EmptySource);
    }
    let Some((scheme, rest)) = split_scheme(src) else {
        return Ok(Source::Path(PathBuf::from(src)));
    };
    match scheme.to_ascii_lowercase() {
        s if s == "data" => Ok(Source::Data(rest)),
        s if s == "file" => file_path(rest).map(Source::Path),
        scheme => Ok(Source::Other { scheme }),
    }
}

/// RFC 3986 §3.1's scheme and what follows its colon. One letter is a
/// Windows drive, not a scheme.
fn split_scheme(src: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = src.split_once(':')?;
    let ok = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
    ok.then_some((scheme, rest))
}

/// The path of a `file:` URL (RFC 8089): on this machine only.
fn file_path(rest: &str) -> Result<PathBuf, ImageLoadError> {
    let bad = |why: &str| ImageLoadError::BadUrl(why.to_string());
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let path = match rest.strip_prefix("//") {
        Some(after) => {
            let slash = after
                .find('/')
                .ok_or_else(|| bad("a file: URL needs a path"))?;
            let (host, path) = after.split_at(slash);
            if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
                return Err(bad("a file: URL names a file on this machine"));
            }
            path
        }
        None if rest.starts_with('/') => rest,
        None => return Err(bad("a file: URL needs an absolute path")),
    };
    os_path(percent_decode(path).into_owned())
}

#[cfg(unix)]
fn os_path(bytes: Vec<u8>) -> Result<PathBuf, ImageLoadError> {
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(not(unix))]
fn os_path(bytes: Vec<u8>) -> Result<PathBuf, ImageLoadError> {
    let path = String::from_utf8(bytes)
        .map_err(|_| ImageLoadError::BadUrl("the path is not UTF-8".into()))?;
    // `/C:/pictures/a.png` is `C:/pictures/a.png`.
    let drive = path.as_bytes().get(2) == Some(&b':');
    Ok(PathBuf::from(if drive { &path[1..] } else { &path }))
}

/// The bytes of the regular file at `path`, from `base` if it is relative:
/// at most [`MAX_FILE_BYTES`].
pub(super) fn read_file(base: Option<&Path>, path: &Path) -> Result<Vec<u8>, ImageLoadError> {
    let failed = |e: std::io::Error| ImageLoadError::Read(e.to_string());
    if !is_local(path) {
        return Err(ImageLoadError::NotAFile);
    }
    let path = &base.map_or_else(|| path.to_path_buf(), |base| base.join(path));
    // Asked before opening, as opening a device can already do something,
    // and again of the open file, as the path may name another by then.
    if !std::fs::metadata(path).map_err(failed)?.is_file() {
        return Err(ImageLoadError::NotAFile);
    }
    let file = open(path).map_err(failed)?;
    if !file.metadata().map_err(failed)?.is_file() {
        return Err(ImageLoadError::NotAFile);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    checked_length(bytes)
}

fn checked_length(bytes: Vec<u8>) -> Result<Vec<u8>, ImageLoadError> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ImageLoadError::TooManyBytes {
            limit: MAX_FILE_BYTES,
        });
    }
    Ok(bytes)
}

/// Open for reading without waiting for a FIFO's writer and without a
/// terminal becoming the process's own, should one be there by now.
#[cfg(unix)]
fn open(path: &Path) -> std::io::Result<File> {
    use rustix::fs::OFlags;
    use std::os::unix::fs::OpenOptionsExt;
    let flags = (OFlags::NONBLOCK | OFlags::NOCTTY).bits();
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags as i32)
        .open(path)
}

#[cfg(not(unix))]
fn open(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

/// Whether a `src`'s path names neither another machine nor a device. On
/// Windows a path alone can: opening `\\server\share\a.png` sends the
/// user's credentials there. The app's own base may be on a share.
#[cfg(windows)]
fn is_local(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let kind = |path: &Path| match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => None,
            Prefix::DeviceNS(_) => Some(true),
            _ => Some(false),
        },
        _ => None,
    };
    // Made absolute, a device's name (`CON`) shows as one (`\\.\CON`).
    let device = std::path::absolute(path).is_ok_and(|p| kind(&p) == Some(true));
    kind(path).is_none() && !device
}

#[cfg(not(windows))]
fn is_local(_path: &Path) -> bool {
    true
}

/// The body of a `data:` URL past its scheme (WHATWG Fetch §6). The media
/// type is not read: the bytes say what they are.
pub(super) fn read_data(url: &str) -> Result<Vec<u8>, ImageLoadError> {
    let bad = |why: &str| ImageLoadError::BadUrl(why.to_string());
    let (kind, body) = url
        .split_once(',')
        .ok_or_else(|| bad("a data: URL needs a comma"))?;
    let body = &body[..body.find('#').unwrap_or(body.len())];
    let body = percent_decode(body);
    let base64 = kind
        .rsplit_once(';')
        .is_some_and(|(_, last)| last.trim_ascii().eq_ignore_ascii_case("base64"));
    let bytes = if base64 {
        base64_decode(&body).ok_or_else(|| bad("its base64 does not decode"))?
    } else {
        body.into_owned()
    };
    checked_length(bytes)
}

/// WHATWG URL §1.3's percent-decode: a `%` with no two hex digits after it
/// stays.
fn percent_decode(s: &str) -> Cow<'_, [u8]> {
    if !s.contains('%') {
        return Cow::Borrowed(s.as_bytes());
    }
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let pair = (bytes[i] == b'%')
            .then(|| Some((hex(*bytes.get(i + 1)?)?, hex(*bytes.get(i + 2)?)?)))
            .flatten();
        match pair {
            Some((high, low)) => {
                out.push(high << 4 | low);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    Cow::Owned(out)
}

/// WHATWG Infra §7's forgiving-base64 decode: white space is skipped and
/// the padding may be missing.
fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut chars: Vec<u8> = input
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if chars.len().is_multiple_of(4) {
        for _ in 0..2 {
            if chars.last() == Some(&b'=') {
                chars.pop();
            }
        }
    }
    if chars.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(chars.len() / 4 * 3 + 2);
    for group in chars.chunks(4) {
        let mut bits = 0u32;
        for &c in group {
            let six = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(six);
        }
        bits <<= 6 * (4 - group.len());
        // Four characters are three bytes, three are two, two are one.
        out.extend_from_slice(&bits.to_be_bytes()[1..group.len()]);
    }
    Some(out)
}
