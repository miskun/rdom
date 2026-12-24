//! Tiles made on threads, read back by a model of a terminal that holds
//! the protocol's rules and this module's (IMAGES 0.7.1, "Design: handing
//! over tiles").

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::super::files::Files;
use super::super::files::tests::{count, dir, files};
use super::super::{CellImage, ImageSupport, Surface};
use super::*;
use crate::render::backend::{Backend, TestBackend};
use crate::render::{Color, Terminal};
use crate::runtime::builtins::image::ImageData;

/// What a terminal holds and shows, from the bytes it was sent.
#[derive(Default)]
struct Model {
    /// The red of each image's first pixel, by id.
    images: BTreeMap<u32, u8>,
    /// The image being sent in parts, and its data so far.
    partial: Option<(u32, String)>,
    /// The image each cell names.
    cells: BTreeMap<(u16, u16), Option<u32>>,
    at: (u16, u16),
    fg: Option<u32>,
    /// How many images came, and were freed.
    came: usize,
    freed: usize,
}

impl Model {
    fn read(&mut self, bytes: &[u8]) {
        let text = std::str::from_utf8(bytes).unwrap();
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            if let Some(command) = rest.strip_prefix("\x1b_G") {
                let end = command.find("\x1b\\").expect("a whole sequence");
                self.command(&command[..end]);
                rest = &command[end + 2..];
            } else if let Some(csi) = rest.strip_prefix("\x1b[") {
                let end = csi.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                self.csi(&csi[..end], &csi[end..=end]);
                rest = &csi[end + 1..];
            } else {
                rest = &rest[c.len_utf8()..];
                if !('\u{300}'..'\u{1E950}').contains(&c) || c == '▀' {
                    let image = (c == '\u{10EEEE}').then(|| self.fg.unwrap());
                    if let Some(id) = image {
                        assert!(self.images.contains_key(&id), "{id} is not held");
                    }
                    self.cells.insert(self.at, image);
                    self.at.0 += 1;
                }
            }
        }
    }

    fn csi(&mut self, args: &str, end: &str) {
        let numbers: Vec<u32> = args.split(';').filter_map(|n| n.parse().ok()).collect();
        match end {
            "H" if numbers.is_empty() => self.at = (0, 0),
            "H" => self.at = (numbers[1] as u16 - 1, numbers[0] as u16 - 1),
            "J" => self.cells.clear(),
            "m" => {
                let color = numbers.windows(5).find(|w| w[..2] == [38, 2]);
                if let Some(c) = color {
                    self.fg = Some(c[2] << 16 | c[3] << 8 | c[4]);
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, command: &str) {
        let (keys, data) = command.split_once(';').unwrap_or((command, ""));
        let keys: BTreeMap<&str, &str> =
            keys.split(',').filter_map(|k| k.split_once('=')).collect();
        let id = keys.get("i").map(|i| i.parse::<u32>().unwrap());
        match keys.get("a").copied() {
            Some("t") => {
                assert_eq!(self.partial, None, "sent between two parts");
                if keys.get("t") == Some(&"t") {
                    let path = PathBuf::from(String::from_utf8(unbase64(data)).unwrap());
                    let red = std::fs::read(&path).unwrap()[0];
                    std::fs::remove_file(path).unwrap();
                    self.come(id.unwrap(), red);
                    return;
                }
                assert_eq!(keys.get("o"), Some(&"z"), "one color");
                self.partial = Some((id.unwrap(), data.into()));
                self.end(keys["m"]);
            }
            Some("d") => {
                let id = id.unwrap();
                match self.partial.take() {
                    Some((partial, _)) => assert_eq!(partial, id, "freed between two parts"),
                    None => {
                        assert!(self.images.remove(&id).is_some());
                        self.freed += 1;
                    }
                }
                assert!(!self.cells.values().any(|&c| c == Some(id)), "still shown");
            }
            Some("p") => assert_eq!(self.partial, None),
            None => {
                let (_, all) = self.partial.as_mut().expect("a part of something");
                all.push_str(data);
                self.end(keys["m"]);
            }
            a => panic!("{a:?}"),
        }
    }

    /// The last part came, unless there are `more`.
    fn end(&mut self, more: &str) {
        if more == "0" {
            let (id, data) = self.partial.take().unwrap();
            let pixels = miniz_oxide::inflate::decompress_to_vec_zlib(&unbase64(&data));
            self.come(id, pixels.unwrap()[0]);
        }
    }

    fn come(&mut self, id: u32, red: u8) {
        self.came += 1;
        self.images.insert(id, red);
    }

    /// The pictures on the screen, by their red; `None` for half blocks.
    fn shows(&self) -> BTreeSet<Option<u8>> {
        self.cells
            .values()
            .map(|c| c.map(|id| self.images[&id]))
            .collect()
    }
}

fn unbase64(s: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let bits = s.bytes().filter(|&c| c != b'=');
    let mut out = Vec::new();
    let (mut have, mut n) = (0u32, 0);
    for c in bits {
        have = have << 6 | u32::from(value(c));
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((have >> n) as u8);
        }
    }
    out
}

/// A terminal of 120 × 4 cells, 8 × 16 pixels each, and its app.
struct Scene {
    terminal: Terminal<TestBackend>,
    model: Model,
}

const SIZE: (u16, u16) = (120, 4);

fn scene(make: fn(&Job) -> Made, files: Option<(&'static Files, &Path)>) -> Scene {
    let mut backend = TestBackend::new(SIZE.0, SIZE.1);
    backend.set_image_support(ImageSupport::KittyPlaceholders);
    let mut terminal = Terminal::new(backend).unwrap();
    let files = files.map(|(files, dir)| (files, dir.to_path_buf()));
    terminal.uploads_mut().in_background_with(make, files);
    Scene {
        terminal,
        model: Model::default(),
    }
}

/// A picture of `line` in one red, its green and blue noise, which does not
/// compress: `columns` × 60 cells, as many pixels as the terminal has.
fn picture(line: u64, red: u8, columns: u16) -> Arc<Surface> {
    let (w, h) = (u32::from(columns) * 8, 60 * 16);
    let next = |x: &u32| Some(x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    let noise = std::iter::successors(Some(7), next).take((w * h) as usize);
    let rgba = noise.flat_map(|x| [red, (x >> 24) as u8, (x >> 16) as u8, 255]);
    let data = ImageData::new(w, h, rgba.collect::<Vec<u8>>()).unwrap();
    Surface::new(
        line,
        data,
        [0.0, 0.0, f64::from(columns), 60.0],
        (columns, 60),
    )
}

impl Scene {
    fn read(&mut self) {
        self.model.read(self.terminal.backend().bytes());
        self.terminal.backend_mut().clear_bytes();
    }

    /// A frame of `surface` scrolled by `left`, in every cell.
    fn draw(&mut self, surface: &Arc<Surface>, left: u16) {
        self.draw_with(surface, left, None);
    }

    /// [`Self::draw`] with `above` over its first columns.
    fn draw_with(&mut self, surface: &Arc<Surface>, left: u16, above: Option<&Arc<Surface>>) {
        self.draw_cells(|x| match above.filter(|s| x < s.size.0) {
            Some(s) => (s, x),
            None => (surface, left + x),
        });
    }

    /// A frame of the surface, and the column of it, `at` says of each
    /// column of the screen.
    fn draw_cells<'a>(&mut self, at: impl Fn(u16) -> (&'a Arc<Surface>, u16)) {
        let paint = |buf: &mut Buffer| {
            for (y, x) in (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (y, x))) {
                let (surface, column) = at(x);
                let cell = buf.cell_mut(x, y).unwrap();
                cell.set_symbol("▀");
                (cell.fg, cell.bg) = (Color::Rgb(9, 9, 9), Color::Rgb(9, 9, 9));
                cell.set_image(CellImage {
                    surface: surface.clone(),
                    column,
                    row: y,
                    beneath: Color::Reset,
                    beneath_painted: false,
                    opaque: true,
                    glyph: "▀",
                    fg: cell.fg,
                    bg: cell.bg,
                });
            }
            Ok(())
        };
        self.terminal.draw(paint).unwrap();
        self.read();
    }

    /// A frame of `a` in the first `columns` of the screen, then `b`, each
    /// from its own first column.
    fn draw_from(&mut self, b: &Arc<Surface>, a: &Arc<Surface>, columns: u16) {
        self.draw_cells(|x| match x < columns {
            true => (a, x),
            false => (b, x - columns),
        });
    }

    fn service(&mut self) {
        self.terminal.service_images().unwrap();
        self.read();
    }

    fn is_idle(&mut self) -> bool {
        self.terminal.uploads_mut().is_idle()
    }

    /// Service until nothing is on its way, seeing each step.
    fn settle(&mut self, mut see: impl FnMut(&Model)) {
        let start = Instant::now();
        loop {
            self.service();
            see(&self.model);
            if self.is_idle() {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "never idle");
            std::thread::yield_now();
        }
    }
}

