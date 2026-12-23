//! Which tiles are made in the background, in what order, and what shows
//! until they are held (IMAGES 0.7.1, "Design: handing over tiles").
//!
//! The pictures one element shows over time are a [`Line`]. While a new one
//! is made the last stays, all of it, so no tile of one ever stands beside
//! a tile of another; and a picture begun is finished, so one that changes
//! faster than it can be sent still moves.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Bound;
use std::sync::Arc;

use super::Surface;
use super::makers::{Job, Made, Makers, Wake};
use super::tiles::{TileAt, near, tile_at};
use super::uploads::{Shown, Tiles};
use crate::render::Buffer;

/// An element's pictures.
#[derive(Debug)]
struct Line {
    /// What the last frame shows.
    current: Arc<Surface>,
    /// The one being made: `current`, or one before it.
    making: Arc<Surface>,
    /// The last one whole on the screen.
    showing: Option<Arc<Surface>>,
    /// The tiles the last frame shows.
    tiles: BTreeSet<TileAt>,
}

/// A tile between being asked for and being held.
#[derive(Debug)]
pub(super) struct Wanted {
    pub(super) id: u32,
    pub(super) surface: Arc<Surface>,
    pub(super) tile: TileAt,
    /// The key of its line.
    line: u64,
}

/// A tile being written.
pub(super) struct Writing {
    pub(super) of: Wanted,
    pub(super) made: Made,
    /// How many of its bytes are out.
    pub(super) at: usize,
}

pub(super) struct Background {
    pub(super) makers: Makers,
    lines: BTreeMap<u64, Line>,
    /// By the number of the job.
    pub(super) underway: BTreeMap<u64, Wanted>,
    pub(super) made: VecDeque<(Wanted, Made)>,
    pub(super) writing: Option<Writing>,
    /// Tiles that cannot be made: half blocks, not tried again each frame.
    pub(super) failed: BTreeSet<u32>,
    /// Whether tiles are made ahead: not after one got no file, until the
    /// next frame.
    pub(super) ahead: bool,
    /// The line the last job was for: the one after it is next, so that
    /// one that keeps changing leaves the others their turn.
    served: u64,
    jobs: u64,
}

impl std::fmt::Debug for Background {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Background")
            .field("lines", &self.lines)
            .field("underway", &self.underway)
            .finish_non_exhaustive()
    }
}

impl Background {
    pub(super) fn start(wake: Wake, make: fn(&Job) -> Made) -> Option<Self> {
        Some(Background {
            makers: Makers::start(wake, make)?,
            lines: BTreeMap::new(),
            underway: BTreeMap::new(),
            made: VecDeque::new(),
            writing: None,
            failed: BTreeSet::new(),
            ahead: true,
            served: 0,
            jobs: 0,
        })
    }

    /// Whether no tile is on its way.
    pub(super) fn is_idle(&self) -> bool {
        self.underway.is_empty() && self.made.is_empty() && self.writing.is_none()
    }

    /// Nothing is held any more. Returns the tiles made for nothing.
    pub(super) fn reset(&mut self) -> Vec<Made> {
        self.lines.clear();
        self.underway.clear();
        self.failed.clear();
        self.made.drain(..).map(|(_, made)| made).collect()
    }

    /// Take note of what `frame` shows.
    pub(super) fn see(&mut self, frame: &Buffer) {
        self.ahead = true;
        let mut seen: BTreeMap<u64, (&Arc<Surface>, BTreeSet<TileAt>)> = BTreeMap::new();
        for image in frame.content.iter().filter_map(|c| c.image()) {
            let s = &image.surface;
            let line = seen.get(&s.line).filter(|(first, _)| *first != s);
            let key = line.map_or(s.line, |_| own_line(s));
            let (_, tiles) = seen.entry(key).or_insert((s, BTreeSet::new()));
            tiles.insert(tile_at(image.column, image.row));
        }
        self.lines.retain(|key, _| seen.contains_key(key));
        for (key, (surface, tiles)) in seen {
            match self.lines.get_mut(&key) {
                Some(line) if line.current.same_box(surface) => {
                    if line.current != *surface {
                        line.current = surface.apart();
                    }
                    line.tiles = tiles;
                }
                _ => {
                    let surface = surface.apart();
                    let line = Line {
                        current: surface.clone(),
                        making: surface,
                        showing: None,
                        tiles,
                    };
                    self.lines.insert(key, line);
                }
            }
        }
        // One that failed is forgotten with its picture.
        let lines = &self.lines;
        self.failed.retain(|id| {
            let mut all = lines.values().flat_map(Line::surfaces);
            all.any(|s| s.has_tile(*id))
        });
    }

    /// Go on to the next picture in each line whose tiles that show are all
    /// there.
    pub(super) fn advance(&mut self, held: impl Fn(u32) -> bool) {
        let failed = &self.failed;
        for line in self.lines.values_mut() {
            if line.showing.as_ref() == Some(&line.current) {
                line.making = line.current.clone();
            }
            // At most twice: the one being made, then the current one.
            for _ in 0..2 {
                let there = |&t: &TileAt| {
                    let id = line.making.tile_id(t);
                    held(id) || failed.contains(&id)
                };
                if line.tiles.iter().all(there) {
                    line.showing = Some(line.making.clone());
                    line.making = line.current.clone();
                }
            }
        }
    }

