//! The images a terminal holds: sent before the first frame that shows
//! them, freed after the first that neither does nor shows a tile beside
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use super::files::{FILES, Files};
use super::tiles::{TileAt, near, tile_at};
use super::{kitty, next_id};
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
#[derive(Debug)]
pub(crate) struct Uploads {
    /// By id.
    sent: BTreeMap<u32, Sent>,
    /// The cell size, in pixels, they were made for.
    cell: (u16, u16),
    /// Whether the last frame was drawn for placeholders.
    pixels: bool,
    /// The files offered at start, by the id of their query.
    offers: Vec<(u32, PathBuf)>,
    /// Where files the terminal can read go; `None` sends pixels inline.
    files: Option<PathBuf>,
    listed: &'static Files,
}

impl Default for Uploads {
    fn default() -> Self {
        Self::listed_in(&FILES)
    }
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
    /// One whose files are listed in `listed`.
    pub(super) fn listed_in(listed: &'static Files) -> Self {
        Uploads {
            sent: BTreeMap::new(),
            cell: (0, 0),
            pixels: false,
            offers: Vec::new(),
            files: None,
            listed,
        }
    }

    /// Whether the terminal holds none.
    pub(crate) fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// The bytes that offer the terminal a file in each of `dirs`, to learn
    /// whether it can read this process's files. Its replies go to
    /// [`Self::answered`].
    pub(crate) fn offer(&mut self, dirs: &[PathBuf]) -> Vec<u8> {
        let mut out = Vec::new();
        for dir in dirs {
            if let Ok(path) = self.listed.write(dir, &[0; 3]) {
                let id = next_id();
                out.extend(kitty::offer(id, &path));
                self.offers.push((id, path));
            }
        }
        out
    }

    /// The terminal answered the query `id`.
    pub(crate) fn answered(&mut self, id: u32, ok: bool) {
        let Some(at) = self.offers.iter().position(|(i, _)| *i == id) else {
            return;
        };
        let (_, path) = self.offers.swap_remove(at);
        self.listed.remove(&path);
        if ok && self.files.is_none() {
            self.files = path.parent().map(Into::into);
        }
    }

    /// Give files up if one has lain unread for `patience`. Whether it did:
    /// what it was sent since is not known to have come.
    pub(crate) fn give_up_files(&mut self, patience: Duration) -> bool {
        if self.files.is_none() || !self.listed.overdue(patience) {
            return false;
        }
        self.listed.remove_all();
        self.offers.clear();
        self.files = None;
        true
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
            let pixels = kitty::Pixels::new((w, h), rgba);
            // Held from the first byte: a write that fails may have sent it.
            self.sent.insert(
                id,
                Sent {
                    surface: surface.id,
                    tile,
                    bytes: pixels.bytes.len(),
                },
            );
            held(|ids| {
                ids.insert(id);
            });
            let cells = (part.columns, part.rows);
            let file = self.files.as_ref();
            let file = file.and_then(|dir| self.listed.write(dir, &pixels.bytes).ok());
            backend.write_all(&match file {
                Some(path) => kitty::send_file(id, &pixels, &path, cells),
                None => kitty::send(id, &pixels, cells),
            })?;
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
