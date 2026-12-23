//! The images a terminal holds: sent before the first frame that shows
//! them, freed after the first that neither does nor shows a tile beside
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::background::{Background, Wanted, Writing};
use super::files::{FILES, Files};
use super::makers::{Job, Made, Wake};
use super::tiles::{TileAt, near, tile_at};
use super::{kitty, next_id};
use crate::render::Buffer;
use crate::render::backend::Backend;

/// The most bytes of images held for a way back: with what shows, less
/// than terminals store (320 MB), past which they drop images themselves.
const MAX_KEPT: usize = 128 << 20;

/// How long tiles are written before input is served, normally.
const WRITE_FOR: Duration = Duration::from_millis(8);

/// How many bytes are written between two looks at the clock.
const WRITE_AT_ONCE: usize = 16 << 10;

/// The most pixels a frame makes and sends itself, in the background's
/// place, so that small pictures never show their half blocks: about two
/// milliseconds' work, where a file takes them; a tenth of what a terminal
/// reads in one frame, where they go inline.
const SMALL: (u64, u64) = (1 << 18, 1 << 13);

/// An image sent.
#[derive(Debug)]
struct Sent {
    /// The surface it shows a part of, and which.
    surface: u32,
    tile: TileAt,
    bytes: usize,
}

/// The tiles of a surface to keep.
#[derive(Debug, Default)]
pub(super) struct Tiles {
    /// Those that show.
    pub(super) at: BTreeSet<TileAt>,
    /// Whether the ones beside them are kept too, as far as they may be.
    pub(super) stays: bool,
}

