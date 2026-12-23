//! Images as real pixels (IMAGES phase 2): the kitty graphics protocol's
//! Unicode placeholders, read back from the bytes an `App` writes.
use std::collections::BTreeMap;

use crate::css_phase15::{by_id, doc, sheet};
use rdom_tui::render::{Terminal, TestBackend};
use rdom_tui::runtime::builtins::image::{clear_image, set_image};
use rdom_tui::{App, ColorDepth, ImageData, ImageSupport, TuiDom};

/// Four colors, one a quarter: red, green over blue, white.
fn quarters(w: u32, h: u32) -> ImageData {
    let px = |x: u32, y: u32| match (x * 2 < w, y * 2 < h) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        (false, false) => [255, 255, 255, 255],
    };
    let rgba: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).flat_map(move |x| px(x, y)))
        .collect();
    ImageData::new(w, h, rgba).unwrap()
}

/// `markup`, `#i` a 4 × 2 cell image, in a 10 × 4 terminal that draws
/// placeholders.
pub(crate) fn app(markup: &str, css: &str) -> App<TestBackend> {
    let mut dom: TuiDom = doc(markup);
    let i = by_id(&dom, "i");
    set_image(&mut dom, i, quarters(32, 32));
    let terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
    App::with_backend(dom, sheet(css), terminal)
        .unwrap()
        .with_image_support(ImageSupport::KittyPlaceholders)
}

/// What one frame wrote, in order.
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Op {
    /// An image sent: id, pixel size, cells, its RGBA.
    Send(u32, (u32, u32), (u16, u16), Vec<u8>),
    Free(u32),
    /// A placeholder: the cell, the image's id, its row and column there.
    Place((u16, u16), u32, (usize, usize)),
    /// Any other glyph.
    Text((u16, u16), char),
}

/// Draw a frame and read it back.
pub(crate) fn frame(app: &mut App<TestBackend>) -> Vec<Op> {
    use rdom_tui::render::Backend;
    app.terminal_mut().backend_mut().clear_bytes();
    // The reader starts each frame with no color set.
    app.terminal_mut().backend_mut().reset_style_cache();
    app.draw_if_dirty().unwrap();
    read(std::str::from_utf8(app.terminal().backend().bytes()).unwrap())
}

fn unbase64(s: &str) -> Vec<u8> {
    let v = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let bytes: Vec<u8> = s.bytes().filter(|&c| c != b'=').collect();
    let mut out = Vec::new();
    for g in bytes.chunks(4) {
        let n = g.iter().fold(0u32, |n, &c| n << 6 | u32::from(v(c))) << (6 * (4 - g.len()));
        out.extend_from_slice(&n.to_be_bytes()[1..g.len()]);
    }
    out
}

/// A payload as RGBA: it may be compressed, and an opaque image is sent
/// without alpha.
fn rgba(data: &str, rgb: bool, zlib: bool) -> Vec<u8> {
    let bytes = match zlib {
        true => miniz_oxide::inflate::decompress_to_vec_zlib(&unbase64(data)).unwrap(),
        false => unbase64(data),
    };
    match rgb {
        true => bytes
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        false => bytes,
    }
}

/// kitty's marks in order, read off the table the crate prints from.
fn marks() -> &'static [char] {
    static MARKS: std::sync::OnceLock<Vec<char>> = std::sync::OnceLock::new();
    MARKS.get_or_init(|| {
        let table = include_str!("../../src/render/graphics/marks.rs");
        let code = |s: &str| u32::from_str_radix(s.split_once('}')?.0, 16).ok();
        table
            .split("'\\u{")
            .skip(1)
            .filter_map(|s| char::from_u32(code(s)?))
            .collect()
    })
}

fn read(text: &str) -> Vec<Op> {
    let mut ops = Vec::new();
    let (mut at, mut fg) = ((0u16, 0u16), 0u32);
    let (mut data, mut rgb, mut zlib) = (String::new(), false, false);
    let mut sending = (0, (0, 0));
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(apc) = rest.strip_prefix("\x1b_G") {
            let (body, after) = apc.split_once("\x1b\\").unwrap();
            rest = after;
            let (keys, payload) = body.split_once(';').unwrap_or((body, ""));
            let keys: BTreeMap<&str, &str> = keys
                .split(',')
                .map(|k| k.split_once('=').unwrap())
                .collect();
            assert_eq!(keys["q"], "2", "no replies: {body:.60}");
            let n = |k: &str| keys[k].parse::<u32>().unwrap();
            match keys.get("a") {
                Some(&"t") => {
                    sending = (n("i"), (n("s"), n("v")));
                    rgb = keys["f"] == "24";
                    zlib = keys.get("o") == Some(&"z");
                }
                Some(&"p") => {
                    assert_eq!((keys["U"], n("i")), ("1", sending.0));
                    let cells = (n("c") as u16, n("r") as u16);
                    ops.push(Op::Send(
                        sending.0,
                        sending.1,
                        cells,
                        rgba(&data, rgb, zlib),
                    ));
                    data.clear();
                }
                Some(&"d") => {
                    assert_eq!(keys["d"], "I");
                    ops.push(Op::Free(n("i")));
                }
                _ => {}
            }
            data.push_str(payload);
        } else if let Some(csi) = rest.strip_prefix("\x1b[") {
            let end = csi.find(|c: char| c.is_ascii_alphabetic()).unwrap();
            let args = &csi[..end];
            let nums: Vec<u32> = args
                .split([';', ':'])
                .filter_map(|n| n.parse().ok())
                .collect();
            match &csi[end..=end] {
                "H" => at = (nums[1] as u16 - 1, nums[0] as u16 - 1),
                "m" => {
                    if let Some(i) = nums.windows(2).position(|w| w == [38, 2]) {
                        fg = nums[i + 2] << 16 | nums[i + 3] << 8 | nums[i + 4];
                    }
                }
                _ => {}
            }
            rest = &csi[end + 1..];
        } else {
            rest = &rest[c.len_utf8()..];
            if c == '\u{10EEEE}' {
                let mut after = rest.chars();
                let mut n = || {
                    let m = after.next().unwrap();
                    marks().iter().position(|&x| x == m).expect("a mark")
                };
                let part = (n(), n());
                rest = after.as_str();
                ops.push(Op::Place(at, fg, part));
            } else {
                ops.push(Op::Text(at, c));
            }
            at.0 += 1;
        }
    }
    ops
}

