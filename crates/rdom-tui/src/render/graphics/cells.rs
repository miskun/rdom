//! The last frame's images cell by cell, for a program that draws the
//! frame itself (`rdom-capture`'s screenshots): what a terminal makes of
//! the placeholders.

use std::collections::HashMap;

use super::tiles::tile_at;
use crate::render::Terminal;
use crate::render::backend::Backend;
use crate::style::Color;

/// A cell showing a part of an image in real pixels
/// ([`Terminal::for_each_image_cell`]).
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ImageCell<'a> {
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// Its pixels, `[r, g, b, a]` each with straight alpha, rows from the
    /// top.
    pub rgba: &'a [u8],
    /// The cell's background, which its translucent pixels show.
    pub beneath: Color,
}

fn draws_pixels(backend: &impl Backend) -> bool {
    backend.image_support().draws_pixels(backend.color_depth())
}

impl<B: Backend> Terminal<B> {
    /// Call `f` with every cell of the last frame that shows real pixels,
    /// drawn at `size` pixels a cell, row by row. None do where the backend
    /// shows half blocks ([`ImageSupport`](crate::ImageSupport)): those are
    /// the cells' glyphs and colors.
    pub fn for_each_image_cell(&self, size: (u16, u16), mut f: impl FnMut(ImageCell<'_>)) {
        if !draws_pixels(self.backend()) || size.0 == 0 || size.1 == 0 {
            return;
        }
        let (cw, ch) = (u64::from(size.0), u64::from(size.1));
        let mut drawn = HashMap::new();
        let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
        let area = self.buffer().area;
        for y in area.y..area.y.saturating_add(area.height) {
            for x in area.x..area.x.saturating_add(area.width) {
                let Some(image) = self.buffer().cell(x, y).and_then(|c| c.image()) else {
                    continue;
                };
                let surface = &image.surface;
                let tile = tile_at(image.column, image.row);
                let (part, (w, h, pixels)) = drawn.entry((surface.id, tile)).or_insert_with(|| {
                    let part = surface.part(tile);
                    (part, surface.raster(part, size))
                });
                let (column, row) = (image.column - part.column, image.row - part.row);
                // The image may be coarser than the cells it fills.
                let across = u64::from(part.columns) * cw;
                let down = u64::from(part.rows) * ch;
                rgba.clear();
                for py in 0..ch {
                    let sy = (u64::from(row) * ch + py) * u64::from(*h) / down;
                    for px in 0..cw {
                        let sx = (u64::from(column) * cw + px) * u64::from(*w) / across;
                        let i = ((sy * u64::from(*w) + sx) * 4) as usize;
                        rgba.extend_from_slice(&pixels[i..i + 4]);
                    }
                }
                f(ImageCell {
                    x,
                    y,
                    rgba: &rgba,
                    beneath: image.beneath,
                });
            }
        }
    }

    /// Whether the last frame shows real pixels at `(x, y)`.
    pub fn shows_pixels_at(&self, x: u16, y: u16) -> bool {
        draws_pixels(self.backend())
            && self
                .buffer()
                .cell(x, y)
                .is_some_and(|c| c.image().is_some())
    }
}