/// What a frame shows: tiles by surface.
pub(super) type Shown = BTreeMap<u32, Tiles>;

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
    /// The last frame's tiles.
    shown: Shown,
    /// How long tiles are written before input is served.
    pub(super) write_for: Duration,
    /// `None`: a frame makes and sends all it shows.
    background: Option<Background>,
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
    let mut out = Vec::new();
    if !ids.is_empty() {
        // Ends a sequence cut off by a panic, if one was.
        out.extend_from_slice(b"\x1b\\");
    }
    out.extend(ids.iter().flat_map(|&id| kitty::free(id).into_bytes()));
    out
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
            shown: Shown::new(),
            write_for: WRITE_FOR,
            background: None,
        }
    }

    /// Make tiles on threads from now on, which call `wake` when one is
    /// ready for [`Self::service`].
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn in_background(&mut self, wake: Wake) {
        self.background = Background::start(wake, Job::make);
    }

    /// [`Self::in_background`] with other ways to make a tile and files of
    /// the test's own.
    #[cfg(test)]
    pub(super) fn in_background_with(
        &mut self,
        make: fn(&Job) -> Made,
        files: Option<(&'static Files, PathBuf)>,
    ) {
        self.background = Background::start(std::sync::Arc::new(|| {}), make);
        if let Some((listed, dir)) = files {
            self.listed = listed;
            self.files = Some(dir);
        }
    }

    /// Whether the terminal holds none, and none is on its way.
    pub(crate) fn is_empty(&self) -> bool {
        self.sent.is_empty() && self.background.as_ref().is_none_or(Background::is_idle)
    }

    #[cfg(test)]
    pub(super) fn one_thread(&mut self) {
        self.background.as_mut().unwrap().makers.one_thread();
    }

    /// Whether no tile is on its way.
    #[cfg(test)]
    pub(super) fn is_idle(&self) -> bool {
        self.background.as_ref().is_none_or(Background::is_idle)
    }

    /// Whether nothing is being made of the last frame's pictures, nor will
    /// be until the next.
    pub(crate) fn is_settled(&self) -> bool {
        let missing = |b: &Background| b.missing(|id| self.sent.contains_key(&id));
        let b = self.background.as_ref();
        b.is_none_or(|b| b.is_idle() && missing(b).is_empty())
    }

    /// Whether [`Self::service`] has tiles to write.
    pub(crate) fn has_to_write(&self) -> bool {
        let b = self.background.as_ref();
        b.is_some_and(|b| b.writing.is_some() || !b.made.is_empty())
    }

    /// The bytes that offer the terminal a file in each of `dirs`, to learn
    /// whether it can read this process's files. Its replies go to
    /// [`Self::answered`].
    pub(crate) fn offer(&mut self, dirs: &[PathBuf]) -> Vec<u8> {
        // An app before this one may have left the terminal.
        self.listed.open();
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

    /// See to the images `frame` shows: send those the terminal does not
    /// hold, or have them made. Returns what to show meanwhile, if not
    /// `frame` itself.
    pub(crate) fn send(
        &mut self,
        frame: &Buffer,
        backend: &mut impl Backend,
    ) -> io::Result<Option<Buffer>> {
        self.pixels = self.draws_pixels(backend);
        self.shown.clear();
        if !self.pixels {
            return Ok(None);
        }
        self.cell = backend.cell_pixels();
        self.listed.open();
        if self.background.is_some() {
            return self.send_later(frame, backend);
        }
        for image in frame.content.iter().filter_map(|c| c.image()) {
            let surface = &image.surface;
            let tile = tile_at(image.column, image.row);
            let shown = self.shown.entry(surface.id).or_default();
            shown.stays = true;
            if !shown.at.insert(tile) {
                continue;
            }
            let id = surface.tile_id(tile);
            if !self.sent.contains_key(&id) {
                let surface = surface.clone();
                self.send_now(Wanted::now(id, surface, tile), backend)?;
            }
        }
        Ok(None)
    }

    /// [`Self::send`] with the background: small pictures now, the others
    /// from [`Self::service`].
    fn send_later(
        &mut self,
        frame: &Buffer,
        backend: &mut impl Backend,
    ) -> io::Result<Option<Buffer>> {
        let Some(b) = self.background.as_mut() else {
            return Ok(None);
        };
        b.see(frame);
        b.advance(|id| self.sent.contains_key(&id));
        // No command may come between two parts of an image.
        if b.writing.is_none() {
            let mut left = match self.files {
                Some(_) => SMALL.0,
                None => SMALL.1,
            };
            for line in b.missing(|id| self.sent.contains_key(&id)) {
                let pixels: u64 = line.iter().map(|w| w.pixels(self.cell)).sum();
                let is_ready = |w: &Wanted| w.surface.is_ready(w.tile, self.cell);
                if pixels > left || !line.iter().all(is_ready) {
                    continue;
                }
                left -= pixels;
                for wanted in line {
                    self.send_now(wanted, backend)?;
                }
            }
        }
        let held = |id| self.sent.contains_key(&id);
        let Some(b) = self.background.as_mut() else {
            return Ok(None);
        };
        b.advance(held);
        self.shown = b.shown();
        Ok(b.stand_in(frame, held))
    }

    fn job(&self, number: u64, w: &Wanted, ahead: bool) -> Job {
        Job {
            number,
            id: w.id,
            surface: w.surface.clone(),
            tile: w.tile,
            cell: self.cell,
            ahead,
            dir: self.files.clone(),
            files: self.listed,
        }
    }

    /// Make and send a tile.
    fn send_now(&mut self, w: Wanted, backend: &mut impl Backend) -> io::Result<()> {
        let made = self.job(0, &w, false).make();
        self.begin(w.id, &made);
        // Held from the first byte: a write that fails may have sent it.
        self.hold(&w, &made);
        backend.write_all(&made.bytes)
    }

    /// The first byte of a tile is written next.
    fn begin(&self, id: u32, made: &Made) {
        held(|ids| {
            ids.insert(id);
        });
        if let Some(file) = &made.file {
            self.listed.sent(file);
        }
    }

    fn hold(&mut self, w: &Wanted, made: &Made) {
        self.sent.insert(
            w.id,
            Sent {
                surface: w.surface.id,
                tile: w.tile,
                bytes: made.size,
            },
        );
    }

    /// Go on in the background: take the tiles made, write some, have more
    /// made. Whether cells can show a tile they could not before.
    pub(crate) fn service(&mut self, backend: &mut impl Backend) -> io::Result<bool> {
        let Some(mut b) = self.background.take() else {
            return Ok(false);
        };
        let done = self.go_on(&mut b, backend);
        self.background = Some(b);
        done
    }

    fn go_on(&mut self, b: &mut Background, backend: &mut impl Backend) -> io::Result<bool> {
        let mut changed = false;
        while let Some((number, made)) = b.makers.take() {
            match (b.underway.remove(&number), made) {
                (Some(_), Some(made)) if made.bytes.is_empty() => b.ahead = false,
                (Some(w), Some(made)) if b.wants(&w) => b.made.push_back((w, made)),
                (Some(w), None) => {
                    b.failed.insert(w.id);
                    changed = true;
                }
                (_, made) => self.drop_made(made),
            }
        }
        changed |= self.write_some(b, backend)?;
        let is_held = |id| self.sent.contains_key(&id);
        b.advance(is_held);
        let mut next = b.missing(is_held).into_iter().flatten().collect::<Vec<_>>();
        // Ahead of time only by file: inline they would be in the way of
        // what shows next.
        let ahead = next.is_empty() && self.files.is_some() && b.ahead;
        if ahead {
            next = self.beside(b);
        }
        for w in next {
            if !b.makers.free() || b.made.len() + b.underway.len() >= b.makers.threads() {
                break;
            }
            let number = b.number(&w);
            b.makers.submit(self.job(number, &w, ahead));
            b.underway.insert(number, w);
        }
        Ok(changed)
    }

    /// The tiles beside what shows that there is room to keep.
    fn beside(&self, b: &Background) -> Vec<Wanted> {
        let mut kept: usize = self.sent.values().map(|s| s.bytes).sum();
        let size = |w: &Wanted| w.pixels(self.cell) as usize * 4;
        kept += b.underway.values().map(size).sum::<usize>();
        let mut out = b.beside(|id| self.sent.contains_key(&id));
        out.retain(|w| {
            kept += size(w);
            kept <= MAX_KEPT
        });
        out
    }

    /// Write tiles for `write_for`, whole escape sequences.
    fn write_some(&mut self, b: &mut Background, backend: &mut impl Backend) -> io::Result<bool> {
        let start = Instant::now();
        let mut changed = false;
        loop {
            let Some(mut w) = b.writing.take() else {
                let Some((of, made)) = b.made.pop_front() else {
                    break;
                };
                if !b.wants(&of) {
                    self.drop_made(Some(made));
                    continue;
                }
                self.begin(of.id, &made);
                b.writing = Some(Writing { of, made, at: 0 });
                continue;
            };
            let to = kitty::cut(&w.made.bytes, w.at, WRITE_AT_ONCE);
            backend.write_all(&w.made.bytes[w.at..to])?;
            w.at = to;
            if to == w.made.bytes.len() {
                self.hold(&w.of, &w.made);
                changed = true;
                if w.made.file.is_none() {
                    // To show it, and to free what it replaces before the
                    // next is begun: a stream of images leaves no other
                    // moment to.
                    break;
                }
            } else {
                b.writing = Some(w);
            }
            if start.elapsed() >= self.write_for {
                break;
            }
        }
        backend.flush()?;
        Ok(changed)
    }

    /// A tile not sent after all.
    fn drop_made(&self, made: Option<Made>) {
        if let Some(file) = made.and_then(|m| m.file) {
            self.listed.remove(&file);
        }
    }

    /// Free every image, once no cell names them, and forget those on
    /// their way.
    pub(crate) fn free_all(&mut self, backend: &mut impl Backend) -> io::Result<()> {
        self.shown.clear();
        if let Some(mut b) = self.background.take() {
            if let Some(w) = b.writing.take() {
                // Ends the transmission, which is not whole.
                backend.write_all(kitty::free(w.of.id).as_bytes())?;
                held(|ids| {
                    ids.remove(&w.of.id);
                });
            }
            for made in b.reset() {
                self.drop_made(Some(made));
            }
            self.background = Some(b);
        }
        self.free_unused(backend)
    }

    /// Free the images that the last frame neither shows nor will soon: a
    /// tile next to one that shows is kept, as scrolling back would send it
    /// again.
    pub(crate) fn free_unused(&mut self, backend: &mut impl Backend) -> io::Result<()> {
        let b = self.background.as_ref();
        if b.is_some_and(|b| b.writing.is_some()) {
            // No command may come between two parts of an image.
            return Ok(());
        }
        let mut kept = 0;
        let mut gone = Vec::new();
        for (&id, sent) in &self.sent {
            let tiles = self.shown.get(&sent.surface);
            if tiles.is_some_and(|t| t.at.contains(&sent.tile)) {
                continue;
            }
            let by = tiles.is_some_and(|t| t.stays && t.at.iter().any(|&t| near(t, sent.tile)));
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

impl Wanted {
    /// How many pixels it is, on cells of `cell` pixels.
    fn pixels(&self, cell: (u16, u16)) -> u64 {
        let (w, h) = self.surface.raster_size(self.surface.part(self.tile), cell);
        u64::from(w) * u64::from(h)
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
