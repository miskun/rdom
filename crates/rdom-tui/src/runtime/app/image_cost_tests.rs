//! What a picture costs an `App` (IMAGES 0.7.1): each part of it is
//! averaged to half blocks once, however it is scrolled, and new pixels of
//! the same size are only painted.

use crate::TuiDom;
use crate::render::pixels::SAMPLED;
use crate::render::{Terminal, TestBackend};
use crate::runtime::app::App;
use crate::runtime::builtins::canvas;
use crate::runtime::builtins::image::{ImageData, set_image};
use crate::style::Stylesheet;

fn picture(w: u32, h: u32, red: u8) -> ImageData {
    let rgba = (0..w * h).flat_map(|i| [red, i as u8, (i / w) as u8, 255]);
    ImageData::new(w, h, rgba.collect::<Vec<u8>>()).unwrap()
}

/// A picture of 200 × 100 cells in a window of 60 × 20.
fn app() -> App<TestBackend> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let markup = r#"<div id="p"><img id="i"></div><canvas id="c"></canvas>"#;
    rdom_parser::parse_into(&mut dom, markup, root).unwrap();
    let sheet = rdom_css::parse(
        "#p { position: relative; overflow: hidden; width: 60; height: 20 }
         #i { position: absolute; left: 0; top: 0 }
         #c { width: 4; height: 2 }",
    );
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    let i = dom.get_element_by_id("i").unwrap();
    set_image(&mut dom, i, picture(1600, 1600, 1));
    let terminal = Terminal::new(TestBackend::new(60, 24)).unwrap();
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal).unwrap();
    app.push_stylesheet(sheet.stylesheet);
    app
}

/// Draw a frame; how many cells were averaged for it.
fn frame(app: &mut App<TestBackend>) -> usize {
    SAMPLED.with(|n| n.set(0));
    app.advance(0).unwrap();
    SAMPLED.with(std::cell::Cell::get)
}

fn scroll(app: &mut App<TestBackend>, left: i32, top: i32) -> usize {
    let i = app.dom().get_element_by_id("i").unwrap();
    let style = format!("left: {}; top: {}", -left, -top);
    app.dom_mut().set_attribute(i, "style", &style).unwrap();
    frame(app)
}

#[test]
fn a_part_is_averaged_once_however_it_is_scrolled() {
    let mut app = app();
    let first = frame(&mut app);
    assert!((1200..=4 * 1200).contains(&first), "{first}");
    // Back and forth over 100 × 40 cells, twice.
    let mut all = first;
    for _ in 0..2 {
        for step in (0..=40).chain((0..40).rev()) {
            all += scroll(&mut app, step, step / 2);
        }
    }
    assert!(all <= 2 * 100 * 40, "{all}");
    // It is what it is drawn there at once.
    let cells = |app: &App<TestBackend>| {
        let cells = app.terminal().buffer().content.iter();
        let cells = cells.map(|c| (c.symbol().to_string(), c.fg, c.bg));
        cells.collect::<Vec<_>>()
    };
    for (left, top) in [(0, 0), (37, 9), (130, 70)] {
        scroll(&mut app, left, top);
        let mut fresh = self::app();
        scroll(&mut fresh, left, top);
        assert!(cells(&app) == cells(&fresh), "{left}, {top}");
    }
}

/// Parts scrolled away are let go in the end.
#[test]
fn the_parts_kept_are_bounded() {
    let mut app = app();
    let i = app.dom().get_element_by_id("i").unwrap();
    set_image(app.dom_mut(), i, picture(8 * 9000, 16, 1));
    for left in (0..8900).step_by(50) {
        scroll(&mut app, left, 0);
    }
    let ext = app.dom().node(i).ext().unwrap();
    let kept = ext.image.as_ref().unwrap().rendered.borrow();
    let kept = kept.as_ref().unwrap().cells_kept();
    assert!(kept < 5000, "{kept}");
}

#[test]
fn new_pixels_of_the_same_size_are_only_painted() {
    let mut app = app();
    let c = app.dom().get_element_by_id("c").unwrap();
    canvas::set_pixels(app.dom_mut(), c, |_, px| px.fill([9, 9, 9, 255]));
    frame(&mut app);
    let i = app.dom().get_element_by_id("i").unwrap();
    let mut change = |change: &dyn Fn(&mut TuiDom)| {
        app.take_frame_stats();
        let before = app.terminal().buffer().clone();
        change(app.dom_mut());
        app.advance(0).unwrap();
        let stats = app.take_frame_stats();
        let changed = before.diff_iter(app.terminal().buffer()).next().is_some();
        let work = stats.layouts + stats.subtree_cascades + stats.full_cascades;
        (work > 0, stats.paints, changed)
    };
    let same = change(&|dom| set_image(dom, i, picture(1600, 1600, 200)));
    assert_eq!(same, (false, 1, true));
    let drawn = change(&|dom| canvas::redraw(dom, c));
    assert_eq!((drawn.0, drawn.1), (false, 1));
    let other = change(&|dom| set_image(dom, i, picture(1600, 800, 200)));
    assert_eq!(other, (true, 1, true));
}
