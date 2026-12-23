//! What a loaded picture keeps in memory (`IMG-MEMORY-1`): its file and a
//! small copy, and all its pixels only while it shows large — and it looks
//! the same as one that keeps them.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rdom_core::NodeId;

use crate::TuiDom;
use crate::render::graphics::ImageSupport;
use crate::render::{Color, Terminal, TestBackend};
use crate::runtime::app::App;
use crate::runtime::builtins::image::{DECODED, ImageData, image, set_image};
use crate::runtime::image_loader::LoadedImage;
use crate::style::Stylesheet;

const SIZE: (u32, u32) = (2400, 1600);
/// All its pixels.
const ALL: usize = 2400 * 1600 * 4;

/// How often a picture is decoded again is counted process-wide.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stripes and slopes: some of it sharp, all of it small as a file.
fn pixels() -> Vec<u8> {
    let px = |x: u32, y: u32| {
        let stripe = if (x / 40 + y / 60).is_multiple_of(2) {
            200
        } else {
            30
        };
        [stripe, (x / 10) as u8, (y / 7) as u8, 255]
    };
    let rows = (0..SIZE.1).flat_map(|y| (0..SIZE.0).flat_map(move |x| px(x, y)));
    rows.collect()
}

fn png() -> &'static [u8] {
    static PNG: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    PNG.get_or_init(|| {
        let all = image::RgbaImage::from_raw(SIZE.0, SIZE.1, pixels()).unwrap();
        let mut out = Cursor::new(Vec::new());
        all.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    })
}

