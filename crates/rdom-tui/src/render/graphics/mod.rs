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
//! `kitty` has the escape sequences, `support` the terminals.

mod cells;
mod effects;
mod kitty;
mod marks;
mod support;
mod uploads;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::runtime::builtins::image::ImageData;
use crate::style::Color;

pub use cells::ImageCell;
pub use support::ImageSupport;
pub(crate) use uploads::{Uploads, restore_bytes};

/// The longest side of an image in cells: what the marks can number.
const MAX_CELLS: u16 = marks::MARKS.len() as u16;

/// The most pixels sent for one surface; a larger box is sent at a lower
/// resolution.
const MAX_PIXELS: f64 = 2_000_000.0;

/// Whether the marks can number a box of `size` cells: a larger one is
/// half blocks on every terminal.
pub(crate) fn numbers(size: (u16, u16)) -> bool {
    size.0 <= MAX_CELLS && size.1 <= MAX_CELLS
}

/// The pixels a box of `size` cells, `cell` pixels each, is drawn in: the
/// terminal's own, or fewer in the same shape past [`MAX_PIXELS`].
pub(crate) fn box_pixels(size: (u16, u16), cell: (u16, u16)) -> (u32, u32) {
    let w = f64::from(size.0) * f64::from(cell.0);
    let h = f64::from(size.1) * f64::from(cell.1);
    let scale = (MAX_PIXELS / (w * h)).sqrt().min(1.0);
    // A side is at least one pixel, which leaves the other fewer.
    let side = |v: f64, other: f64| {
        let most = MAX_PIXELS / (other * scale).max(1.0);
        (v * scale).min(most).max(1.0) as u32
    };
    (side(w, h), side(h, w))
}

/// Pixels fitted to a box of cells: what a terminal is sent as one image.
#[derive(Debug)]
pub(crate) struct Surface {
    /// 24 bits, never 0: a placeholder's foreground color.
    id: u32,
    data: ImageData,
    /// Where the pixels lie in the box, in cells: x, y, width, height.
    pub(crate) object: [f64; 4],
    /// The box, columns and rows.
    pub(crate) size: (u16, u16),
    /// What effects do to the box's pixels, in order.
    edits: Vec<effects::Edit>,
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
    /// `None` for a box the placeholders cannot number.
    pub(crate) fn new(data: ImageData, object: [f64; 4], size: (u16, u16)) -> Option<Arc<Self>> {
        numbers(size).then(|| Arc::new(Surface::with(data, object, size, Vec::new())))
    }

    fn with(
        data: ImageData,
        object: [f64; 4],
        size: (u16, u16),
        edits: Vec<effects::Edit>,
    ) -> Self {
        Surface {
            id: next_id(),
            data,
            object,
            size,
            edits,
            derived: Mutex::default(),
        }
    }

    fn derived(&self) -> MutexGuard<'_, Vec<Arc<Surface>>> {
        // Whole after any panic: each change is one retain or push.
        self.derived.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The box's pixels on a terminal of `cell` pixels a cell: its width,
    /// height and RGBA. As fine as the terminal or the image, whichever is
    /// coarser, and in the box's exact shape, since a terminal fits an
    /// image into its cells by its ratio.
    fn raster(&self, cell: (u16, u16)) -> (u32, u32, Vec<u8>) {
        let (w, h, mut rgba) = self.fitted(cell);
        for edit in &self.edits {
            edit.apply(&mut rgba);
        }
        (w, h, rgba)
    }

    /// [`Self::raster`] before the effects.
    fn fitted(&self, cell: (u16, u16)) -> (u32, u32, Vec<u8>) {
        let drawn = (self.data.width(), self.data.height());
        let whole = [0.0, 0.0, f64::from(self.size.0), f64::from(self.size.1)];
        if self.object == whole && drawn == box_pixels(self.size, cell) {
            // Made for this box, as a canvas is: pixel for pixel.
            return (drawn.0, drawn.1, self.data.rgba().to_vec());
        }
        let (columns, rows) = (f64::from(self.size.0), f64::from(self.size.1));
        let (w, h) = (columns * f64::from(cell.0), rows * f64::from(cell.1));
        let across = f64::from(self.data.width()) / self.object[2] * columns / w;
        let down = f64::from(self.data.height()) / self.object[3] * rows / h;
        // No side so short that rounding it changes the shape.
        let scale = across.max(down).max(64.0 / w.min(h));
        let scale = scale.min((MAX_PIXELS / (w * h)).sqrt()).min(1.0);
        let side = |v: f64| (v * scale).round().max(1.0) as u32;
        let (w, h) = (side(w), side(h));
        let rgba = crate::render::pixels::raster(&self.data, self.object, self.size, (w, h));
        (w, h, rgba)
    }
}

/// An id for a surface: ids are the terminal window's, shared with every
/// program in it, so they start at a place of this process's own.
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
        let [_, r, g, b] = self.surface.id.to_be_bytes();
        (
            kitty::placeholder(self.row, self.column),
            Color::Rgb(r, g, b),
        )
    }
}