    /// The tiles still to be made for what shows, line by line.
    pub(super) fn missing(&self, held: impl Fn(u32) -> bool) -> Vec<Vec<Wanted>> {
        let after = (Bound::Excluded(self.served), Bound::Unbounded);
        let lines = self.lines.range(after);
        let lines = lines.chain(self.lines.range(..=self.served));
        let lines = lines.map(|(&key, line)| {
            let tiles = line.tiles.iter().map(|&tile| Wanted {
                id: line.making.tile_id(tile),
                surface: line.making.clone(),
                tile,
                line: key,
            });
            let missing = tiles.filter(|w| !held(w.id) && !self.is_on_its_way(w.id));
            missing.collect::<Vec<_>>()
        });
        lines.filter(|missing| !missing.is_empty()).collect()
    }

    /// The tiles just outside what shows, which scrolling shows next, of
    /// the pictures that are all there.
    pub(super) fn beside(&self, held: impl Fn(u32) -> bool) -> Vec<Wanted> {
        let mut out: Vec<Wanted> = Vec::new();
        for (&line_key, line) in &self.lines {
            let s = &line.current;
            if line.showing.as_ref() != Some(s) {
                continue;
            }
            let around: BTreeSet<TileAt> = line.tiles.iter().flat_map(|&t| s.around(t)).collect();
            for tile in around.difference(&line.tiles).copied() {
                let id = s.tile_id(tile);
                if !held(id) && !self.is_on_its_way(id) {
                    let surface = s.clone();
                    out.push(Wanted {
                        id,
                        surface,
                        tile,
                        line: line_key,
                    });
                }
            }
        }
        out
    }

    fn is_on_its_way(&self, id: u32) -> bool {
        self.failed.contains(&id)
            || self.underway.values().any(|w| w.id == id)
            || self.made.iter().any(|(w, _)| w.id == id)
            || self.writing.as_ref().is_some_and(|w| w.of.id == id)
    }

    /// Whether a tile that was asked for still is of use.
    pub(super) fn wants(&self, w: &Wanted) -> bool {
        self.lines.values().any(|line| {
            let made_for = line.making == w.surface || line.current == w.surface;
            made_for && line.tiles.iter().any(|&t| near(t, w.tile))
        })
    }

    /// A number for the next job, which is for `w`.
    pub(super) fn number(&mut self, w: &Wanted) -> u64 {
        self.served = w.line;
        self.jobs += 1;
        self.jobs
    }

    /// What the terminal is to keep: the tiles that show, or will.
    pub(super) fn shown(&self) -> Shown {
        let mut out = Shown::new();
        for line in self.lines.values() {
            for s in line.surfaces() {
                let entry: &mut Tiles = out.entry(s.id).or_default();
                entry.at.extend(&line.tiles);
                entry.stays |= *s == line.current;
            }
        }
        out
    }

    /// `frame` with what the terminal can show of it now: a cell whose tile
    /// is not held shows the picture before it, or its half block. `None`
    /// where that is the frame itself.
    pub(super) fn stand_in(&self, frame: &Buffer, held: impl Fn(u32) -> bool) -> Option<Buffer> {
        type Choice = Option<Arc<Surface>>;
        let mut chosen: BTreeMap<(u32, TileAt), Choice> = BTreeMap::new();
        let mut out: Option<Buffer> = None;
        for (i, cell) in frame.content.iter().enumerate() {
            let Some(image) = cell.image() else { continue };
            let s = &image.surface;
            let tile = tile_at(image.column, image.row);
            let choice = chosen.entry((s.id, tile)).or_insert_with(|| {
                let of = |key| self.lines.get(&key).filter(|l| l.current == *s);
                let line = of(s.line).or_else(|| of(own_line(s)))?;
                // One picture for the whole line, not the next for a tile
                // the last has not: two never stand side by side.
                let has_any = |s: &&Arc<Surface>| {
                    let mut tiles = line.tiles.iter();
                    tiles.any(|&t| held(s.tile_id(t)))
                };
                let one = line.surfaces().find(has_any)?;
                held(one.tile_id(tile)).then(|| one.clone())
            });
            if choice.as_ref() == Some(s) {
                continue;
            }
            let out = &mut out.get_or_insert_with(|| frame.clone()).content[i];
            match choice {
                Some(other) => out.set_image(super::CellImage {
                    surface: other.clone(),
                    ..image.clone()
                }),
                None => out.drop_image(),
            }
        }
        out
    }
}

impl Wanted {
    /// A tile the frame itself makes.
    pub(super) fn now(id: u32, surface: Arc<Surface>, tile: TileAt) -> Self {
        Wanted {
            id,
            line: surface.line,
            surface,
            tile,
        }
    }
}

impl Line {
    /// Its pictures, the one to show where it can be first.
    fn surfaces(&self) -> impl Iterator<Item = &Arc<Surface>> {
        let after = [&self.making, &self.current];
        self.showing.iter().chain(after)
    }
}

/// The line of a surface whose element shows another too.
fn own_line(s: &Surface) -> u64 {
    !u64::from(s.id)
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;