/// A frame waits for no large picture: half blocks first, each tile once it
/// is there, and the frame in the buffer is the same all along.
#[test]
fn a_large_picture_comes_after_its_frame() {
    let mut s = scene(Job::make, None);
    let p = picture(1, 50, 400);
    s.draw(&p, 0);
    assert_eq!(s.model.shows(), [None].into(), "nothing is there yet");
    let frame = s.terminal.buffer().clone();
    s.terminal.uploads_mut().write_for = Duration::MAX;
    let mut came = 0;
    s.settle(|m| {
        assert!(m.came <= came + 1, "each is shown before the next begins");
        came = m.came;
    });
    assert_eq!(s.model.shows(), [Some(50)].into());
    assert_eq!(s.model.cells.len(), 480);
    assert_eq!(s.model.came, 2, "inline, no more than shows");
    assert!(frame.diff_iter(s.terminal.buffer()).next().is_none());
}

/// One that is made in no time shows in its first frame.
#[test]
fn a_small_picture_comes_with_its_frame() {
    let (dir, files) = (dir("small"), files());
    let mut s = scene(Job::make, Some((files, &dir)));
    let data = ImageData::new(16, 8, [70, 0, 0, 255].repeat(128)).unwrap();
    let p = Surface::new(1, data, [0.0, 0.0, 120.0, 60.0], (120, 60));
    s.draw(&p, 0);
    assert_eq!(s.model.shows(), [Some(70)].into());
}

