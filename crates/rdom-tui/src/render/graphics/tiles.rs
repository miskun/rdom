//! A surface as the images a terminal is sent. One image numbers at most
//! 297 cells a side and is a few million pixels at most, so a large box is
//! several: a fixed grid of tiles, each sent when a cell of it shows.
//!
//! A tile has one cell more towards each neighbour than is printed of it: a
//! terminal that enlarges it blends its edge with the true next pixels, and
//! no seam shows.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use super::{Surface, kitty, next_id};
use crate::style::Color;

/// A tile's cells, without the ones it shares: just under two million
/// pixels at 14 × 34 a cell, so sending one never takes long.
const TILE: (u16, u16) = (96, 40);

/// The longest side of an image, in pixels, that terminals take.
const MAX_SIDE: f64 = 10_000.0;

/// A tile's column and row in the grid.
pub(super) type TileAt = (u16, u16);

/// The ids of a surface's tiles, each given when first asked for: a box of
/// 65,535 cells a side has a million.
pub(super) type TileIds = BTreeMap<TileAt, u32>;

/// Pixels drawn, by the part and the size they are of.
pub(super) type Drawn = Vec<(Part, (u32, u32), Arc<[u8]>)>;

/// The most pixels of a tile kept in [`Drawn`]: a thumbnail scrolled away
/// comes back without its picture being decoded again.
const MAX_DRAWN: u32 = 1 << 18;

/// The part of a box an image shows, in cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part {
    pub(crate) column: u16,
    pub(crate) row: u16,
    pub(crate) columns: u16,
    pub(crate) rows: u16,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    // Whole after any panic: each change is one insert or remove.
    what.lock().unwrap_or_else(|e| e.into_inner())
}

/// The tile that shows the cell `(column, row)` of a box.
pub(super) fn tile_at(column: u16, row: u16) -> TileAt {
    (column / TILE.0, row / TILE.1)
}

/// Whether two tiles are the same or touch.
pub(super) fn near(a: TileAt, b: TileAt) -> bool {
    a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1
}

/// The cells of the `tile`th `side`-long part of `size`, one more on each
/// side that has a neighbour: the first, and how many.
fn span(tile: u16, side: u16, size: u16) -> (u16, u16) {
    let from = (tile * side).saturating_sub(1);
    let to = (u32::from(tile) + 1) * u32::from(side) + 1;
    (from, to.min(u32::from(size)) as u16 - from)
}

/// The cells of `cells` from `from` that a picture `len` long from `start`
/// is in: the first, and how many.
fn covered(from: u16, cells: u16, start: f64, len: f64) -> Option<(u16, u16)> {
    let first = f64::from(from).max(start.floor());
    let end = f64::from(from + cells).min((start + len).ceil());
    (first < end).then_some((first as u16, (end - first) as u16))
}

/// The tiles of `size` cells along a side of `side`-long ones.
fn count(size: u16, side: u16) -> u16 {
    size.div_ceil(side)
}

impl Surface {
    /// The tiles that touch `tile`, itself among them, and show some of the
    /// picture.
    pub(super) fn around(&self, tile: TileAt) -> impl Iterator<Item = TileAt> + use<> {
        let size = self.size;
        let columns = tile.0.saturating_sub(1)..(tile.0 + 2).min(count(self.size.0, TILE.0));
        let rows = tile.1.saturating_sub(1)..(tile.1 + 2).min(count(self.size.1, TILE.1));
        let all = rows.flat_map(move |row| columns.clone().map(move |column| (column, row)));
        let [x, y, w, h] = self.object;
        all.filter(move |&(column, row)| {
            let shows = |tile, side, size, start, len| {
                let (from, cells) = span(tile, side, size);
                covered(from, cells, start, len).is_some()
            };
            shows(column, TILE.0, size.0, x, w) && shows(row, TILE.1, size.1, y, h)
        })
    }

    /// Whether `id` is one of its tiles'.
    pub(super) fn has_tile(&self, id: u32) -> bool {
        self.ids().values().any(|&i| i == id)
    }

