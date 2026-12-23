//! [`ImageData`]: pixels, and how a picture that came from a file goes
//! without most of them (`IMG-MEMORY-1`).
//!
//! A photo is a few megabytes as a file and fifty as pixels, of which the
//! screen shows few. So a large loaded picture keeps its file's bytes and a
//! small copy, from which half blocks are averaged; the pixels are there
//! while they are being drawn or show at a good part of their size
//! (`App::release_pictures`), and are decoded again when next needed. What
//! is drawn is always drawn from all of them.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};

/// The longest side of a small copy: four pixels a half block across 256
/// columns.
const SMALL_SIDE: u32 = 1024;

/// Decoded pixels: 8-bit sRGB with straight alpha, `[r, g, b, a]` each,
/// rows from the top (HTML's `ImageData`). Cheap to clone: the pixels are
/// shared.
///
/// Closed (DESIGN): private fields, so the length always matches the size.
#[derive(Clone)]
pub struct ImageData {
    width: u32,
    height: u32,
    pixels: Arc<Pixels>,
}

enum Pixels {
    /// The app's, or as good as none to be saved.
    Whole(Arc<[u8]>),
    Loaded(Loaded),
}

/// A file decoded, and to be decoded again.
struct Loaded {
    file: Box<[u8]>,
    decode: fn(&[u8]) -> Option<Arc<[u8]>>,
    small: Small,
    /// All the pixels, while they are of use.
    now: Mutex<Option<Arc<[u8]>>>,
    /// Asked for by the app, to which they are lent.
    lent: OnceLock<Arc<[u8]>>,
}

struct Small {
    size: (u32, u32),
    rgba: Box<[u8]>,
}

/// Pixels to draw from.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: &'a [u8],
}

/// Why [`ImageData::new`] refused its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageDataError {
    /// The width or the height is zero.
    Empty,
    /// The data is not `width * height * 4` bytes.
    Length {
        /// What the size asks for (`None`: more than a `usize` holds).
        expected: Option<usize>,
        /// What was given.
        actual: usize,
    },
}

impl fmt::Display for ImageDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageDataError::Empty => f.write_str("an image needs a width and a height"),
            ImageDataError::Length {
                expected: Some(n),
                actual,
            } => write!(f, "RGBA data is {actual} bytes, its size needs {n}"),
            ImageDataError::Length { actual, .. } => {
                write!(f, "RGBA data is {actual} bytes, its size overflows")
            }
        }
    }
}

impl std::error::Error for ImageDataError {}

impl ImageData {
    /// An image of `width` × `height` pixels from its RGBA bytes.
    pub fn new(
        width: u32,
        height: u32,
        rgba: impl Into<Arc<[u8]>>,
    ) -> Result<Self, ImageDataError> {
        let rgba = rgba.into();
        if width == 0 || height == 0 {
            return Err(ImageDataError::Empty);
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if expected != Some(rgba.len()) {
            return Err(ImageDataError::Length {
                expected,
                actual: rgba.len(),
            });
        }
        Ok(ImageData {
            width,
            height,
            pixels: Arc::new(Pixels::Whole(rgba)),
        })
    }

    /// This picture, which `decode` makes of `file`: from now on it can go
    /// without its pixels, if that saves half of them.
    pub(crate) fn loaded_from(self, file: Vec<u8>, decode: fn(&[u8]) -> Option<Arc<[u8]>>) -> Self {
        let Pixels::Whole(rgba) = &*self.pixels else {
            return self;
        };
        let scale = f64::from(SMALL_SIDE) / f64::from(self.width.max(self.height));
        let side = |n: u32| (f64::from(n) * scale).round().max(1.0) as u32;
        let size = (side(self.width), side(self.height));
        let copy = size.0 as usize * size.1 as usize * 4;
        if scale >= 1.0 || copy + file.len() > rgba.len() / 2 {
            return self;
        }
        let all = Source {
            width: self.width,
            height: self.height,
            rgba,
        };
        let small = crate::render::pixels::reduced(all, size);
        let loaded = Loaded {
            file: file.into_boxed_slice(),
            decode,
            small: Small {
                size,
                rgba: small.into_boxed_slice(),
            },
            now: Mutex::new(Some(rgba.clone())),
            lent: OnceLock::new(),
        };
        ImageData {
            pixels: Arc::new(Pixels::Loaded(loaded)),
            ..self
        }
    }

    /// The width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The size in cells, not rounded: eight pixels a column, sixteen a
    /// row.
    pub(crate) fn natural_cells(&self) -> (f64, f64) {
        (f64::from(self.width) / 8.0, f64::from(self.height) / 16.0)
    }

    /// The pixels, `[r, g, b, a]` each, rows from the top.
    ///
    /// Of a large picture an `<img src>` loaded, rdom keeps the file and
    /// not every pixel: the first call may decode it again, and from then
    /// on it keeps them.
    pub fn rgba(&self) -> &[u8] {
        match &*self.pixels {
            Pixels::Whole(rgba) => rgba,
            Pixels::Loaded(loaded) => loaded.lent.get_or_init(|| loaded.all()),
        }
    }

    /// The pixels, decoded again if need be, until they are
    /// [released](Self::release).
    pub(crate) fn all(&self) -> Arc<[u8]> {
        match &*self.pixels {
            Pixels::Whole(rgba) => rgba.clone(),
            Pixels::Loaded(loaded) => loaded.all(),
        }
    }

    /// Whether [`Self::all`] takes no time.
    pub(crate) fn is_ready(&self) -> bool {
        match &*self.pixels {
            Pixels::Whole(_) => true,
            Pixels::Loaded(loaded) => loaded.lent.get().is_some() || loaded.holds(),
        }
    }

    /// Whether [`Self::release`] has any to let go.
    pub(crate) fn holds_pixels(&self) -> bool {
        matches!(&*self.pixels, Pixels::Loaded(l) if l.holds())
    }

    /// Whether this can go without its pixels.
    pub(crate) fn is_loaded(&self) -> bool {
        matches!(&*self.pixels, Pixels::Loaded(_))
    }

    /// Go without the pixels until they are asked for. Those being decoded
    /// on another thread stay: something is about to draw them.
    pub(crate) fn release(&self) {
        if let Pixels::Loaded(loaded) = &*self.pixels
            && let Some(mut now) = loaded.try_now()
        {
            *now = None;
        }
    }

    /// The small copy, if it has at least `least` pixels across and down.
    pub(crate) fn small(&self, least: (f64, f64)) -> Option<Source<'_>> {
        let Pixels::Loaded(Loaded { small, .. }) = &*self.pixels else {
            return None;
        };
        let (width, height) = small.size;
        let enough = f64::from(width) >= least.0 && f64::from(height) >= least.1;
        enough.then_some(Source {
            width,
            height,
            rgba: &small.rgba,
        })
    }