/// An element's old picture stays until the new one is all there: the two
/// are never side by side, and no half block shows between them.
#[test]
fn the_old_picture_stays_until_the_new_is_there() {
    let mut s = scene(Job::make, None);
    s.draw(&picture(1, 50, 400), 0);
    s.settle(|_| {});
    s.draw(&picture(1, 60, 400), 0);
    assert_eq!(s.model.shows(), [Some(50)].into());
    s.settle(|m| assert!(m.shows() == [Some(50)].into() || m.shows() == [Some(60)].into()));
    assert_eq!(s.model.shows(), [Some(60)].into());
    assert_eq!(s.model.images.len(), 2, "the old one's are freed");
    // Neither one in another box nor another element's is a stand-in.
    s.draw(&picture(1, 70, 410), 0);
    assert_eq!(s.model.shows(), [None].into());
    s.settle(|_| {});
    s.draw(&picture(2, 80, 410), 0);
    assert_eq!(s.model.shows(), [None].into());
}

/// A picture that changes each frame, faster than it can be sent, moves
/// and stays sharp.
#[test]
fn a_picture_that_keeps_changing_moves() {
    let mut s = scene(Job::make, None);
    s.draw(&picture(1, 1, 200), 0);
    s.settle(|_| {});
    let mut seen = BTreeSet::new();
    let start = Instant::now();
    for red in (2..250).cycle() {
        s.draw(&picture(1, red, 200), 0);
        s.service();
        let shows = s.model.shows();
        assert!(shows.len() == 1 && !shows.contains(&None), "{shows:?}");
        seen.extend(shows);
        assert!(s.model.images.len() <= 8, "old ones are freed");
        if seen.len() > 5 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{seen:?}");
    }
}