    fn ids(&self) -> MutexGuard<'_, TileIds> {
        lock(&self.tiles)
    }

    /// What the image `tile` shows of the box: its cells with some of the
    /// picture in them.
    pub(super) fn part(&self, tile: TileAt) -> Part {
        let [x, y, w, h] = self.object;
        let of = |tile, side, size, start, len| {
            let (from, cells) = span(tile, side, size);
            covered(from, cells, start, len).unwrap_or((from, cells))
        };
        let (column, columns) = of(tile.0, TILE.0, self.size.0, x, w);
        let (row, rows) = of(tile.1, TILE.1, self.size.1, y, h);
        Part {
            column,
            row,
            columns,
            rows,
        }
    }

    /// The id `tile` is sent under: the same for as long as the surface is.
    pub(super) fn tile_id(&self, tile: TileAt) -> u32 {
        *self.ids().entry(tile).or_insert_with(next_id)
    }

    /// The placeholder for the cell `(column, row)` of the box, and its
    /// foreground color.
    pub(super) fn placeholder(&self, column: u16, row: u16) -> (String, Color) {
        let tile = tile_at(column, row);
        let part = self.part(tile);
        let [_, r, g, b] = self.tile_id(tile).to_be_bytes();
        (
            kitty::placeholder(row - part.row, column - part.column),
            Color::Rgb(r, g, b),
        )
    }

    /// The pixels across and down `part` is sent in, on a terminal of `cell`
    /// pixels a cell. As fine as the terminal or the picture, whichever
    /// is coarser, and in the part's exact shape, since a terminal fits an
    /// image into its cells by its ratio.
    pub(super) fn raster_size(&self, part: Part, cell: (u16, u16)) -> (u32, u32) {
        let (w, h) = (
            f64::from(part.columns) * f64::from(cell.0),
            f64::from(part.rows) * f64::from(cell.1),
        );
        // The picture's pixels per pixel of the terminal.
        let across = f64::from(self.data.width()) / (self.object[2] * f64::from(cell.0));
        let down = f64::from(self.data.height()) / (self.object[3] * f64::from(cell.1));
        // No side so short that rounding it changes the shape.
        let scale = across.max(down).max(64.0 / w.min(h));
        let scale = scale.min(1.0).min(MAX_SIDE / w.max(h));
        let side = |v: f64| (v * scale).round().max(1.0) as u32;
        (side(w), side(h))
    }

    /// The pixels of `part`, `size` of them, before the edits.
    fn unedited(&self, part: Part, size: (u32, u32)) -> Vec<u8> {
        if let Some(rgba) = self.drawn(part, size) {
            return rgba.to_vec();
        }
        let rgba = crate::render::pixels::raster(&self.data, self.object, part, size);
        if self.data.is_loaded() && size.0 * size.1 <= MAX_DRAWN {
            let mut drawn = lock(&self.drawn);
            drawn.retain(|(p, ..)| *p != part);
            drawn.push((part, size, rgba.as_slice().into()));
        }
        rgba
    }

    fn drawn(&self, part: Part, size: (u32, u32)) -> Option<Arc<[u8]>> {
        let drawn = lock(&self.drawn);
        let found = drawn.iter().find(|(p, s, _)| (*p, *s) == (part, size));
        found.map(|(.., rgba)| rgba.clone())
    }

    /// Whether `tile` can be made without decoding its picture.
    pub(super) fn is_ready(&self, tile: TileAt, cell: (u16, u16)) -> bool {
        let part = self.part(tile);
        self.data.is_ready() || self.drawn(part, self.raster_size(part, cell)).is_some()
    }

    /// The pixels of `part`: width, height and RGBA.
    pub(super) fn raster(&self, part: Part, cell: (u16, u16)) -> (u32, u32, Vec<u8>) {
        let (w, h) = self.raster_size(part, cell);
        let mut rgba = self.unedited(part, (w, h));
        for edit in &self.edits {
            edit.apply(&mut rgba);
        }
        (w, h, rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every cell is in its tile's part, the parts fit the marks, and
    /// neighbours share two columns: each has the first of the other's.
    #[test]
    fn the_parts_cover_a_box_and_overlap() {
        for size in [1, 95, 96, 97, 98, 192, 193, 1000, u16::MAX] {
            for at in (0..size).step_by(7).chain([size - 1]) {
                let tile = at / TILE.0;
                let (from, len) = span(tile, TILE.0, size);
                assert!(from <= at && at - from < len, "{at} of {size}");
                assert!(len <= TILE.0 + 2);
                if tile > 0 {
                    let (before, n) = span(tile - 1, TILE.0, size);
                    assert_eq!(before + n, from + 2.min(len), "{at} of {size}");
                }
            }
        }
    }
}