    /// Whether `other` shares these pixels.
    pub(crate) fn is(&self, other: &ImageData) -> bool {
        Arc::ptr_eq(&self.pixels, &other.pixels)
    }

    /// What tells whether anything still shows this picture.
    pub(crate) fn watch(&self) -> WeakImage {
        WeakImage {
            size: (self.width, self.height),
            pixels: Arc::downgrade(&self.pixels),
        }
    }

    /// How many bytes it holds now.
    #[cfg(test)]
    pub(crate) fn bytes_held(&self) -> usize {
        match &*self.pixels {
            Pixels::Whole(rgba) => rgba.len(),
            Pixels::Loaded(l) => {
                let now = l.now().as_ref().or(l.lent.get()).map_or(0, |p| p.len());
                l.file.len() + l.small.rgba.len() + now
            }
        }
    }
}

/// An [`ImageData`] that is not kept alive.
pub(crate) struct WeakImage {
    size: (u32, u32),
    pixels: std::sync::Weak<Pixels>,
}

impl WeakImage {
    pub(crate) fn get(&self) -> Option<ImageData> {
        Some(ImageData {
            width: self.size.0,
            height: self.size.1,
            pixels: self.pixels.upgrade()?,
        })
    }
}

impl Loaded {
    fn now(&self) -> MutexGuard<'_, Option<Arc<[u8]>>> {
        // Whole after any panic: each change is one write.
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// [`Self::now`] unless a thread is decoding: the app does not wait for
    /// that to ask about the pixels.
    fn try_now(&self) -> Option<MutexGuard<'_, Option<Arc<[u8]>>>> {
        match self.now.try_lock() {
            Ok(now) => Some(now),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    fn holds(&self) -> bool {
        self.try_now().is_some_and(|now| now.is_some())
    }

    fn all(&self) -> Arc<[u8]> {
        if let Some(lent) = self.lent.get() {
            return lent.clone();
        }
        // Held while it decodes: two threads that want it decode it once.
        let mut now = self.now();
        let decode = || {
            #[cfg(test)]
            DECODED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            (self.decode)(&self.file).expect("these bytes decoded before")
        };
        now.get_or_insert_with(decode).clone()
    }
}

/// How often a picture was decoded again.
#[cfg(test)]
pub(crate) static DECODED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl PartialEq for ImageData {
    fn eq(&self, other: &Self) -> bool {
        let same_file = match (&*self.pixels, &*other.pixels) {
            (Pixels::Loaded(a), Pixels::Loaded(b)) => a.file == b.file,
            _ => false,
        };
        (self.width, self.height) == (other.width, other.height)
            && (self.is(other) || same_file || self.all() == other.all())
    }
}

impl Eq for ImageData {}

impl fmt::Debug for ImageData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImageData({}×{})", self.width, self.height)
    }
}
