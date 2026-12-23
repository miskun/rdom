//! The images a terminal holds: sent before the first frame that shows
//! them, freed after the first that neither does nor shows a tile beside
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use super::kitty;
use super::tiles::{TileAt, near, tile_at};
use crate::render::Buffer;
use crate::render::backend::Backend;

/// The most bytes of images held for a way back: with what shows, less
/// than terminals store (320 MB), past which they drop images themselves.
const MAX_KEPT: usize = 128 << 20;

/// An image sent.
#[derive(Debug)]
struct Sent {
    /// The surface it shows a part of, and which.
    surface: u32,
    tile: TileAt,
    bytes: usize,
}

/// What a frame shows: tiles by surface.
type Shown = BTreeMap<u32, BTreeSet<TileAt>>;

/// What one `Terminal` has sent.
#[derive(Debug, Default)]
pub(crate) struct Uploads {
    /// By id.
    sent: BTreeMap<u32, Sent>,
    /// The cell size, in pixels, they were made for.
    cell: (u16, u16),
    /// Whether the last frame was drawn for placeholders.
    pixels: bool,
}

/// Every image this process has in a terminal. Process-wide, as the
/// terminal is: the panic hook that frees them has no `App` to ask.
static HELD: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

fn held(change: impl FnOnce(&mut BTreeSet<u32>)) {
    // Whole after any panic: each change is one insert or remove.
    change(&mut HELD.lock().unwrap_or_else(|e| e.into_inner()));
}

/// The bytes that free every image this process still has in the terminal.
/// Every later restore sends them again (harmless).
pub(crate) fn restore_bytes() -> Vec<u8> {
    // Not waited for: the panic hook may run while this thread holds it.
    let ids = match HELD.try_lock() {
        Ok(ids) => ids,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return Vec::new(),
    };
    ids.iter()
        .flat_map(|&id| kitty::free(id).into_bytes())
        .collect()
}

impl Uploads {
    /// Whether the terminal holds none.
    pub(crate) fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// Whether `backend` draws placeholders now.
    pub(crate) fn draws_pixels(&self, backend: &impl Backend) -> bool {
        backend.image_support().draws_pixels(backend.color_depth())
    }

    /// Whether the last frame's images are not as `backend` draws them now:
    /// the terminal's cells have another size (its font, or the screen the
    /// window is on, changed), or its image support does.
    pub(crate) fn outdated(&self, backend: &impl Backend) -> bool {
        self.pixels != self.draws_pixels(backend)
            || (!self.is_empty() && backend.cell_pixels() != self.cell)
    }

    /// Send the images `frame` shows that the terminal does not hold.
    /// Returns those it shows.
    pub(crate) fn send(&mut self, frame: &Buffer, backend: &mut impl Backend) -> io::Result<Shown> {
        let mut shown = Shown::new();
        self.pixels = self.draws_pixels(backend);
        if !self.pixels {
            return Ok(shown);
        }
        for image in frame.content.iter().filter_map(|c| c.image()) {
            let surface = &image.surface;
            let tile = tile_at(image.column, image.row);
            if !shown.entry(surface.id).or_default().insert(tile) {
                continue;
            }
            let id = surface.tile_id(tile);
            if self.sent.contains_key(&id) {
                continue;
            }
            self.cell = backend.cell_pixels();
            let part = surface.part(tile);
            let (w, h, rgba) = surface.raster(part, self.cell);
            // Held from the first byte: a write that fails may have sent it.
            self.sent.insert(
                id,
                Sent {
                    surface: surface.id,
                    tile,
                    bytes: rgba.len(),
                },
            );
            held(|ids| {
                ids.insert(id);
            });
            let cells = (part.columns, part.rows);
            backend.write_all(&kitty::send(id, (w, h), &rgba, cells))?;
        }
        Ok(shown)
    }

    /// Free the images that `shown` neither has nor will soon: a tile next
    /// to one that shows is kept, as scrolling back would send it again.
    pub(crate) fn free_except(
        &mut self,
        shown: &Shown,
        backend: &mut impl Backend,
    ) -> io::Result<()> {
        let mut kept = 0;
        let mut gone = Vec::new();
        for (&id, sent) in &self.sent {
            let tiles = shown.get(&sent.surface);
            if tiles.is_some_and(|t| t.contains(&sent.tile)) {
                continue;
            }
            let by = tiles.is_some_and(|t| t.iter().any(|&t| near(t, sent.tile)));
            if by && kept + sent.bytes <= MAX_KEPT {
                kept += sent.bytes;
            } else {
                gone.push(id);
            }
        }
        for id in gone {
            backend.write_all(kitty::free(id).as_bytes())?;
            self.sent.remove(&id);
            held(|ids| {
                ids.remove(&id);
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leaving TUI mode, which the panic hook does too, frees what the
    /// terminal still holds, before the alternate screen goes.
    #[test]
    fn leaving_frees_the_images_held() {
        // An id no surface of this test process gets.
        let id = 0x0100_0001;
        held(|ids| {
            ids.insert(id);
        });
        let mut out = Vec::new();
        let left = crate::render::backend_crossterm::restore_terminal(&mut out, || Ok(()));
        // On Windows mouse capture is a console call, which fails in a test
        // without a console; the steps after it run all the same.
        if cfg!(not(windows)) {
            left.unwrap();
        }
        held(|ids| {
            ids.remove(&id);
        });
        let out = String::from_utf8(out).unwrap();
        let freed = out.find(&kitty::free(id)).expect("the image is freed");
        assert!(freed < out.find("\x1b[?1049l").expect("the screen is left"));
        assert!(
            !String::from_utf8(restore_bytes())
                .unwrap()
                .contains(&kitty::free(id))
        );
    }
}
