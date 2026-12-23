//! Images as real pixels (IMAGES, `specs/IMAGES.md`): the kitty graphics
//! protocol's *Unicode placeholders*. An image is sent once, then every
//! cell showing a part of it prints U+10EEEE with marks for its row and
//! column and the image's id as its foreground — so the cells clip,
//! scroll and stack as text does.
//!
//! - The paint pass writes half blocks, the same on every terminal, and
//!   notes on each cell which part of which [`Surface`] it shows
//!   ([`CellImage`]).
//! - `opacity` and `filter` are drawn on the pixels (`effects`): the cell
//!   then shows a surface derived from its own.
//! - A cell is a placeholder only while it still looks as the image left
//!   it (`Cell::image`): whatever else writes, tints or blends it gets the
//!   half block, and takes the image off it (`Cell::drop_image`) where the
//!   half block's two colors may not tell.
//! - `Terminal` sends a surface before the first frame that shows it and
//!   frees it after the first that does not (`uploads`); leaving TUI mode
//!   frees what is left, on a panic too ([`restore_bytes`]).
//!
//! - A box larger than one image can be is several (`tiles`).
//! - A terminal that can read this machine's files is handed the pixels in
//!   one (`files`), any other in the escape sequences themselves.
//! - Under `App::run` tiles are made on threads (`makers`) and written
//!   between frames; `background` says what shows meanwhile.
//!
//! `kitty` has the escape sequences, `support` the terminals.

mod background;
mod cells;
mod effects;
pub(crate) mod files;
mod kitty;
mod makers;
mod marks;
mod support;
mod tiles;
mod uploads;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::runtime::builtins::image::ImageData;
use crate::style::Color;

pub use cells::ImageCell;
#[cfg_attr(not(unix), allow(unused_imports))]
pub(crate) use makers::Wake;
pub use support::ImageSupport;
pub(crate) use tiles::Part;
pub(crate) use uploads::{Uploads, restore_bytes};

/// The most pixels a `<canvas>` is drawn in, more than any screen has: a
/// larger one is drawn at a lower resolution.
const MAX_BOX_PIXELS: f64 = 32_000_000.0;

/// The pixels a box of `size` cells, `cell` pixels each, is drawn in: the
/// terminal's own, or fewer in the same shape past [`MAX_BOX_PIXELS`].
pub(crate) fn box_pixels(size: (u16, u16), cell: (u16, u16)) -> (u32, u32) {
    let w = f64::from(size.0) * f64::from(cell.0);
    let h = f64::from(size.1) * f64::from(cell.1);
    let scale = (MAX_BOX_PIXELS / (w * h)).sqrt().min(1.0);
    // A side is at least one pixel, which leaves the other fewer.
    let side = |v: f64, other: f64| {
        let most = MAX_BOX_PIXELS / (other * scale).max(1.0);
        (v * scale).min(most).max(1.0) as u32
    };
    (side(w, h), side(h, w))
}

/// Pixels fitted to a box of cells: what a terminal is sent, as one image
/// or several (`tiles`).
#[derive(Debug)]
pub(crate) struct Surface {
    /// Which surface this is.
    id: u32,
    /// The element it is a picture of, whatever its edits: surfaces of one
    /// line follow each other.
    line: u64,
    tiles: Arc<Mutex<tiles::TileIds>>,
    pub(crate) data: ImageData,
    /// Where the pixels lie in the box, in cells: x, y, width, height.
    pub(crate) object: [f64; 4],
    /// The box, columns and rows.
    pub(crate) size: (u16, u16),
    /// What effects do to the box's pixels, in order.
    edits: Vec<effects::Edit>,
    /// Its smaller tiles' pixels before the edits, of a picture that goes
    /// without its own.
    drawn: Arc<Mutex<tiles::Drawn>>,
    /// The surfaces made from this one by one edit more.
    derived: Mutex<Vec<Arc<Surface>>>,
}

impl PartialEq for Surface {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Surface {}

impl Surface {
    /// Of the element `line`.
    pub(crate) fn new(line: u64, data: ImageData, object: [f64; 4], size: (u16, u16)) -> Arc<Self> {
        Arc::new(Surface::with(line, data, object, size, Vec::new()))
    }

    fn with(
        line: u64,
        data: ImageData,
        object: [f64; 4],
        size: (u16, u16),
        edits: Vec<effects::Edit>,
    ) -> Self {
        Surface {
            id: next_id(),
            line,
            tiles: Arc::default(),
            data,
            object,
            size,
            edits,
            drawn: Arc::default(),
            derived: Mutex::default(),
        }
    }

    /// The same surface, for the background: how many hold *this* one says
    /// whether a frame shows it (`effects`).
    fn apart(&self) -> Arc<Surface> {
        Arc::new(Surface {
            id: self.id,
            line: self.line,
            tiles: self.tiles.clone(),
            data: self.data.clone(),
            object: self.object,
            size: self.size,
            edits: self.edits.clone(),
            drawn: self.drawn.clone(),
            derived: Mutex::default(),
        })
    }

    /// Whether `other`'s pixels lie where this one's do.
    fn same_box(&self, other: &Surface) -> bool {
        self.size == other.size && self.object == other.object
    }

    /// Whether showing it takes all its picture's pixels again and again:
    /// it shows at a good part of their size, on a terminal of `cell`
    /// pixels a cell if that shows them, or half blocks need them.
    pub(crate) fn needs_all(&self, cell: Option<(u16, u16)>) -> bool {
        let [_, _, w, h] = self.object;
        let large = cell.is_some_and(|cell| {
            let shown = w * f64::from(cell.0) * h * f64::from(cell.1);
            shown * 4.0 > f64::from(self.data.width()) * f64::from(self.data.height())
        });
        large || crate::render::pixels::small_for(&self.data, self.object).is_none()
    }

    fn derived(&self) -> MutexGuard<'_, Vec<Arc<Surface>>> {
        // Whole after any panic: each change is one retain or push.
        self.derived.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// An id for a surface or an image, 24 bits and never 0, as it is a
/// placeholder's foreground color: ids are the terminal window's, shared
/// with every program in it, so they start at a place of this process's own.
fn next_id() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let id = std::process::id().wrapping_mul(0x9E37_79B1) >> 8;
    1 + id.wrapping_add(n) % 0x00FF_FFFF
}

/// The part of a surface a cell shows, and how the half block standing for
/// it was painted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CellImage {
    pub(crate) surface: Arc<Surface>,
    pub(crate) column: u16,
    pub(crate) row: u16,
    /// The background beneath the image, which its transparent pixels show.
    pub(crate) beneath: Color,
    /// Whether the element an effect is on painted `beneath` (its layer's
    /// coverage), and not the page behind it.
    pub(crate) beneath_painted: bool,
    /// Whether no pixel of the cell shows `beneath`.
    pub(crate) opaque: bool,
    /// The half block's glyph and colors.
    pub(crate) glyph: &'static str,
    pub(crate) fg: Color,
    pub(crate) bg: Color,
}

impl CellImage {
    /// The placeholder and its foreground color.
    pub(crate) fn placeholder(&self) -> (String, Color) {
        self.surface.placeholder(self.column, self.row)
    }
}
