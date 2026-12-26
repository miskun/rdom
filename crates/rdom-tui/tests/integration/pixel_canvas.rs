//! `<canvas>` drawn in pixels (IMAGES phase 3): `canvas::set_pixels`.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::css_phase15::{by_id, doc, sheet};
use crate::image_placeholders::{Op, frame, freed, placed, sent};
use rdom_tui::render::{Style, Terminal, TestBackend};
use rdom_tui::runtime::builtins::canvas;
use rdom_tui::{App, ColorDepth, ImageSupport, PixelContext};

type Seen = Rc<RefCell<Vec<(u32, u32, bool)>>>;

/// A 4 × 2 cell `#c` whose pixels are red, its first one blue, in a 10 × 4
/// terminal of 14 × 34 pixel cells; and what each drawing was given.
fn app(css: &str) -> (App<TestBackend>, Seen) {
    let mut dom = doc(r#"<canvas id="c">none</canvas>"#);
    let c = by_id(&dom, "c");
    let seen = Seen::default();
    let log = seen.clone();
    canvas::set_pixels(&mut dom, c, move |_, px| {
        log.borrow_mut()
            .push((px.width(), px.height(), px.real_pixels()));
        px.fill([255, 0, 0, 255]);
        px.set(0, 0, [0, 0, 255, 255]);
        px.set(px.width(), 0, [9; 4]);
    });
    let mut backend = TestBackend::new(10, 4);
    backend.set_cell_pixels(14, 34);
    let css = format!("#c {{ width: 4; height: 2 }} {css}");
    let app = App::with_backend(dom, sheet(&css), Terminal::new(backend).unwrap())
        .unwrap()
        .with_image_support(ImageSupport::KittyPlaceholders);
    (app, seen)
}

/// The drawing gets the box's own pixels, and those are what is sent.
#[test]
fn a_canvas_is_drawn_at_the_terminals_pixels() {
    let (mut app, seen) = app("");
    let ops = frame(&mut app);
    assert_eq!(*seen.borrow(), [(56, 68, true)]);
    let Op::Send(_, size, cells, rgba) = &ops[0] else {
        panic!("{ops:?}")
    };
    assert_eq!((*size, *cells), ((56, 68), (4, 2)));
    assert_eq!(rgba[..8], [0, 0, 255, 255, 255, 0, 0, 255]);
    assert_eq!(
        rgba[56 * 4..][..4],
        [255, 0, 0, 255],
        "past the edge: nowhere"
    );
    assert_eq!(placed(&ops).len(), 8);
}

/// It is drawn again when told to, and when its size changes — not by
/// every frame.
#[test]
fn a_canvas_is_drawn_when_it_changed() {
    let (mut app, seen) = app("#c.wide { width: 6 }");
    let c = by_id(app.dom(), "c");
    let first = sent(&frame(&mut app));
    app.handle().request_redraw();
    assert_eq!(sent(&frame(&mut app)), []);
    assert_eq!(seen.borrow().len(), 1);

    canvas::redraw(app.dom_mut(), c);
    let ops = frame(&mut app);
    assert_eq!((seen.borrow().len(), sent(&ops).len()), (2, 1));
    assert_eq!(freed(&ops), first, "the old picture goes");
    let at = |f: fn(&Op) -> bool| ops.iter().position(f).unwrap();
    assert!(at(|o| matches!(o, Op::Send(..))) < at(|o| matches!(o, Op::Free(_))));

    app.dom_mut().set_attribute(c, "class", "wide").unwrap();
    frame(&mut app);
    assert_eq!(seen.borrow().last(), Some(&(84, 68, true)));

    // Same shape, twice as fine.
    app.terminal_mut().backend_mut().set_cell_pixels(28, 68);
    frame(&mut app);
    assert_eq!(seen.borrow().last(), Some(&(168, 136, true)));
    assert_eq!(seen.borrow().len(), 4);
}

/// Cells drawn with `set_paint` lie over the pixels: labels on a chart.
#[test]
fn cells_paint_over_the_pixels() {
    let (mut app, _) = app("");
    let c = by_id(app.dom(), "c");
    canvas::set_paint(app.dom_mut(), c, |_, ctx| {
        ctx.text(1, 0, "ab", Style::new())
    });
    let ops = frame(&mut app);
    let cells: Vec<_> = placed(&ops).into_keys().collect();
    assert_eq!(cells, [(0, 0), (0, 1), (1, 1), (2, 1), (3, 0), (3, 1)]);
    assert!(ops.contains(&Op::Text((1, 0), 'a')) && ops.contains(&Op::Text((2, 0), 'b')));
}

/// Elsewhere the same drawing shows as half blocks, and knows it will.
#[test]
fn other_terminals_get_half_blocks() {
    let (app, seen) = app("");
    let mut app = app.with_image_support(ImageSupport::HalfBlocks);
    let ops = frame(&mut app);
    assert_eq!(*seen.borrow(), [(56, 68, false)]);
    let halves = ops.iter().filter(|op| matches!(op, Op::Text(_, '▀')));
    assert_eq!((halves.count(), sent(&ops).len()), (8, 0));
}

/// With too few colors for a picture, and once the drawing is taken off,
/// the canvas shows its content (HTML's fallback).
#[test]
fn without_pixels_the_content_shows() {
    let shows = |ops: &[Op]| ops.contains(&Op::Text((0, 0), 'n'));
    let (app_, seen) = app("");
    let mut few = app_.with_color_depth(ColorDepth::Ansi16);
    assert!(shows(&frame(&mut few)) && seen.borrow().is_empty());

    let (mut app, _) = app("");
    let c = by_id(app.dom(), "c");
    frame(&mut app);
    assert!(canvas::has_pixels(app.dom(), c));
    canvas::clear_pixels(app.dom_mut(), c);
    let ops = frame(&mut app);
    assert!(shows(&ops) && freed(&ops).len() == 1);
    assert!(!canvas::has_pixels(app.dom(), c));
}

/// A canvas of any size a screen has is drawn in the screen's pixels; one
/// past 32 million is that much coarser, in the same shape.
#[test]
fn a_huge_canvas_is_drawn_coarser() {
    let (mut app, seen) = app("#c { width: 110; height: 45 }");
    app.terminal_mut().backend_mut().resize(110, 45);
    let ops = frame(&mut app);
    assert_eq!(seen.borrow()[0], (1540, 1530, true));
    let Op::Send(_, _, _, rgba) = &ops[0] else {
        panic!("nothing sent")
    };
    assert_eq!(rgba[..8], [0, 0, 255, 255, 255, 0, 0, 255]);

    let px = PixelContext::for_test(2000, 150);
    let (w, h) = (px.width(), px.height());
    assert!(w * h <= 32_000_000 && w * h > 31_900_000, "{w} x {h}");
    let shape = f64::from(w) / f64::from(h);
    assert!((shape - 16000.0 / 2400.0).abs() < 0.01, "{shape}");
}

/// Effects are on the pixels, as on an image's; only a `<canvas>` takes a
/// drawing; a clone starts blank.
#[test]
fn a_canvas_is_a_replaced_element_like_an_image() {
    let (mut app, seen) = app("#c { opacity: 0.5 }");
    let ops = frame(&mut app);
    let Op::Send(_, _, _, rgba) = &ops[0] else {
        panic!("{ops:?}")
    };
    assert_eq!(rgba[4..8], [255, 0, 0, 128]);
    assert_eq!(seen.borrow().len(), 1);
    let c = by_id(app.dom(), "c");
    let copy = app.dom_mut().clone_node(c, true);
    assert!(!canvas::has_pixels(app.dom(), copy));
    let div = app.dom_mut().create_element("div");
    canvas::set_pixels(app.dom_mut(), div, |_, _| {});
    assert!(!canvas::has_pixels(app.dom(), div));
}

/// Drawing code is tested without a terminal.
#[test]
fn a_drawing_can_be_tested_alone() {
    let mut px = PixelContext::for_test(3, 2);
    assert_eq!((px.width(), px.height()), (24, 32));
    assert_eq!((px.columns(), px.rows()), (3, 2));
    assert_eq!(px.get(23, 31), Some([0; 4]), "clear to begin with");
    px.set(23, 31, [1, 2, 3, 4]);
    assert_eq!(px.get(23, 31), Some([1, 2, 3, 4]));
    assert_eq!(px.get(24, 0), None);
    assert_eq!(px.rgba_mut().len(), 24 * 32 * 4);
}

/// What the drawing reads can change between two drawings.
#[test]
fn a_drawing_reads_the_apps_state() {
    let (mut app, _) = app("");
    let c = by_id(app.dom(), "c");
    let shade = Rc::new(Cell::new(10));
    let read = shade.clone();
    canvas::set_pixels(app.dom_mut(), c, move |_, px| {
        px.fill([read.get(), 0, 0, 255]);
    });
    let first = |ops: &[Op]| match &ops[0] {
        Op::Send(_, _, _, rgba) => rgba[0],
        op => panic!("{op:?}"),
    };
    assert_eq!(first(&frame(&mut app)), 10);
    shade.set(20);
    canvas::redraw(app.dom_mut(), c);
    assert_eq!(first(&frame(&mut app)), 20);
}

/// A canvas longer than one image can number is several: still pixels.
#[test]
fn a_long_canvas_is_drawn_in_pixels() {
    let (mut app, seen) = app("#c { height: 300 }");
    let ops = frame(&mut app);
    assert!(seen.borrow()[0].2);
    assert_eq!(sent(&ops).len(), 1, "the part that shows");
    assert!(!ops.contains(&Op::Text((0, 0), '▀')));
}

/// Told while it is hidden, it is drawn once it shows; a change of image
/// support on a running app draws it for the new one.
#[test]
fn a_hidden_canvas_is_drawn_when_it_shows() {
    let (mut app, seen) = app("#c.off { display: none }");
    let c = by_id(app.dom(), "c");
    frame(&mut app);
    app.dom_mut().set_attribute(c, "class", "off").unwrap();
    canvas::redraw(app.dom_mut(), c);
    frame(&mut app);
    assert_eq!(seen.borrow().len(), 1);
    app.dom_mut().set_attribute(c, "class", "").unwrap();
    assert_eq!(sent(&frame(&mut app)).len(), 1);
    assert_eq!(seen.borrow().len(), 2);

    let mut app = app.with_image_support(ImageSupport::HalfBlocks);
    frame(&mut app);
    assert_eq!(seen.borrow().last(), Some(&(56, 68, false)));
}

/// `redraw` repaints a canvas drawn in cells too.
#[test]
fn redraw_repaints_cells() {
    let (mut app, _) = app("");
    let c = by_id(app.dom(), "c");
    canvas::clear_pixels(app.dom_mut(), c);
    let letter = Rc::new(Cell::new('a'));
    let read = letter.clone();
    canvas::set_paint(app.dom_mut(), c, move |_, ctx| {
        ctx.set(0, 0, read.get(), Style::new());
    });
    frame(&mut app);
    letter.set('b');
    canvas::redraw(app.dom_mut(), c);
    assert_eq!(frame(&mut app), [Op::Text((0, 0), 'b')]);
}

/// `px.color` is the theme's, and a kept picture follows it: a new value
/// draws it again, a restyle that changes no color does not.
#[test]
fn a_pixel_drawing_follows_the_themes_colors() {
    let mut dom = doc(r#"<canvas id="c">none</canvas>"#);
    let c = by_id(&dom, "c");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    canvas::set_pixels(&mut dom, c, move |_, px| {
        let asked = [
            "var(--ok)",
            "rgb(1 2 3 / 50%)",
            "canvas",
            "canvastext",
            "nope",
        ];
        log.borrow_mut().push(asked.map(|a| px.color(a)));
    });
    let css = "#c { width: 4; height: 2; --ok: #010203 } #c.hot { --ok: #040506 } #c.calm { --step: 2; color: red }";
    let terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
    let mut app = App::with_backend(dom, sheet(css), terminal).unwrap();
    app.draw_if_dirty().unwrap();
    let rest = [
        Some([1, 2, 3, 128]),
        Some([0, 0, 0, 255]),
        Some([255, 255, 255, 255]),
        None,
    ];
    let with = |ok| [ok, rest[0], rest[1], rest[2], rest[3]];
    assert_eq!(*seen.borrow(), [with(Some([1, 2, 3, 255]))]);

    app.dom_mut().set_attribute(c, "class", "calm").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(seen.borrow().len(), 1, "none it asked for changed");

    app.dom_mut().set_attribute(c, "class", "hot").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(seen.borrow()[1..], [with(Some([4, 5, 6, 255]))]);
}