/// Scrolled while its tiles are on their way, a picture ends up whole, and
/// what is no longer near is not sent.
#[test]
fn scrolling_changes_what_is_made() {
    let mut s = scene(Job::make, None);
    let p = picture(1, 50, 2000);
    for left in [0, 300, 900, 1500, 1800] {
        s.draw(&p, left);
        s.service();
    }
    s.settle(|_| {});
    assert_eq!(s.model.shows(), [Some(50)].into());
    assert!(s.model.came < 10, "{} of 10 tiles", s.model.came);
}

/// A redraw of everything, or cells of a new size, at every stage of a
/// picture's way: it is there in the end, at the size the cells have.
#[test]
fn a_whole_redraw_starts_again() {
    type Stage = fn(&mut Scene) -> bool;
    let stages: [Stage; 5] = [
        |_| true,
        |s| s.terminal.uploads_mut().has_to_write(),
        |s| s.model.partial.is_some(),
        |s| s.model.came == 1,
        |s| s.is_idle(),
    ];
    for (stage, new_cells) in (0..5).flat_map(|i| [(i, false), (i, true)]) {
        let mut s = scene(Job::make, None);
        s.terminal.uploads_mut().write_for = Duration::ZERO;
        let p = picture(1, 50, 400);
        s.draw(&p, 0);
        while !stages[stage](&mut s) {
            s.service();
        }
        match new_cells {
            false => s.terminal.queue_full_redraw(),
            true => s.terminal.backend_mut().set_cell_pixels(4, 8),
        }
        s.draw(&p, 0);
        s.settle(|_| {});
        assert_eq!(s.model.shows(), [Some(50)].into(), "at {stage}");
        assert_eq!(s.model.images.len(), 2, "at {stage}");
    }
}

/// By file the tiles just outside come too, once what shows is there; and
/// no file is left of one that came too late.
#[test]
fn what_scrolling_shows_next_is_there() {
    let (dir, files) = (dir("beside"), files());
    let mut s = scene(Job::make, Some((files, &dir)));
    let p = picture(1, 50, 2000);
    s.draw(&p, 0);
    s.settle(|_| {});
    let came = s.model.came;
    s.draw(&p, 100);
    assert_eq!(s.model.shows(), [Some(50)].into(), "it was there");
    assert_eq!(s.model.came, came);
    s.settle(|_| {});
    for left in [1000, 0, 1500, 0, 700] {
        s.draw(&p, left);
        s.service();
    }
    s.settle(|_| {});
    assert_eq!(s.model.shows(), [Some(50)].into());
    assert_eq!(count(&dir), 0);
}

/// A tile whose making panics is half blocks, is not tried again, and
/// holds up neither the others nor the next picture.
#[test]
fn a_panic_costs_one_tile() {
    let mut s = scene(
        |job| {
            assert!(job.surface.line != 1 || job.tile.0 != 0, "a bad tile");
            job.make()
        },
        None,
    );
    let p = picture(1, 50, 400);
    s.draw(&p, 0);
    s.settle(|_| {});
    assert_eq!(s.model.shows(), [None, Some(50)].into());
    s.draw(&p, 0);
    assert!(s.is_idle());
    s.service();
    assert!(s.is_idle(), "it is not tried again");
    s.draw(&picture(2, 60, 400), 0);
    s.settle(|_| {});
    assert_eq!(s.model.shows(), [Some(60)].into());
}

/// Inline, a picture is written a little at a time: the app gets to its
/// input in between.
#[test]
fn a_picture_is_written_between_frames() {
    let mut s = scene(Job::make, None);
    let p = picture(1, 50, 400);
    let small = |line| {
        let data = ImageData::new(64, 64, [70, 0, 0, 255].repeat(64 * 64)).unwrap();
        Surface::new(line, data, [0.0, 0.0, 8.0, 4.0], (8, 4))
    };
    s.draw_with(&p, 0, Some(&small(3)));
    assert_eq!(s.model.came, 1);
    while !s.terminal.uploads_mut().has_to_write() {
        // Slow, the terminal: every look at the clock is one too late.
        s.terminal.uploads_mut().write_for = Duration::ZERO;
        s.service();
    }
    // The first small one is to be freed, another to be sent.
    let small = small(2);
    let mut steps = 0;
    while s.terminal.uploads_mut().has_to_write() {
        s.service();
        // A frame between two parts sends no command, not even for a
        // picture small enough to come at once.
        s.draw_with(&p, steps % 7, Some(&small));
        steps += 1;
    }
    // The picture is two tiles of a hundred steps. The second may still be
    // in the making when the first is written, which ends the loop.
    assert!(steps > 90, "{steps}");
}

