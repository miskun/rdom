//! Pictures larger than one image of the kitty protocol, or than its few
//! million pixels (IMAGES 0.7.1): sent as tiles, sharp wherever they are
//! scrolled. A model of a terminal puts the tiles back together.
use std::collections::BTreeMap;

use crate::css_phase15::by_id;
use crate::image_placeholders::{Op, app, frame, freed, placed, sent};
use rdom_tui::render::TestBackend;
use rdom_tui::runtime::builtins::image::set_image;
use rdom_tui::{App, ImageData};

/// A picture whose every pixel says where it is.
fn mapped(w: u32, h: u32) -> ImageData {
    let rgba = (0..h).flat_map(|y| (0..w).flat_map(move |x| pixel(x, y)));
    ImageData::new(w, h, rgba.collect::<Vec<u8>>()).unwrap()
}

fn pixel(x: u32, y: u32) -> [u8; 4] {
    [x as u8, y as u8, ((x >> 8) << 4 | y >> 8) as u8, 255]
}

fn place_of([r, g, b, _]: [u8; 4]) -> (u32, u32) {
    let (r, g, b) = (u32::from(r), u32::from(g), u32::from(b));
    ((b >> 4) << 8 | r, (b & 15) << 8 | g)
}

/// The picture in a window of 60 × 30 cells of `cell` pixels.
fn window(picture: ImageData, cell: (u16, u16), css: &str) -> App<TestBackend> {
    let css = format!(
        "#p {{ position: relative; width: 60; height: 30; overflow: hidden }}
         #i {{ position: absolute; left: 0; top: 0; {css} }}"
    );
    let mut app = app(r#"<div id="p"><img id="i"></div>"#, &css);
    let backend = app.terminal_mut().backend_mut();
    backend.resize(60, 30);
    backend.set_cell_pixels(cell.0, cell.1);
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, picture);
    app
}

fn scroll(app: &mut App<TestBackend>, left: i32, top: i32) -> Vec<Op> {
    let i = by_id(app.dom(), "i");
    let style = format!("left: {}; top: {}", -left, -top);
    app.dom_mut().set_attribute(i, "style", &style).unwrap();
    frame(app)
}

/// An image as sent: its pixels across and down, its cells, the pixels.
type Sent = ((u32, u32), (u16, u16), Vec<u8>);

/// What a terminal holds and shows.
#[derive(Default)]
struct Screen {
    images: BTreeMap<u32, Sent>,
    cells: BTreeMap<(u16, u16), (u32, (usize, usize))>,
}

impl Screen {
    fn apply(&mut self, ops: &[Op]) {
        self.cells.extend(placed(ops));
        for op in ops {
            match op {
                Op::Send(id, size, cells, rgba) => {
                    self.images.insert(*id, (*size, *cells, rgba.clone()));
                }
                Op::Free(id) => {
                    self.images.remove(id);
                }
                _ => {}
            }
        }
    }

    /// The pixel `(dx, dy)` of a cell of `cell` pixels, or the ones around
    /// it with values past the cell.
    fn pixel(&self, at: (u16, u16), cell: (u32, u32), dx: i32, dy: i32) -> Option<[u8; 4]> {
        let (id, (row, column)) = self.cells[&at];
        let ((w, h), (columns, rows), rgba) = &self.images[&id];
        assert_eq!(
            (*w, *h),
            (u32::from(*columns) * cell.0, u32::from(*rows) * cell.1)
        );
        let x = u32::try_from(column as i32 * cell.0 as i32 + dx).ok()?;
        let y = u32::try_from(row as i32 * cell.1 as i32 + dy).ok()?;
        let i = ((y * w + x) * 4) as usize;
        (x < *w && y < *h).then(|| rgba[i..i + 4].try_into().unwrap())
    }
}

