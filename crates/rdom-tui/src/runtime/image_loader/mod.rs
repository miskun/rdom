//! Loading the picture an `<img src>` names (IMAGES, `specs/IMAGES.md`).
//!
//! [`fetch`] does all of it, on a thread of [`worker::Workers`]: it reads
//! the source — a file, a `data:` URL, or whatever the app's
//! [`ImageLoader`] makes of any other scheme — and decodes it. It touches
//! no DOM; `runtime::builtins::image::load` says which elements want what
//! and hands the result over.
//!
//! ## What bounds it
//!
//! A `src` may come from data the app does not control, so nothing it
//! names may hang the app or take its memory: only regular files are
//! opened (a FIFO would block, a device never ends), at most
//! [`MAX_FILE_BYTES`] are read, a picture's size is checked against
//! `decode::MAX_PIXELS` before its pixels are allocated, and a panic — a
//! decoder's or the app's loader's — is an error of that picture.

mod decode;
mod source;
#[cfg(test)]
mod tests;
#[cfg(feature = "image-decoding")]
mod webp;
pub(crate) mod worker;

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use crate::runtime::builtins::image::ImageData;
use source::Source;

/// The most bytes read of a file, and decoded from a `data:` URL.
pub(crate) const MAX_FILE_BYTES: u64 = 64 << 20;

/// Where the app gets the pictures rdom does not load itself: an
/// `<img src>` with any scheme but `file:` and `data:` — `https:`, or one
/// of the app's own ([`App::with_image_loader`]).
///
/// [`load`](Self::load) runs on a background thread and may block; at most
/// four sources load at a time, files included, so one that waits on a
/// network needs a timeout. A panic in it is an error of its picture; one
/// on a thread it starts itself is not caught. A closure is a loader.
///
/// [`App::with_image_loader`]: crate::App::with_image_loader
pub trait ImageLoader: Send + Sync {
    /// The picture `src` names, as written in the attribute, white space
    /// around it removed. An `Err` says why, for
    /// [`ImageLoadError::Loader`].
    fn load(&self, src: &str) -> Result<LoadedImage, String>;
}

impl<F> ImageLoader for F
where
    F: Fn(&str) -> Result<LoadedImage, String> + Send + Sync,
{
    fn load(&self, src: &str) -> Result<LoadedImage, String> {
        self(src)
    }
}

/// What an [`ImageLoader`] returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadedImage {
    /// A PNG, JPEG, WebP or GIF file's bytes, for rdom to decode.
    Encoded(Vec<u8>),
    /// Pixels the app decoded itself.
    Pixels(ImageData),
}

impl From<Vec<u8>> for LoadedImage {
    fn from(bytes: Vec<u8>) -> Self {
        LoadedImage::Encoded(bytes)
    }
}

impl From<ImageData> for LoadedImage {
    fn from(data: ImageData) -> Self {
        LoadedImage::Pixels(data)
    }
}

/// Why an `<img src>` shows its `alt` text
/// ([`image::status`](crate::runtime::builtins::image::status)).
///
/// Its `Display` text holds no control characters, whatever the source
/// was named.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageLoadError {
    /// `src` is empty.
    EmptySource,
    /// A `data:` or `file:` URL that is not well-formed, and why.
    BadUrl(String),
    /// A scheme rdom does not load, with no [`ImageLoader`] to ask.
    NoLoader {
        /// The scheme, in lower case.
        scheme: String,
    },
    /// The path names no regular file: a directory, a pipe, a device, or a
    /// path on another machine (Windows `\\server\share`).
    NotAFile,
    /// The file could not be read, and why.
    Read(String),
    /// The source is larger than rdom reads.
    TooManyBytes {
        /// The most it reads.
        limit: u64,
    },
    /// The picture is larger than rdom decodes.
    TooManyPixels {
        /// Its width in pixels.
        width: u32,
        /// Its height in pixels.
        height: u32,
    },
    /// The bytes are not a PNG, JPEG, WebP or GIF.
    UnknownFormat,
    /// The bytes are of a known format but do not decode, and why.
    Decode(String),
    /// The system gave no thread to load it on, and why.
    NoThread(String),
    /// rdom was built without its `image-decoding` feature.
    NoDecoder,
    /// The app's [`ImageLoader`] failed, and why.
    Loader(String),
}

impl fmt::Display for ImageLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // What a file or a server put in a message must not reach a
        // terminal as an escape sequence.
        let clean = |s: &str| -> String {
            s.chars()
                .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
                .collect()
        };
        match self {
            ImageLoadError::EmptySource => f.write_str("src is empty"),
            ImageLoadError::BadUrl(why) => write!(f, "src is not a valid URL: {}", clean(why)),
            ImageLoadError::NoLoader { scheme } => {
                write!(f, "no image loader is set for {}: URLs", clean(scheme))
            }
            ImageLoadError::NotAFile => f.write_str("not a regular file on this machine"),
            ImageLoadError::Read(why) => write!(f, "cannot read the file: {}", clean(why)),
            ImageLoadError::TooManyBytes { limit } => {
                write!(f, "larger than {} MiB", limit >> 20)
            }
            ImageLoadError::TooManyPixels { width, height } => {
                write!(f, "{width}×{height} pixels are more than rdom decodes")
            }
            ImageLoadError::NoThread(why) => write!(f, "no thread to load it on: {}", clean(why)),
            ImageLoadError::UnknownFormat => f.write_str("not a PNG, JPEG, WebP or GIF"),
            ImageLoadError::Decode(why) => write!(f, "cannot decode the picture: {}", clean(why)),
            ImageLoadError::NoDecoder => f.write_str("built without the image-decoding feature"),
            ImageLoadError::Loader(why) => write!(f, "the image loader failed: {}", clean(why)),
        }
    }
}

impl std::error::Error for ImageLoadError {}

/// What the app set for its `<img src>`s.
#[derive(Clone, Default)]
pub(crate) struct ImageSources {
    /// Where relative paths start; the working directory without it.
    pub(crate) base: Option<PathBuf>,
    pub(crate) loader: Option<Arc<dyn ImageLoader>>,
}

/// Read and decode the picture `src` names. Blocks; never panics.
pub(crate) fn fetch(src: &str, from: &ImageSources) -> Result<ImageData, ImageLoadError> {
    let bytes = match source::parse(src)? {
        Source::Path(path) => source::read_file(from.base.as_deref(), &path)?,
        Source::Data(url) => source::read_data(url)?,
        Source::Other { scheme } => {
            let Some(loader) = &from.loader else {
                return Err(ImageLoadError::NoLoader { scheme });
            };
            let loaded = contained(|| loader.load(src.trim_ascii()))
                .map_err(ImageLoadError::Loader)?
                .map_err(ImageLoadError::Loader)?;
            match loaded {
                LoadedImage::Encoded(bytes) => bytes,
                LoadedImage::Pixels(data) => return Ok(data),
            }
        }
    };
    let data = contained(|| decode::decode(&bytes)).map_err(ImageLoadError::Decode)??;
    let again: fn(&[u8]) -> _ = |file| Some(decode::decode(file).ok()?.all());
    Ok(data.loaded_from(bytes, again))
}

/// `f`, with a panic in it as an `Err` of its message. The app's panic
/// hook keeps quiet about it: the app goes on, in its terminal.
pub(crate) fn contained<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    let _quiet = crate::runtime::app::panic_hook::Contained::enter();
    catch_unwind(AssertUnwindSafe(f)).map_err(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        format!("it panicked: {message}")
    })
}