pub(crate) fn sent(ops: &[Op]) -> Vec<u32> {
    let id = |op: &Op| match op {
        Op::Send(id, ..) => Some(*id),
        _ => None,
    };
    ops.iter().filter_map(id).collect()
}

pub(crate) fn freed(ops: &[Op]) -> Vec<u32> {
    let id = |op: &Op| match op {
        Op::Free(id) => Some(*id),
        _ => None,
    };
    ops.iter().filter_map(id).collect()
}

pub(crate) fn placed(ops: &[Op]) -> BTreeMap<(u16, u16), (u32, (usize, usize))> {
    let cell = |op: &Op| match op {
        Op::Place(at, id, part) => Some((*at, (*id, *part))),
        _ => None,
    };
    ops.iter().filter_map(cell).collect()
}

/// The image is sent whole, in the shape of its cells, then shown by a
/// placeholder a cell; a later frame sends nothing.
#[test]
fn an_image_is_sent_once_and_placed_by_cell() {
    let mut app = app(r#"<img id="i"><b id="b">x</b>"#, "");
    let ops = frame(&mut app);
    let Op::Send(id, size, cells, rgba) = &ops[0] else {
        panic!("sent before any cell: {ops:?}")
    };
    assert_eq!((*size, *cells), ((32, 32), (4, 2)), "8 x 16 pixels a cell");
    assert_eq!(rgba, quarters(32, 32).rgba());
    let expected: BTreeMap<_, _> = (0..2u16)
        .flat_map(|y| (0..4u16).map(move |x| ((x, y), (y as usize, x as usize))))
        .map(|(at, part)| (at, (*id, part)))
        .collect();
    assert_eq!(placed(&ops), expected);
    let b = by_id(app.dom(), "b");
    app.dom_mut()
        .set_attribute(b, "style", "color: red")
        .unwrap();
    let ops = frame(&mut app);
    assert!(sent(&ops).is_empty() && freed(&ops).is_empty() && placed(&ops).is_empty());
}

/// Clipped and scrolled, the cells name the parts that show, of the same
/// image.
#[test]
fn a_moved_image_is_not_sent_again() {
    let css = "#p { position: relative; width: 3; height: 1; overflow: hidden }
               #i { position: absolute; left: 0; top: 0 }";
    let mut app = app(r#"<div id="p"><img id="i"></div>"#, css);
    let ops = frame(&mut app);
    let id = sent(&ops)[0];
    let parts = |ops: &[Op]| placed(ops).into_values().collect::<Vec<_>>();
    assert_eq!(parts(&ops), [(id, (0, 0)), (id, (0, 1)), (id, (0, 2))]);
    let i = by_id(app.dom(), "i");
    app.dom_mut()
        .set_attribute(i, "style", "left: -1; top: -1")
        .unwrap();
    let ops = frame(&mut app);
    assert!(sent(&ops).is_empty() && freed(&ops).is_empty());
    assert_eq!(parts(&ops), [(id, (1, 1)), (id, (1, 2)), (id, (1, 3))]);
}

/// Text above an image takes its cells and no others; gone, they show the
/// image again.
#[test]
fn text_above_replaces_its_cells() {
    let css = "#t { position: absolute; left: 1; top: 0 }";
    let mut app = app(r#"<img id="i"><b id="t">hi</b>"#, css);
    let ops = frame(&mut app);
    assert_eq!(placed(&ops).len(), 6);
    assert!(ops.contains(&Op::Text((1, 0), 'h')) && ops.contains(&Op::Text((2, 0), 'i')));
    let t = by_id(app.dom(), "t");
    let parent = app.dom().node(t).parent_node().unwrap().id();
    app.dom_mut().remove_child(parent, t).unwrap();
    let ops = frame(&mut app);
    assert_eq!(
        placed(&ops).into_keys().collect::<Vec<_>>(),
        [(1, 0), (2, 0)]
    );
    assert!(sent(&ops).is_empty());
}

/// New pixels are a new image: sent before the cells switch, the old one
/// freed after; and an image no longer shown is freed.
#[test]
fn a_changed_or_hidden_image_is_freed_after_the_cells() {
    let mut app = app(r#"<img id="i">"#, "");
    let old = sent(&frame(&mut app))[0];
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, quarters(32, 32));
    let ops = frame(&mut app);
    let new = sent(&ops)[0];
    assert_ne!(new, old);
    assert!(matches!(ops[0], Op::Send(..)));
    assert_eq!(ops.last(), Some(&Op::Free(old)));
    assert_eq!(placed(&ops).len(), 8);
    clear_image(app.dom_mut(), i);
    let ops = frame(&mut app);
    assert_eq!((sent(&ops), freed(&ops)), (vec![], vec![new]));
    assert_eq!(ops.last(), Some(&Op::Free(new)));
}

/// A frame drawn whole (a resize, a resume) sends the images again: what
/// cleared the screen may have dropped them.
#[test]
fn a_whole_redraw_sends_the_images_again() {
    let mut app = app(r#"<img id="i">"#, "");
    let id = sent(&frame(&mut app))[0];
    app.terminal_mut().backend_mut().resize(9, 4);
    app.handle_event(crossterm::event::Event::Resize(9, 4));
    let ops = frame(&mut app);
    assert_eq!(freed(&ops), [id]);
    assert_eq!(sent(&ops), [id]);
    assert_eq!(placed(&ops).len(), 8);
}

/// Two boxes, two images, each with its own cells — one element's pixels
/// at another size too.
#[test]
fn images_side_by_side_do_not_mix() {
    let mut app = app(r#"<img id="i"><img id="j">"#, "#j { width: 2 }");
    let j = by_id(app.dom(), "j");
    set_image(app.dom_mut(), j, quarters(32, 32));
    let ops = frame(&mut app);
    let ids = sent(&ops);
    assert_eq!(ids.len(), 2);
    let of = |id: u32| placed(&ops).values().filter(|p| p.0 == id).count();
    assert_eq!((of(ids[0]), of(ids[1])), (8, 2));
}

/// Only cells the picture is in are sent: `object-fit` leaves the others
/// plain. In a cell it covers in part, the rest is transparent.
#[test]
fn cells_beside_the_picture_are_not_sent() {
    let css = "#i { width: 9; height: 2; object-fit: contain }";
    let mut app = app(r#"<img id="i">"#, css);
    let ops = frame(&mut app);
    let Op::Send(id, size, cells, rgba) = &ops[0] else {
        panic!("{ops:?}")
    };
    // Drawn from column 2.5 to 6.5.
    assert_eq!((*size, *cells), ((40, 32), (5, 2)));
    let at = |x: usize, y: usize| &rgba[(y * 40 + x) * 4..][..4];
    assert_eq!(at(3, 0), [0, 0, 0, 0]);
    assert_eq!(at(4, 0), [255, 0, 0, 255]);
    assert_eq!(at(35, 31), [255, 255, 255, 255]);
    assert_eq!(at(36, 0), [0, 0, 0, 0]);
    let expected: BTreeMap<_, _> = (0..2u16)
        .flat_map(|y| (0..5u16).map(move |x| ((x + 2, y), (y as usize, x as usize))))
        .map(|(at, part)| (at, (*id, part)))
        .collect();
    assert_eq!(placed(&ops), expected);
}

/// The pixels sent in `ops`, one image's: a function of the position.
fn pixels_of(ops: &[Op]) -> impl Fn(u32, u32) -> [u8; 4] {
    let sends: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            Op::Send(_, (w, _), _, rgba) => Some((*w, rgba.clone())),
            _ => None,
        })
        .collect();
    let [(w, rgba)] = sends.try_into().expect("one image sent");
    move |x, y| rgba[((y * w + x) * 4) as usize..][..4].try_into().unwrap()
}

/// `opacity` and `filter` are drawn on the pixels, which are sent as they
/// then are — once.
#[test]
fn effects_are_drawn_on_the_pixels() {
    for (css, red) in [
        ("opacity: 0.5", [255, 0, 0, 128]),
        ("filter: opacity(0.5)", [255, 0, 0, 128]),
        ("filter: invert(1)", [0, 255, 255, 255]),
        ("filter: invert(1); opacity: 0.2", [0, 255, 255, 51]),
    ] {
        let mut app = app(r#"<img id="i">"#, &format!("#i {{ {css} }}"));
        let ops = frame(&mut app);
        assert_eq!(pixels_of(&ops)(0, 0), red, "{css}");
        assert_eq!(placed(&ops).len(), 8, "{css}");
        app.handle().request_redraw();
        assert_eq!(sent(&frame(&mut app)), [], "{css}: sent once");
    }
}

/// CSS Pseudo-Elements 4 §3: a selected picture is tinted, half with an
/// opaque `::selection` background, and stays real pixels.
#[test]
fn a_selected_image_is_tinted() {
    use rdom_tui::core_api::{Position, Selection};
    let markup = r#"<p id="p">a<img id="i">b</p>"#;
    let run = |css: &str, whole: bool| {
        let mut app = app(markup, css);
        let before = frame(&mut app);
        assert_eq!(pixels_of(&before)(0, 0), [255, 0, 0, 255], "{css}");
        let p = by_id(app.dom(), "p");
        let end = if whole { 3 } else { 1 };
        app.dom_mut().set_selection(Some(Selection::new(
            Position::new(p, 0),
            Position::new(p, end),
        )));
        (frame(&mut app), app)
    };
    let blue = "::selection { background-color: blue }";
    let (ops, mut app) = run(blue, true);
    assert_eq!(pixels_of(&ops)(0, 0), [128, 0, 128, 255]);
    assert_eq!(pixels_of(&ops)(0, 31), [0, 0, 255, 255]);
    assert_eq!(placed(&ops).len(), 8);
    // Its pixels are there again once it is not selected.
    app.dom_mut().set_selection(None);
    assert_eq!(pixels_of(&frame(&mut app))(0, 0), [255, 0, 0, 255]);

    let weak = "::selection { background-color: rgb(0 0 255 / 20%) }";
    assert_eq!(pixels_of(&run(weak, true).0)(0, 0), [204, 0, 51, 255]);
    let part = "#i::selection { background-color: lime }";
    assert_eq!(pixels_of(&run(part, true).0)(0, 0), [128, 128, 0, 255]);
    // Outside the selection, or not to be selected.
    assert_eq!(sent(&run(blue, false).0), []);
    let none = format!("{blue} #i {{ user-select: none }}");
    assert_eq!(sent(&run(&none, true).0), []);
    let clear = "::selection { background-color: transparent }";
    assert_eq!(sent(&run(clear, true).0), []);
}

/// A translucent fill of the color behind the picture covers it all the
/// same: a dialog's black backdrop on a black page.
#[test]
fn a_cover_of_the_background_color_is_half_blocks() {
    let markup = r#"<img id="i"><div id="o"></div>"#;
    let css = "body { background-color: black }
        #o { position: absolute; top: 0; left: 0; width: 10; height: 4; background-color: rgb(0 0 0 / 50%) }";
    let ops = frame(&mut app(markup, css));
    assert!(placed(&ops).is_empty());
}

/// The effects of the boxes around the image run on it too, inmost first.
#[test]
fn effects_nest() {
    let markup = r#"<div id="o"><div id="p"><img id="i"></div></div>"#;
    let css = "#o { filter: invert(1) } #p { opacity: 0.5 } #i { opacity: 0.5 }";
    let ops = frame(&mut app(markup, css));
    assert_eq!(pixels_of(&ops)(0, 0), [0, 255, 255, 64]);
    assert_eq!(placed(&ops).len(), 8);
}

/// Left half red, right half clear.
fn half_clear() -> ImageData {
    let rgba: Vec<u8> = (0..32 * 32)
        .flat_map(|p| [255u8, 0, 0, if p % 32 < 16 { 255 } else { 0 }])
        .collect();
    ImageData::new(32, 32, rgba).unwrap()
}

/// A translucent group fades its background with the image on it: the
/// clear pixels show the group's background, faded, over the page's.
#[test]
fn a_clear_pixel_shows_the_faded_group_behind_it() {
    let css = "#p { background: rgb(200 100 50); opacity: 0.5 }";
    let mut app = app(r#"<div id="p"><img id="i"></div>"#, css);
    let i = by_id(app.dom(), "i");
    let soft: Vec<u8> = (0..32 * 32).flat_map(|_| [255u8, 0, 0, 51]).collect();
    set_image(app.dom_mut(), i, ImageData::new(32, 32, soft).unwrap());
    let ops = frame(&mut app);
    // A fifth red over the group's color, then half of that.
    assert_eq!(pixels_of(&ops)(0, 0), [211, 80, 40, 128]);
    assert_eq!(placed(&ops).len(), 8);
}

/// A filter maps the background its element painted behind the image, even
/// one the color of the page.
#[test]
fn a_filter_maps_the_background_behind_the_image() {
    let css = "body { background: black } #p { background: black; filter: invert(1) }";
    let mut app = app(r#"<div id="p"><img id="i"></div>"#, css);
    let i = by_id(app.dom(), "i");
    let soft: Vec<u8> = (0..32 * 32).flat_map(|_| [255u8, 0, 0, 51]).collect();
    set_image(app.dom_mut(), i, ImageData::new(32, 32, soft).unwrap());
    let ops = frame(&mut app);
    // A fifth red over black, inverted.
    assert_eq!(pixels_of(&ops)(0, 0), [204, 255, 255, 255]);
    assert_eq!(placed(&ops).len(), 8);
}

/// Every pixel `rgba`.
fn plain(rgba: [u8; 4]) -> ImageData {
    ImageData::new(32, 32, rgba.repeat(32 * 32)).unwrap()
}

/// The clear pixels of a selected image in a faded group show the group's
/// background, tinted as the image is.
#[test]
fn a_selection_tints_what_clear_pixels_show() {
    use rdom_tui::core_api::{Position, Selection};
    let css = "#p { background: rgb(200 100 50); opacity: 0.5 }
        ::selection { background-color: blue }";
    let mut app = app(r#"<div id="p"><img id="i"></div>"#, css);
    let (i, p) = (by_id(app.dom(), "i"), by_id(app.dom(), "p"));
    set_image(app.dom_mut(), i, plain([255, 0, 0, 51]));
    let all = Selection::new(Position::new(p, 0), Position::new(p, 1));
    app.dom_mut().set_selection(Some(all));
    assert_eq!(pixels_of(&frame(&mut app))(0, 0), [106, 40, 148, 128]);
}

/// A filter that clamps maps what shows, not its two layers one by one.
#[test]
fn a_filter_maps_a_clear_pixel_with_what_it_shows() {
    let css = "#p { background: white; filter: brightness(1.5) } #i { opacity: 0.5 }";
    let mut app = app(r#"<div id="p"><img id="i"></div>"#, css);
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, plain([255, 0, 0, 255]));
    // Red at a half over white: 255 127 127, then half as bright again.
    let ops = frame(&mut app);
    let [r, g, b, a] = pixels_of(&ops)(0, 0);
    assert_eq!((r, a), (255, 255));
    assert!(g.abs_diff(191) <= 1 && g == b, "{g} {b}");
}

/// Another element's effect on the same rows leaves the image as it was:
/// the page behind it is still the page's.
#[test]
fn a_siblings_effect_does_not_touch_the_image() {
    let markup = r#"<div id="p"><img id="i"><span id="s">x</span></div>"#;
    let css = "#p { filter: invert(1) }
               #s { display: inline-block; filter: grayscale(1) }";
    let mut app = app(markup, css);
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, plain([255, 0, 0, 51]));
    let ops = frame(&mut app);
    assert_eq!(pixels_of(&ops)(0, 0), [0, 255, 255, 51]);
}

/// A few colors behind clear pixels stay sharp when all change at once.
#[test]
fn new_colors_behind_an_image_do_not_crowd_out() {
    let markup =
        r#"<div id="g"><div id="a"></div><div id="b"></div><div id="c"></div><img id="i"></div>"#;
    let css = "#g { position: relative; opacity: 0.5 }
        #i { position: absolute; left: 0; top: 0 }
        #a, #b, #c { position: absolute; top: 0; width: 1; height: 2 }
        #a { left: 0; background: red } #b { left: 1; background: lime }
        #c { left: 2; background: blue }
        .n #a { background: maroon } .n #b { background: green }
        .n #c { background: navy }";
    let mut app = app(&format!("<div id=\"o\">{markup}</div>"), css);
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, plain([255, 255, 255, 51]));
    assert_eq!(placed(&frame(&mut app)).len(), 8);
    let o = by_id(app.dom(), "o");
    app.dom_mut().set_attribute(o, "class", "n").unwrap();
    let ops = frame(&mut app);
    let halves = ops.iter().filter(|op| matches!(op, Op::Text(_, '▀')));
    assert_eq!(halves.count(), 0);
}

/// A fade stopped halfway, its rule gone: the image is sharp, and as the
/// style says.
#[test]
fn a_cancelled_fade_leaves_the_image_sharp() {
    let css = "#i { opacity: 1 } #i.in { opacity: 0.5; transition: opacity 100ms linear }";
    let mut app = app(r#"<img id="i">"#, css);
    let i = by_id(app.dom(), "i");
    app.advance(0).unwrap();
    app.dom_mut().set_attribute(i, "class", "in").unwrap();
    app.advance(0).unwrap();
    app.advance(40).unwrap();
    app.dom_mut().set_attribute(i, "class", "").unwrap();
    app.terminal_mut().backend_mut().clear_bytes();
    rdom_tui::render::Backend::reset_style_cache(app.terminal_mut().backend_mut());
    app.advance(10).unwrap();
    let ops = read(std::str::from_utf8(app.terminal().backend().bytes()).unwrap());
    assert_eq!(pixels_of(&ops)(0, 0), [255, 0, 0, 255]);
}

/// A clear part of the box shows the page through a filtered image.
#[test]
fn a_filtered_image_keeps_its_clear_pixels() {
    let mut app = app(r#"<img id="i">"#, "#i { filter: invert(1); opacity: 0.5 }");
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, half_clear());
    let ops = frame(&mut app);
    let at = pixels_of(&ops);
    assert_eq!((at(0, 0), at(31, 0)[3]), ([0, 255, 255, 128], 0));
    assert_eq!(placed(&ops).len(), 4, "no cell where nothing shows");
}

/// What the pixels cannot show stays right as half blocks: a blend with
/// the page, and a fade over another image.
#[test]
fn other_effects_are_half_blocks() {
    let page = "body { background: rgb(0 128 0) }";
    let mut one = app(
        r#"<img id="i">"#,
        &format!("{page} #i {{ mix-blend-mode: multiply }}"),
    );
    let ops = frame(&mut one);
    assert!(placed(&ops).is_empty() && sent(&ops).is_empty());

    let css = "#j { position: absolute; left: 0; top: 0; opacity: 0.5 }";
    let mut two = app(r#"<img id="i"><img id="j">"#, css);
    let j = by_id(two.dom(), "j");
    let blue = [0, 0, 255, 255].repeat(32 * 32);
    set_image(two.dom_mut(), j, ImageData::new(32, 32, blue).unwrap());
    let ops = frame(&mut two);
    assert!(placed(&ops).is_empty() && sent(&ops).is_empty());
}

/// A running fade is not sent frame by frame: half blocks until it ends,
/// whether it leaves the style or holds its last value.
#[test]
fn a_running_fade_is_half_blocks_until_it_ends() {
    let transition = "#i { opacity: 1; transition: opacity 100ms linear }
                      #i.in { opacity: 0.5 }";
    let held = "@keyframes fade { to { opacity: 0.5 } }
                #i.in { animation: fade 100ms linear forwards }";
    for css in [transition, held] {
        let mut app = app(r#"<img id="i">"#, css);
        app.advance(0).unwrap();
        let step = |app: &mut App<TestBackend>, ms| {
            use rdom_tui::render::Backend;
            app.terminal_mut().backend_mut().clear_bytes();
            app.terminal_mut().backend_mut().reset_style_cache();
            app.advance(ms).unwrap();
            read(std::str::from_utf8(app.terminal().backend().bytes()).unwrap())
        };
        let i = by_id(app.dom(), "i");
        app.dom_mut().set_attribute(i, "class", "in").unwrap();
        step(&mut app, 0);
        for _ in 0..2 {
            let ops = step(&mut app, 40);
            assert!(sent(&ops).is_empty() && placed(&ops).is_empty(), "{css}");
        }
        let ops = step(&mut app, 40);
        assert_eq!(pixels_of(&ops)(0, 0), [255, 0, 0, 128], "{css}");
        assert_eq!(placed(&ops).len(), 8, "{css}");
    }
}

/// Half blocks where the terminal shows no pixels, or fewer than 24-bit
/// colors, which the image's id needs.
#[test]
fn other_terminals_get_half_blocks() {
    for change in [
        (|a| a) as fn(App<TestBackend>) -> App<TestBackend>,
        |a| a.with_image_support(ImageSupport::HalfBlocks),
        |a| a.with_color_depth(ColorDepth::Ansi256),
    ] {
        let mut app = change(app(r#"<img id="i">"#, ""));
        let ops = frame(&mut app);
        let pixels = app.image_support() == ImageSupport::KittyPlaceholders
            && app.color_depth() == ColorDepth::TrueColor;
        assert_eq!(sent(&ops).len(), usize::from(pixels));
        assert_eq!(placed(&ops).len(), if pixels { 8 } else { 0 });
    }
}

#[test]
fn a_terminal_started_from_another_is_itself() {
    let detect = |vars: &[(&str, &str)]| {
        let var = |n: &str| vars.iter().find(|v| v.0 == n).map(|v| v.1.to_string());
        ImageSupport::detect(var) == ImageSupport::KittyPlaceholders
    };
    assert!(!detect(&[("TERM", "alacritty"), ("KITTY_WINDOW_ID", "1")]));
    assert!(!detect(&[
        ("TERM", "xterm-256color"),
        ("KITTY_WINDOW_ID", "1")
    ]));
    assert!(!detect(&[("TERM", "foot"), ("TERM_PROGRAM", "ghostty")]));
    for inner in [
        "ALACRITTY_WINDOW_ID",
        "VTE_VERSION",
        "XTERM_VERSION",
        "NVIM",
        "INSIDE_EMACS",
    ] {
        let vars = [
            ("TERM", "xterm-256color"),
            ("TERM_PROGRAM", "ghostty"),
            (inner, "1"),
        ];
        assert!(!detect(&vars), "{inner}");
    }
    assert!(detect(&[
        ("TERM", "xterm-kitty"),
        ("ALACRITTY_WINDOW_ID", "1")
    ]));
}

#[test]
fn the_terminals_that_draw_placeholders() {
    let detect = |vars: &[(&str, &str)]| {
        let found =
            ImageSupport::detect(|name| vars.iter().find(|v| v.0 == name).map(|v| v.1.to_string()));
        found == ImageSupport::KittyPlaceholders
    };
    let iterm = |v| detect(&[("TERM_PROGRAM", "iTerm.app"), ("TERM_PROGRAM_VERSION", v)]);
    assert!(detect(&[("TERM", "xterm-kitty")]));
    assert!(detect(&[("TERM", "xterm-ghostty")]));
    assert!(detect(&[("TERM_PROGRAM", "ghostty")]));
    assert!(iterm("3.7.7") && iterm("3.7.10") && iterm("3.10.0"));
    assert!(!iterm("3.7.6") && !iterm("3.7beta2") && !iterm("3.6.12"));
    assert!(!detect(&[("TERM_PROGRAM", "WezTerm")]));
    assert!(!detect(&[
        ("TERM_PROGRAM", "Apple_Terminal"),
        ("KITTY_WINDOW_ID", "1")
    ]));
    assert!(!detect(&[("TERM", "xterm-256color")]));
    assert!(!detect(&[
        ("TERM", "tmux-256color"),
        ("KITTY_WINDOW_ID", "1")
    ]));
    assert!(!detect(&[("TERM", "xterm-kitty"), ("TMUX", "/tmp/x")]));
}

/// Another cell size (a window moved to a finer screen): the screen is
/// cleared — text gone in the same frame does not stay — and the images
/// are sent at the new resolution.
#[test]
fn a_new_cell_size_sends_the_images_again() {
    let mut app = app(r#"<img id="i"><b id="t">x</b>"#, "");
    let old = sent(&frame(&mut app))[0];
    app.terminal_mut().backend_mut().set_cell_pixels(4, 8);
    let t = by_id(app.dom(), "t");
    let parent = app.dom().node(t).parent_node().unwrap().id();
    app.dom_mut().remove_child(parent, t).unwrap();
    let ops = frame(&mut app);
    let bytes = app.terminal().backend().bytes().to_vec();
    let text = String::from_utf8(bytes).unwrap();
    let cleared = text.find("\x1b[2J").expect("cleared");
    assert!(
        cleared < text.find("\x1b_G").unwrap(),
        "before the images go"
    );
    assert_eq!(freed(&ops), [old]);
    let size = ops.iter().find_map(|op| match op {
        Op::Send(_, size, ..) => Some(*size),
        _ => None,
    });
    assert_eq!(size, Some((16, 16)), "4 x 8 pixels a cell");
    assert_eq!(placed(&ops).len(), 8);
}

/// `Terminal::clear` drops the images with the screen: the next frame
/// sends them.
#[test]
fn a_cleared_terminal_is_sent_the_images_again() {
    let mut app = app(r#"<img id="i">"#, "");
    let id = sent(&frame(&mut app))[0];
    app.terminal_mut().clear().unwrap();
    app.handle_event(crossterm::event::Event::Resize(10, 4));
    let ops = frame(&mut app);
    assert_eq!(sent(&ops), [id]);
    assert_eq!(placed(&ops).len(), 8);
}

/// Set on the backend behind the `App`, the support still redraws whole.
#[test]
fn support_changed_on_the_backend_redraws() {
    use rdom_tui::render::Backend;
    let mut app = app(r#"<img id="i"><b id="b">x</b>"#, "");
    frame(&mut app);
    let backend = app.terminal_mut().backend_mut();
    backend.set_image_support(ImageSupport::HalfBlocks);
    let b = by_id(app.dom(), "b");
    app.dom_mut()
        .set_attribute(b, "style", "color: red")
        .unwrap();
    let ops = frame(&mut app);
    let halves = ops
        .iter()
        .filter(|op| matches!(op, Op::Text(_, '▀')))
        .count();
    assert_eq!((freed(&ops).len(), halves), (1, 8));
}

/// Half blocks that look the same are not written again for new pixels.
#[test]
fn unchanged_half_blocks_are_not_written_again() {
    let mut app = app(r#"<img id="i">"#, "").with_image_support(ImageSupport::HalfBlocks);
    frame(&mut app);
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, quarters(32, 32));
    assert_eq!(frame(&mut app), []);
}

/// A filter shows even where it leaves a cell's two averages as they were:
/// red and cyan stripes average to gray, which `grayscale` keeps.
#[test]
fn a_filter_that_keeps_the_averages_still_shows() {
    let stripes: Vec<u8> = (0..32 * 32)
        .flat_map(|p| match p % 2 {
            0 => [255, 0, 0, 255],
            _ => [0, 255, 255, 255],
        })
        .collect();
    let mut app = app(r#"<img id="i">"#, "#i { filter: grayscale(1) }");
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, ImageData::new(32, 32, stripes).unwrap());
    let ops = frame(&mut app);
    assert_eq!(pixels_of(&ops)(0, 0), [54, 54, 54, 255]);
    assert_eq!(pixels_of(&ops)(1, 0), [201, 201, 201, 255]);
}

/// A backend whose writes fail after `left` bytes.
struct Failing {
    inner: TestBackend,
    left: usize,
}

impl std::io::Write for Failing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::other("full"));
        }
        let n = buf.len().min(self.left);
        self.left -= n;
        self.inner.write(&buf[..n])
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl rdom_tui::render::Backend for Failing {
    fn size(&self) -> std::io::Result<rdom_tui::Rect> {
        self.inner.size()
    }
    fn clear(&mut self) -> std::io::Result<()> {
        self.inner.clear()
    }
    fn hide_cursor(&mut self) -> std::io::Result<()> {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> std::io::Result<()> {
        self.inner.show_cursor()
    }
    fn set_cursor_position(&mut self, x: u16, y: u16) -> std::io::Result<()> {
        self.inner.set_cursor_position(x, y)
    }
    fn draw<'a, I>(&mut self, content: I) -> std::io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a rdom_tui::render::Cell)>,
    {
        self.inner.draw(content)
    }
    fn reset_style_cache(&mut self) {
        self.inner.reset_style_cache();
    }
    fn set_image_support(&mut self, support: ImageSupport) {
        self.inner.set_image_support(support);
    }
    fn image_support(&self) -> ImageSupport {
        self.inner.image_support()
    }
}

/// A picture sent halfway is not shown: the frame fails, and the next one
/// sends it whole.
#[test]
fn an_image_sent_halfway_is_sent_again() {
    let dom = doc(r#"<b>x</b><img id="i">"#);
    let backend = Failing {
        inner: TestBackend::new(10, 4),
        left: usize::MAX,
    };
    let mut app = App::with_backend(dom, sheet(""), Terminal::new(backend).unwrap())
        .unwrap()
        .with_image_support(ImageSupport::KittyPlaceholders);
    app.draw_if_dirty().unwrap();
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, quarters(32, 32));
    app.terminal_mut().backend_mut().left = 100;
    assert!(app.draw_if_dirty().is_err());
    let backend = app.terminal_mut().backend_mut();
    backend.left = usize::MAX;
    backend.inner.clear_bytes();
    rdom_tui::render::Backend::reset_style_cache(backend);
    app.draw_if_dirty().unwrap();
    let bytes = app.terminal().backend().inner.bytes();
    let ops = read(std::str::from_utf8(bytes).unwrap());
    assert_eq!(sent(&ops).len(), 1);
    assert_eq!(placed(&ops).len(), 8);
}

/// The first image sent, as its pixel size and the rows and columns of it
/// that are not transparent.
fn drawn(css: &str, cell: (u16, u16)) -> ((u32, u32), (u32, u32)) {
    let mut app = app(r#"<img id="i">"#, css);
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, quarters(320, 320));
    app.terminal_mut().backend_mut().resize(80, 40);
    app.terminal_mut()
        .backend_mut()
        .set_cell_pixels(cell.0, cell.1);
    let ops = frame(&mut app);
    let Some(Op::Send(_, (w, h), _, rgba)) = ops.iter().find(|op| matches!(op, Op::Send(..)))
    else {
        panic!("nothing sent")
    };
    let solid = |x: u32, y: u32| rgba[((y * w + x) * 4 + 3) as usize] > 127;
    let across = (0..*w).filter(|&x| solid(x, h / 2)).count() as u32;
    let down = (0..*h).filter(|&y| solid(w / 2, y)).count() as u32;
    ((*w, *h), (across, down))
}

/// Cells are not twice as tall as wide everywhere: a square image is
/// square on the screen, in the same box on every terminal, with a strip
/// left beside it — unless the author's two sizes stretch it.
#[test]
fn a_picture_keeps_its_shape_on_any_cells() {
    // A 20 x 10 cell box: 280 x 340 pixels, then 240 x 100.
    for css in [
        "#i { width: 20 }",
        "#i { height: 10 }",
        "#i { display: block; width: 20 }",
    ] {
        assert_eq!(drawn(css, (8, 16)), ((160, 160), (160, 160)), "{css}");
        assert_eq!(drawn(css, (14, 34)), ((280, 340), (280, 280)), "{css}");
        // The empty cells beside it are not sent.
        assert_eq!(drawn(css, (12, 10)), ((120, 100), (100, 100)), "{css}");
    }
    let fit = |fit: &str| format!("#i {{ width: 20; height: 10; object-fit: {fit} }}");
    assert_eq!(drawn(&fit("contain"), (14, 34)).1, (280, 280));
    // Cropped to the box, at the picture's own resolution.
    let (size, solid) = drawn(&fit("cover"), (14, 34));
    assert_eq!((size, solid), ((264, 320), (264, 320)));
    assert_eq!(drawn(&fit("fill"), (14, 34)).1, (280, 340));
    // A box of another ratio than the image's: stretched to it.
    let css = "#i { aspect-ratio: 4; width: 40 }";
    assert_eq!(drawn(css, (14, 34)).1, drawn(css, (14, 34)).0);
}

// ── For programs that draw the frame themselves ─────────────────────

/// What a screenshot draws is what the terminal is sent: each cell's part
/// of the image, over the cell's background, and no cell that text covers.
#[test]
fn a_frames_image_cells_can_be_read() {
    let markup = r#"<div><img id="i"><b>x</b></div>"#;
    let css = "div { position: relative } b { position: absolute; left: 0; top: 0 }
        img { display: block; background: #102030 }";
    let mut app = app(markup, css);
    app.draw_if_dirty().unwrap();
    let mut cells = BTreeMap::new();
    app.terminal().for_each_image_cell((2, 4), |c| {
        assert_eq!(c.rgba.len(), 2 * 4 * 4);
        assert!(c.rgba.chunks(4).all(|p| p == &c.rgba[..4]), "one quarter");
        cells.insert((c.x, c.y), (c.rgba[..3].to_vec(), c.beneath));
    });
    let beneath = rdom_tui::Color::Rgb(0x10, 0x20, 0x30);
    assert_eq!(cells.len(), 7, "all but the one under the text");
    assert_eq!(cells[&(1, 0)], (vec![255, 0, 0], beneath));
    assert_eq!(cells[&(2, 0)], (vec![0, 255, 0], beneath));
    assert_eq!(cells[&(0, 1)], (vec![0, 0, 255], beneath));
    assert_eq!(cells[&(3, 1)], (vec![255, 255, 255], beneath));
    assert!(app.terminal().shows_pixels_at(1, 0));
    assert!(!app.terminal().shows_pixels_at(0, 0));

    let mut app = app.with_image_support(ImageSupport::HalfBlocks);
    app.draw_if_dirty().unwrap();
    app.terminal()
        .for_each_image_cell((2, 4), |c| panic!("half blocks: {c:?}"));
    assert!(!app.terminal().shows_pixels_at(1, 0));
}