/// A `filter` that comes and goes, as on hover, is a change of the picture
/// like any other: never half blocks.
#[test]
fn a_filter_keeps_the_picture_until_it_is_made() {
    let mut s = scene(Job::make, None);
    let p = picture(1, 50, 400);
    let faded = p.edited(super::super::effects::Edit::Fade(0.5)).unwrap();
    s.draw(&p, 0);
    s.settle(|_| {});
    for surface in [&faded, &p] {
        s.draw(surface, 0);
        s.settle(|m| assert_eq!(m.shows(), [Some(50)].into()));
    }
}

/// Scrolled while the next picture is made, a part the last one has not is
/// half blocks and not the next one's, side by side with it.
#[test]
fn two_pictures_never_stand_side_by_side() {
    let mut s = scene(
        |job| {
            // The first tile of the second picture is slow.
            if job.surface.data.rgba()[0] == 60 && job.tile.0 == 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
            job.make()
        },
        None,
    );
    // Only the first tile shows.
    let other = picture(2, 9, 400);
    s.draw_from(&other, &picture(1, 50, 400), 90);
    s.settle(|_| {});
    let next = picture(1, 60, 400);
    // Begun before the scroll: the last one gets no second tile.
    s.draw_from(&other, &next, 90);
    s.draw(&next, 0);
    assert_eq!(s.model.shows(), [Some(50), None].into());
    s.settle(|m| {
        let shows = m.shows();
        assert!(
            !(shows.contains(&Some(50)) && shows.contains(&Some(60))),
            "{shows:?}"
        );
    });
    assert_eq!(s.model.shows(), [Some(60)].into());
}

/// One picture that never stops changing leaves another its turn, however
/// few the threads.
#[test]
fn every_picture_has_its_turn() {
    let (dir, files) = (dir("turns"), files());
    // Whichever way the lines are ordered.
    for (busy, still) in [(1, 2), (2, 1)] {
        let mut s = scene(Job::make, Some((files, &dir)));
        s.terminal.uploads_mut().one_thread();
        let still = picture(still, 9, 90);
        let start = Instant::now();
        for red in (100..250).cycle() {
            let busy = picture(busy, red, 90);
            s.draw_from(&busy, &still, 60);
            s.service();
            if s.model.shows().contains(&Some(9)) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "never its turn");
        }
    }
    files.remove_all();
}

/// A tile made ahead of time is never sent inline, nor made again and
/// again, when there is no file for it.
#[test]
fn what_is_made_ahead_goes_by_file_or_not_at_all() {
    let (dir, files) = (dir("full"), files());
    let mut s = scene(Job::make, Some((files, &dir)));
    let p = picture(1, 50, 2000);
    s.draw(&p, 0);
    std::fs::remove_dir_all(&dir).unwrap();
    s.settle(|_| {});
    assert_eq!(s.model.shows(), [Some(50)].into(), "what shows is inline");
    assert_eq!(s.model.came, 2);
}

/// Two images ready at once: the first is shown, and what it replaces can
/// go, before the second is begun.
#[test]
fn an_inline_image_is_shown_before_the_next() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let make: fn(&Job) -> Made = |job| {
        let made = job.make();
        MADE.fetch_add(1, Ordering::SeqCst);
        made
    };
    let mut s = scene(make, None);
    s.terminal.uploads_mut().write_for = Duration::MAX;
    s.draw(&picture(1, 50, 400), 0);
    s.service();
    while MADE.load(Ordering::SeqCst) < 2 {
        std::thread::yield_now();
    }
    // They are on the way from the threads.
    std::thread::sleep(Duration::from_millis(100));
    s.service();
    assert_eq!(s.model.came, 1);
}