/// A picture of 310 × 60 cells, more than an image can number, shows its
/// own pixels wherever it is scrolled, those of the next cell around every
/// cell's edge too: a terminal that enlarges it blends with them, so no
/// seam shows between tiles.
#[test]
fn a_picture_of_any_size_shows_its_pixels() {
    let cell = (8, 16);
    let mut app = window(mapped(2480, 960), (8, 16), "");
    let mut screen = Screen::default();
    for (left, top) in [(0, 0), (90, 30), (250, 17), (0, 0)] {
        screen.apply(&scroll(&mut app, left, top));
        for y in 0..30u16 {
            for x in 0..60u16 {
                let from = (left as u32 + u32::from(x), top as u32 + u32::from(y));
                for (dx, dy) in [(0, 0), (7, 15), (3, 9), (-1, 5), (8, 5), (4, -1), (4, 16)] {
                    let (px, py) = (from.0 as i32 * 8 + dx, from.1 as i32 * 16 + dy);
                    let inside = (0..2480).contains(&px) && (0..960).contains(&py);
                    let expected = inside.then(|| pixel(px as u32, py as u32));
                    let shown = screen.pixel((x, y), cell, dx, dy);
                    assert_eq!(shown, expected, "{left},{top}: {x},{y} + {dx},{dy}");
                }
            }
        }
    }
}

/// Only what shows is sent; a tile next to what shows is kept, for the way
/// back; one further off is freed.
#[test]
fn tiles_come_and_go_with_scrolling() {
    let mut app = window(mapped(2480, 960), (8, 16), "");
    let first = sent(&scroll(&mut app, 0, 0));
    assert_eq!(first.len(), 1);
    let ops = scroll(&mut app, 1, 0);
    assert!(sent(&ops).is_empty() && freed(&ops).is_empty());
    let ops = scroll(&mut app, 100, 0);
    assert!(!sent(&ops).is_empty() && freed(&ops).is_empty());
    assert_eq!(sent(&scroll(&mut app, 0, 0)), [], "kept");
    let ops = scroll(&mut app, 250, 0);
    let gone = freed(&ops);
    assert!(first.iter().all(|id| gone.contains(id)), "{gone:?}");
}

/// The pixels sent are the screen's, however many the box has: no box is
/// too large to be sharp.
#[test]
fn a_large_box_is_as_sharp_as_the_screen() {
    let mut app = window(mapped(1700, 1600), (28, 68), "width: 60; height: 23");
    let ops = frame(&mut app);
    let mut seen = 0;
    for op in &ops {
        if let Op::Send(_, (w, h), (columns, rows), _) = op {
            assert_eq!((*w, *h), (u32::from(*columns) * 28, u32::from(*rows) * 68));
            seen += w * h;
        }
    }
    assert!(seen >= 60 * 28 * 23 * 68, "{seen}");
    assert_eq!(placed(&ops).len(), 60 * 23);
}

/// Where the screen is finer than the picture, the picture's own pixels are
/// sent, none blended with the next.
#[test]
fn an_enlarged_picture_keeps_its_pixels() {
    let mut app = window(mapped(2480, 960), (14, 34), "");
    let mut images = Vec::new();
    for left in [0, 250] {
        images.extend(scroll(&mut app, left, 25));
    }
    let mut checked = 0;
    for op in &images {
        let Op::Send(_, (w, h), _, rgba) = op else {
            continue;
        };
        let px = |x: u32, y: u32| -> [u8; 4] {
            rgba[((y * w + x) * 4) as usize..][..4].try_into().unwrap()
        };
        let solid = |x: u32, y: u32| px(x, y)[3] == 255;
        for y in (1..h - 1).filter(|&y| solid(w / 2, y) && solid(w / 2, y - 1)) {
            let (x0, y0) = place_of(px(1, y));
            for x in (1..w - 1).filter(|&x| solid(x, y)) {
                assert_eq!(place_of(px(x, y)), (x0 + x - 1, y0));
            }
            assert_eq!(place_of(px(1, y - 1)).1 + 1, y0);
            checked += 1;
        }
    }
    assert!(checked > 500, "{checked} rows");
}

/// A program that draws the frame itself gets the same pixels.
#[test]
fn a_large_pictures_cells_can_be_read() {
    let mut app = window(mapped(2480, 960), (8, 16), "");
    scroll(&mut app, 90, 30);
    let mut cells = 0;
    app.terminal().for_each_image_cell((8, 16), |c| {
        let (x, y) = (u32::from(c.x) + 90, u32::from(c.y) + 30);
        assert_eq!(c.rgba[..4], pixel(x * 8, y * 16));
        assert_eq!(c.rgba[c.rgba.len() - 4..], pixel(x * 8 + 7, y * 16 + 15));
        cells += 1;
    });
    assert_eq!(cells, 60 * 30);
}