/// `<img src="big:">`s, `n` of them, styled `css`, on a terminal of 300 ×
/// 120 cells that shows their pixels.
fn app(n: usize, css: &str) -> (App<TestBackend>, Vec<NodeId>) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let markup: String = (0..n)
        .map(|i| format!(r#"<img id="i{i}" src="big:{i}">"#))
        .collect();
    rdom_parser::parse_into(&mut dom, &markup, root).unwrap();
    let ids = (0..n)
        .map(|i| dom.get_element_by_id(&format!("i{i}")).unwrap())
        .collect();
    let sheet = rdom_css::parse(&format!("img {{ display: block }} {css}"));
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    let terminal = Terminal::new(TestBackend::new(300, 120)).unwrap();
    let app = App::with_backend(dom, Stylesheet::new(), terminal)
        .unwrap()
        .with_image_support(ImageSupport::KittyPlaceholders)
        .with_virtual_clock()
        .with_image_loader(|_: &str| Ok(LoadedImage::Encoded(png().to_vec())));
    let mut app = app;
    app.push_stylesheet(sheet.stylesheet);
    app.advance(0).unwrap();
    (app, ids)
}

fn held(app: &App<TestBackend>, img: NodeId) -> usize {
    image(app.dom(), img).unwrap().bytes_held()
}

/// The pixels each cell shows, and its half blocks.
type Shown = (Vec<Vec<u8>>, Vec<(Color, Color)>);

fn shown(app: &App<TestBackend>) -> Shown {
    let mut cells = Vec::new();
    app.terminal()
        .for_each_image_cell((8, 16), |c| cells.push(c.rgba.to_vec()));
    let halves = app.terminal().buffer().content.iter();
    (cells, halves.map(|c| (c.fg, c.bg)).collect())
}

/// What the same picture shows with all its pixels in memory.
fn expected(css: &str) -> Shown {
    let (mut app, ids) = app(1, css);
    let whole = ImageData::new(SIZE.0, SIZE.1, pixels()).unwrap();
    set_image(app.dom_mut(), ids[0], whole);
    app.advance(0).unwrap();
    assert_eq!(held(&app, ids[0]), ALL);
    shown(&app)
}

fn close(a: &Shown, b: &Shown) {
    assert!(a.0 == b.0, "the pixels are the same");
    let far = |a: Color, b: Color| match (a, b) {
        (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => [(r, x), (g, y), (b, z)]
            .iter()
            .any(|(p, q)| p.abs_diff(*q) > 1),
        _ => a != b,
    };
    let mut cells = a.1.iter().zip(&b.1);
    let odd = cells.find(|(a, b)| far(a.0, b.0) || far(a.1, b.1));
    assert_eq!(odd, None, "nor can the half blocks be told apart");
}

#[test]
fn a_picture_shown_small_goes_without_its_pixels() {
    let _alone = alone();
    let css = "img { width: 30; height: 10 }";
    let (app, ids) = app(2, css);
    for &i in &ids {
        assert!(held(&app, i) < ALL / 4, "{} of {ALL}", held(&app, i));
    }
    let (one, _) = self::app(1, css);
    close(&shown(&one), &expected(css));
}

/// Grown to its own size it has all its pixels, sharp; small again, it lets
/// them go.
#[test]
fn a_picture_that_grows_gets_its_pixels_back() {
    let _alone = alone();
    let css = "img { width: 30; height: 10 }";
    let (mut app, ids) = app(1, css);
    let size = |app: &mut App<TestBackend>, style: &str| {
        app.dom_mut().set_attribute(ids[0], "style", style).unwrap();
        app.advance(0).unwrap();
        held(app, ids[0])
    };
    assert!(size(&mut app, "width: 300; height: 100") >= ALL);
    close(&shown(&app), &expected("img { width: 300; height: 100 }"));
    assert!(size(&mut app, "width: 40; height: 20") < ALL / 4);
    // Asked for by the app, they are its to keep.
    let data = image(app.dom(), ids[0]).unwrap().clone();
    assert!(data.rgba() == pixels());
    assert!(size(&mut app, "width: 41; height: 20") >= ALL);
}

/// Scrolled away, sent again, or drawn with an effect, a thumbnail does not
/// decode its picture again.
#[test]
fn a_thumbnail_is_decoded_once() {
    let _alone = alone();
    let css = "img { width: 30; height: 10 }";
    let (mut app, ids) = app(1, css);
    let before = DECODED.load(Ordering::SeqCst);
    for style in [
        "display: none",
        "",
        "opacity: 0.5",
        "margin-left: 280",
        "margin-left: 3",
    ] {
        app.dom_mut().set_attribute(ids[0], "style", style).unwrap();
        app.advance(0).unwrap();
        app.terminal_mut().queue_full_redraw();
        app.advance(0).unwrap();
    }
    assert_eq!(DECODED.load(Ordering::SeqCst), before);
}

/// In the background, the pixels stay until its tiles are made of them.
#[test]
fn the_pixels_stay_until_the_tiles_are_made() {
    let _alone = alone();
    let (mut app, ids) = app(1, "img { display: none }");
    assert!(held(&app, ids[0]) < ALL / 4);
    app.terminal_mut()
        .uploads_mut()
        .in_background(Arc::new(|| {}));
    let before = DECODED.load(Ordering::SeqCst);
    // Two tiles, too large for the frame to make.
    let style = "display: block; width: 120; height: 40";
    app.dom_mut().set_attribute(ids[0], "style", style).unwrap();
    app.advance(0).unwrap();
    let start = std::time::Instant::now();
    while !app.terminal_mut().uploads_mut().is_settled() {
        app.terminal_mut().service_images().unwrap();
        app.release_pictures();
        assert!(start.elapsed().as_secs() < 60);
    }
    app.release_pictures();
    assert_eq!(DECODED.load(Ordering::SeqCst), before + 1);
    assert!(held(&app, ids[0]) < ALL / 4);
}

/// While a thread decodes a picture, the app asks about it, and lets its
/// pixels go, without waiting for that.
#[test]
fn a_decode_on_a_thread_does_not_hold_up_the_app() {
    use std::sync::mpsc::channel;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;
    /// Whether the decode has begun, and may end.
    static GATE: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());
    const SIDE: u32 = 2048;
    fn decode(_: &[u8]) -> Option<Arc<[u8]>> {
        let mut state = GATE.0.lock().unwrap();
        state.0 = true;
        GATE.1.notify_all();
        while !state.1 {
            state = GATE.1.wait(state).unwrap();
        }
        Some(vec![9; (SIDE * SIDE * 4) as usize].into())
    }
    let _alone = alone();
    let whole = ImageData::new(SIDE, SIDE, vec![9; (SIDE * SIDE * 4) as usize]).unwrap();
    let data = whole.loaded_from(vec![0], decode);
    data.release();
    let maker = std::thread::spawn({
        let data = data.clone();
        move || data.all().len()
    });
    let mut state = GATE.0.lock().unwrap();
    while !state.0 {
        state = GATE.1.wait(state).unwrap();
    }
    drop(state);
    let (send, answer) = channel();
    let asked = data.clone();
    std::thread::spawn(move || {
        let answers = (asked.is_ready(), asked.holds_pixels());
        asked.release();
        send.send(answers).unwrap();
    });
    let answers = answer.recv_timeout(Duration::from_secs(5));
    GATE.0.lock().unwrap().1 = true;
    GATE.1.notify_all();
    assert_eq!(maker.join().unwrap(), (SIDE * SIDE * 4) as usize);
    assert_eq!(answers, Ok((false, false)));
    assert!(data.is_ready(), "what was asked for is there");
}
