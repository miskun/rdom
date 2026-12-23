//! `<img>` (IMAGES, `specs/IMAGES.md`; HTML §4.8.3, CSS 2.1 §10.3–§10.6
//! for replaced elements, CSS Images 3 §5.5): its box, its half-block
//! pixels and its `alt` text.

use crate::css_phase15::{BLUE, GREEN, RED, by_id, doc, paint, rect, row, sheet, styled};
use rdom_tui::render::{Buffer, Terminal, TestBackend};
use rdom_tui::runtime::builtins::image::{clear_image, image, set_image};
use rdom_tui::{App, Color, ColorDepth, ImageData, ImageDataError, TuiDom};

type Px = [u8; 4];
const R: Px = [255, 0, 0, 255];
const G: Px = [0, 128, 0, 255];
const B: Px = [0, 0, 255, 255];
const CLEAR: Px = [0, 0, 0, 0];

/// A `w` × `h` image whose pixel at `(x, y)` is `f(x, y)`.
fn pixels(w: u32, h: u32, f: impl Fn(u32, u32) -> Px) -> ImageData {
    let rgba: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| f(x, y))
        .collect();
    ImageData::new(w, h, rgba).unwrap()
}

/// `markup`'s `#i` showing `data`.
fn page(markup: &str, data: ImageData) -> TuiDom {
    let mut dom = doc(markup);
    let i = by_id(&dom, "i");
    set_image(&mut dom, i, data);
    dom
}

/// `#i`'s border box under `css` in a 100 × 40 viewport, for a red image
/// of `size` pixels.
fn boxed(css: &str, size: (u32, u32)) -> (i32, i32, u16, u16) {
    let mut dom = page(
        r#"<div id="p"><img id="i"></div>"#,
        pixels(size.0, size.1, |_, _| R),
    );
    styled(&mut dom, css, 100, 40);
    rect(&dom, "i")
}

/// The two colors of cell `(x, y)`: upper and lower half.
fn halves(buf: &Buffer, x: u16, y: u16) -> (Color, Color) {
    let c = buf.cell(x, y).unwrap();
    match c.symbol() {
        "▀" => (c.fg, c.bg),
        "▄" => (c.bg, c.fg),
        _ => (c.bg, c.bg),
    }
}

// ── The pixels ──────────────────────────────────────────────────────

#[test]
fn image_data_checks_its_size() {
    assert_eq!(ImageData::new(0, 1, vec![]), Err(ImageDataError::Empty));
    assert_eq!(
        ImageData::new(2, 1, vec![0; 4]),
        Err(ImageDataError::Length {
            expected: Some(8),
            actual: 4
        })
    );
    assert!(matches!(
        ImageData::new(u32::MAX, u32::MAX, vec![0; 4]),
        Err(ImageDataError::Length { .. })
    ));
}

// ── The box ─────────────────────────────────────────────────────────

/// The natural size: eight pixels a column, sixteen a row, rounded and
/// never less than a cell.
#[test]
fn the_natural_size_is_eight_by_sixteen_pixels_a_cell() {
    assert_eq!(boxed("", (400, 200)), (0, 0, 50, 12));
    assert_eq!(boxed("", (1, 1)), (0, 0, 1, 1));
    assert_eq!(boxed("img { display: block }", (80, 160)), (0, 0, 10, 10));
}

/// CSS 2.1 §10.3.2 / §10.6.2: one given side takes the other through the
/// natural ratio; two are the box.
#[test]
fn one_given_side_keeps_the_ratio() {
    for display in ["inline", "inline-block", "block"] {
        let css = |s: &str| format!("img {{ display: {display}; {s} }}");
        assert_eq!(
            boxed(&css("width: 20"), (400, 200)),
            (0, 0, 20, 5),
            "{display}"
        );
        assert_eq!(
            boxed(&css("height: 5"), (400, 200)),
            (0, 0, 20, 5),
            "{display}"
        );
        assert_eq!(
            boxed(&css("width: 10; height: 10"), (400, 200)),
            (0, 0, 10, 10)
        );
        assert_eq!(
            boxed(&css("width: 50%"), (400, 200)),
            (0, 0, 50, 12),
            "{display}"
        );
    }
}

/// CSS 2.1 §10.4: a limit on one side shrinks the other with it.
#[test]
fn max_width_and_max_height_keep_the_ratio() {
    for display in ["inline-block", "block"] {
        let css = |s: &str| format!("#p {{ width: 30 }} img {{ display: {display}; {s} }}");
        assert_eq!(
            boxed(&css("max-width: 100%"), (800, 400)),
            (0, 0, 30, 8),
            "{display}"
        );
        assert_eq!(
            boxed(&css("max-width: 20"), (800, 400)),
            (0, 0, 20, 5),
            "{display}"
        );
        assert_eq!(
            boxed(&css("max-height: 5"), (800, 400)),
            (0, 0, 20, 5),
            "{display}"
        );
    }
}

/// The ratio is the content box's: padding and border come on top.
#[test]
fn the_border_and_padding_are_outside_the_pixels() {
    let css = "img { display: block; border: solid; padding: 0 1 }";
    assert_eq!(boxed(css, (80, 160)), (0, 0, 14, 12));
    let css = "img { display: block; box-sizing: border-box; border: solid; width: 22 }";
    assert_eq!(boxed(css, (400, 200)), (0, 0, 22, 7));
}

/// Replaced elements are not stretched to their containing block: as grid
/// items (CSS Grid 2 §6.2), out of flow between two insets (§10.3.8),
/// floated.
#[test]
fn a_replaced_box_does_not_stretch() {
    assert_eq!(boxed("#p { display: grid }", (80, 80)).2, 10);
    let abs = "#p { position: relative } img { position: absolute; left: 0; right: 0 }";
    assert_eq!(boxed(abs, (80, 80)), (0, 0, 10, 5));
    assert_eq!(boxed("img { float: left }", (80, 80)), (0, 0, 10, 5));
    let column = "#p { display: flex; flex-direction: column; align-items: flex-start }";
    assert_eq!(boxed(column, (80, 80)), (0, 0, 10, 5));
    let auto = "#p { display: inline-flex; flex-direction: column } #p + p { margin: 0 }";
    assert_eq!(boxed(auto, (80, 80)), (0, 0, 10, 5));
    // Stretched across, it grows down with it, to its `max-width`.
    let stretched = "#p { display: flex; flex-direction: column; width: 20 }";
    assert_eq!(boxed(stretched, (80, 80)), (0, 0, 20, 10));
    let capped = format!("{stretched} img {{ max-width: 16 }}");
    assert_eq!(boxed(&capped, (80, 80)), (0, 0, 16, 8));
    let flex = "#p { display: flex; align-items: flex-start } img { height: 10 }";
    assert_eq!(boxed(flex, (80, 80)), (0, 0, 20, 10));
}

/// CSS 2.1 §10.4: a percentage limit, or height, of a definite containing
/// block carries over to the width, however the image is placed.
#[test]
fn percentages_of_a_definite_height_keep_the_ratio() {
    for display in ["inline", "inline-block", "block"] {
        let css =
            |s: &str| format!("#p {{ width: 50; height: 5 }} img {{ display: {display}; {s} }}");
        for s in [
            "max-width: 100%; max-height: 100%",
            "height: 100%",
            "max-height: calc(100% - 0)",
        ] {
            assert_eq!(boxed(&css(s), (400, 200)), (0, 0, 20, 5), "{display} {s}");
        }
    }
    for place in [
        "#p { display: flex; align-items: flex-start }",
        "#p { display: flex; flex-direction: column; align-items: flex-start }",
        "#p { display: grid; align-items: start; grid-template-rows: 5 }",
        "#p { position: relative } img { position: absolute }",
        "img { float: left }",
    ] {
        let css = format!("#p {{ width: 50; height: 5 }} img {{ max-height: 100% }} {place}");
        assert_eq!(boxed(&css, (400, 200)), (0, 0, 20, 5), "{place}");
    }
}

/// So does the height of a box that gets it from its place: stretched in a
/// row, or absolutely positioned — a percentage, or between two insets.
#[test]
fn percentages_of_a_height_from_the_place_keep_the_ratio() {
    let positioned =
        "#o { position: relative; height: 10; border: solid } #p { position: absolute;";
    for place in [
        "#o { display: flex; width: 90; height: 6 } #p { padding-top: 1;".to_string(),
        "#o { display: flex; width: 90; height: 9 } #p { max-height: 5;".to_string(),
        format!("{positioned} height: 50%;"),
        format!("{positioned} top: 1; bottom: 4;"),
        "#p { position: fixed; top: 0; height: 12.5%;".to_string(),
    ] {
        for display in ["inline", "block"] {
            for s in ["max-height: 100%", "height: 100%"] {
                let mut dom = page(
                    r#"<div id="o"><div id="p"><img id="i"></div></div>"#,
                    pixels(400, 200, |_, _| R),
                );
                let css = format!("{place} width: 50 }} img {{ display: {display}; {s} }}");
                styled(&mut dom, &css, 100, 40);
                let (_, _, w, h) = rect(&dom, "i");
                assert_eq!((w, h), (20, 5), "{css}");
            }
        }
    }
}

/// Flexbox §9.2 step 3.B: the base size comes from the *used* cross size.
#[test]
fn a_limited_width_gives_a_column_items_height() {
    let css = "#p { display: flex; flex-direction: column } img { width: 100%; max-width: 20 }";
    assert_eq!(boxed(css, (400, 200)), (0, 0, 20, 5));
}

/// CSS Sizing 3 §5.2.2: `max-width: 100%` lets the image's container
/// shrink below its natural width.
#[test]
fn a_percentage_limit_makes_an_image_compressible() {
    for row in [
        "display: flex",
        "display: grid; grid-template-columns: 1fr 1fr",
    ] {
        let mut dom = page(
            r#"<div id="p"><div class="c"><img id="i"></div><div class="c">x</div></div>"#,
            pixels(400, 200, |_, _| R),
        );
        let css = format!("#p {{ width: 30; {row} }} .c {{ flex: 1 }} img {{ max-width: 100% }}");
        styled(&mut dom, &css, 100, 40);
        assert_eq!(rect(&dom, "i"), (0, 0, 15, 4), "{row}");
    }
}

/// CSS Grid 2 §6.6: a percentage `width` or `max-width` lets a track be
/// narrower than the image itself, the gallery case.
#[test]
fn an_image_shrinks_to_its_grid_track() {
    for limit in ["width: 100%", "max-width: 100%"] {
        let css = |g: &str| format!("#p {{ display: grid; width: 30; {g} }} img {{ {limit} }}");
        let two = css("grid-template-columns: 1fr 1fr");
        assert_eq!(boxed(&two, (400, 200)), (0, 0, 15, 4), "{limit}");
        assert_eq!(boxed(&css(""), (400, 200)), (0, 0, 30, 8), "{limit}");
    }
}

/// CSS Grid 2 §5.2: a grid item's percentages are of its grid area.
#[test]
fn a_grid_items_height_limit_is_of_its_area() {
    for g in [
        "grid-template-rows: 5",
        "height: 10; grid-template-rows: 5 5",
    ] {
        let css =
            format!("#p {{ display: grid; justify-items: start; {g} }} img {{ max-height: 100% }}");
        assert_eq!(boxed(&css, (400, 200)), (0, 0, 20, 5), "{g}");
    }
}

/// Flexbox §9.4 step 7, §9.8: the flexed main size is definite, and gives
/// the width through the ratio; so does a stretched height (§9.2 step 3.B).
#[test]
fn a_flexed_or_stretched_image_keeps_the_ratio() {
    let column = "#p { display: flex; flex-direction: column; align-items: flex-start; ";
    for (css, size) in [
        (
            format!("{column} height: 5 }} img {{ min-height: 0 }}"),
            (20, 5),
        ),
        (
            format!("{column} height: 5 }} img {{ overflow: hidden }}"),
            (20, 5),
        ),
        (
            format!("{column} height: 20 }} img {{ flex: 1 }}"),
            (80, 20),
        ),
        ("#p { display: flex; height: 5 }".into(), (20, 5)),
        (
            "#p { display: flex; height: 7 } img { margin: 1 0 }".into(),
            (20, 5),
        ),
        ("#p { display: flex } img { height: 5 }".into(), (20, 5)),
    ] {
        let (_, _, w, h) = boxed(&css, (400, 200));
        assert_eq!((w, h), size, "{css}");
    }
}

/// CSS 2.1 §10.1: the containing block of a linked image is the block
/// around the link.
#[test]
fn a_linked_images_limits_are_of_the_block() {
    let mut dom = page(
        r##"<div id="p"><a href="#"><img id="i"></a></div>"##,
        pixels(400, 200, |_, _| R),
    );
    let css = "#p { width: 50; height: 5 } img { max-width: 100%; max-height: 100% }";
    styled(&mut dom, css, 100, 40);
    let (_, _, w, h) = rect(&dom, "i");
    assert_eq!((w, h), (20, 5));
}

/// CSS 2.1 §10.7: the containing block's own percentage limit applies,
/// however the image is displayed.
#[test]
fn a_limited_parent_limits_a_percentage() {
    for display in ["block", "inline-block"] {
        let css = format!(
            "body {{ height: 40 }} #p {{ height: 40; max-height: 25% }} \
             img {{ display: {display}; max-height: 100% }}"
        );
        assert_eq!(boxed(&css, (400, 200)), (0, 0, 40, 10), "{display}");
    }
}

/// A limited height is the height: not rounded again through the width.
#[test]
fn a_limited_height_is_kept() {
    for display in ["block", "inline-block"] {
        let css = format!("img {{ display: {display}; max-height: 9 }}");
        assert_eq!(boxed(&css, (40, 160)), (0, 0, 4, 9), "{display}");
        assert_eq!(boxed(&css, (12, 160)), (0, 0, 1, 9), "{display}");
        for zero in ["width: 0", "height: 0"] {
            let css = format!("img {{ display: {display}; {zero} }}");
            assert_eq!(boxed(&css, (400, 200)), (0, 0, 0, 0), "{display} {zero}");
        }
    }
}

/// Each side rounds from its own pixels, and none is lost.
#[test]
fn small_and_thin_images_keep_their_size() {
    assert_eq!(boxed("", (4, 16)), (0, 0, 1, 1));
    assert_eq!(boxed("", (20, 100)), (0, 0, 2, 6));
    assert_eq!(boxed("img { height: 2 }", (8, 160)), (0, 0, 1, 2));
    assert_eq!(
        boxed("img { display: block; height: 2 }", (8, 160)),
        (0, 0, 1, 2)
    );
    assert_eq!(boxed("#p { display: grid }", (160, 4)), (0, 0, 20, 1));
    let clip = "img { display: block; overflow: hidden }";
    assert_eq!(boxed(clip, (160, 4)), (0, 0, 20, 1));
}

/// CSS Sizing 4 §5.1: an author ratio wins over the natural one; `auto
/// && <ratio>` gives way to it.
#[test]
fn aspect_ratio_overrides_the_natural_ratio() {
    let css = |r: &str| format!("img {{ display: block; width: 20; aspect-ratio: {r} }}");
    assert_eq!(boxed(&css("2 / 1"), (400, 200)).3, 10);
    assert_eq!(boxed(&css("auto 2 / 1"), (400, 200)).3, 5);
}

/// HTML §15.4.3: the `width` / `height` attributes are CSS sizes in pixels
/// or percent, under any rule.
#[test]
fn the_size_attributes_are_pixels() {
    let sized = |attrs: &str, css: &str| {
        let mut dom = page(
            &format!(r#"<img id="i" {attrs}>"#),
            pixels(400, 200, |_, _| R),
        );
        styled(&mut dom, css, 100, 40);
        let (_, _, w, h) = rect(&dom, "i");
        (w, h)
    };
    assert_eq!(sized(r#"width="80""#, ""), (10, 2));
    assert_eq!(sized(r#"width="80" height="160""#, ""), (10, 10));
    assert_eq!(
        sized(r#"width="80" height="160""#, "img { width: 5 }"),
        (5, 10)
    );
    assert_eq!(sized(r#"width="25%""#, ""), (25, 6));
    assert_eq!(sized(r#"width="3" height="20.9px""#, ""), (1, 1));
    assert_eq!(sized(r#"width="x" height="""#, ""), (50, 12));
}

/// Inline, it is one box in the line, text on either side.
#[test]
fn an_image_sits_in_a_line_of_text() {
    let mut dom = page(r#"<p>ab<img id="i">cd</p>"#, pixels(16, 16, |_, _| R));
    let buf = paint(&mut dom, "p { margin: 0 }", 10, 1);
    assert_eq!(row(&buf, 0), "ab▀▀cd    ");
}

// ── Paint ───────────────────────────────────────────────────────────

/// Each cell shows two pixels, one above the other.
#[test]
fn a_cell_shows_two_pixels() {
    let mut dom = page(
        r#"<img id="i">"#,
        pixels(16, 16, |x, y| match (x / 8, y / 8) {
            (0, 0) => R,
            (0, 1) => G,
            (1, 0) => B,
            _ => R,
        }),
    );
    let buf = paint(&mut dom, "", 4, 2);
    assert_eq!(halves(&buf, 0, 0), (RED, GREEN));
    assert_eq!(halves(&buf, 1, 0), (BLUE, RED));
    assert_eq!(buf.cell(2, 0).unwrap().symbol(), " ");
}

/// A half cell is the average of the pixels under it, by alpha.
#[test]
fn pixels_average_and_blend_over_the_background() {
    let checks = pixels(8, 16, |x, _| {
        if x % 2 == 0 {
            [200, 0, 0, 255]
        } else {
            [0, 0, 100, 255]
        }
    });
    let buf = paint(&mut page(r#"<img id="i">"#, checks), "", 2, 1);
    let mid = Color::Rgb(100, 0, 50);
    assert_eq!(halves(&buf, 0, 0), (mid, mid));

    let half = pixels(8, 16, |_, _| [255, 0, 0, 128]);
    let css = "img { background-color: rgb(0, 0, 255) }";
    let buf = paint(&mut page(r#"<img id="i">"#, half), css, 2, 1);
    let mix = Color::Rgb(128, 0, 127);
    assert_eq!(halves(&buf, 0, 0), (mix, mix));
}

/// A transparent half keeps what is beneath — the terminal's own default
/// background included.
#[test]
fn transparent_pixels_show_the_background() {
    let lower = pixels(8, 16, |_, y| if y < 8 { CLEAR } else { R });
    let buf = paint(&mut page(r#"<img id="i">"#, lower), "", 2, 1);
    assert_eq!(buf.cell(0, 0).unwrap().symbol(), "▄");
    assert_eq!(halves(&buf, 0, 0), (Color::Reset, RED));
    let none = pixels(8, 16, |_, _| CLEAR);
    let buf = paint(&mut page(r#"<img id="i">"#, none), "", 2, 1);
    assert_eq!(buf.cell(0, 0).unwrap().symbol(), " ");
}

/// `object-fit: contain` in a frame leaves the frame's background beside
/// the image; `cover` fills it, cropped.
#[test]
fn object_fit_paints_in_the_frame() {
    let square = || {
        page(
            r#"<img id="i">"#,
            pixels(32, 32, |x, _| if x < 16 { R } else { G }),
        )
    };
    let frame = "img { width: 8; height: 2; background-color: blue;";
    let buf = paint(
        &mut square(),
        &format!("{frame} object-fit: contain }}"),
        8,
        2,
    );
    let colors = |buf: &Buffer| (0..8).map(|x| halves(buf, x, 0).0).collect::<Vec<_>>();
    assert_eq!(
        colors(&buf),
        [BLUE, BLUE, RED, RED, GREEN, GREEN, BLUE, BLUE]
    );
    let buf = paint(
        &mut square(),
        &format!("{frame} object-fit: cover }}"),
        8,
        2,
    );
    assert_eq!(
        colors(&buf),
        [RED, RED, RED, RED, GREEN, GREEN, GREEN, GREEN]
    );
}

/// Scrolled and clipped at every edge, the cells that show are the same
/// ones.
#[test]
fn a_clipped_image_shows_the_same_cells() {
    let px = || {
        pixels(48, 96, |x, y| {
            [(x / 8 * 40) as u8, (y / 8 * 20) as u8, 0, 255]
        })
    };
    let full = paint(&mut page(r#"<img id="i">"#, px()), "", 6, 6);
    let css = "#p { position: relative; width: 4; height: 4; overflow: hidden }
               img { position: absolute; left: -1; top: -1 }";
    let cut = paint(
        &mut page(r#"<div id="p"><img id="i"></div>"#, px()),
        css,
        6,
        6,
    );
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(
                halves(&cut, x, y),
                halves(&full, x + 1, y + 1),
                "({x}, {y})"
            );
        }
        assert!(cut.cell(4, y).unwrap().is_blank());
    }
}

/// Text above an image replaces its cells; `visibility: hidden` paints
/// none; `filter` maps its colors.
#[test]
fn an_image_stacks_and_filters_like_any_content() {
    let red = || page(r#"<img id="i"><b id="t">hi</b>"#, pixels(32, 16, |_, _| R));
    let over = "#t { position: absolute; left: 1; top: 0 }";
    let buf = paint(&mut red(), over, 4, 1);
    assert_eq!(row(&buf, 0), "▀hi▀");
    let buf = paint(
        &mut red(),
        &format!("{over} img {{ visibility: hidden }}"),
        4,
        1,
    );
    assert_eq!(row(&buf, 0), " hi ");
    let buf = paint(
        &mut red(),
        &format!("{over} img {{ filter: invert(1) }}"),
        4,
        1,
    );
    assert_eq!(halves(&buf, 0, 0).0, Color::Rgb(0, 255, 255));
}

fn app(dom: TuiDom, w: u16, h: u16) -> App<TestBackend> {
    let terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    App::with_backend(dom, sheet(""), terminal).unwrap()
}

// ── The alternative text ────────────────────────────────────────────

/// HTML §15.4.2: without pixels the `alt` text is inline content; an
/// empty or absent `alt` is nothing.
#[test]
fn alt_shows_until_there_are_pixels() {
    let mut dom = doc(r#"<p>a <img id="i" alt="a cat"> b</p>"#);
    let css = "p { margin: 0 }";
    assert_eq!(row(&paint(&mut dom, css, 12, 1), 0), "a a cat b   ");
    let i = by_id(&dom, "i");
    set_image(&mut dom, i, pixels(16, 16, |_, _| R));
    assert_eq!(row(&paint(&mut dom, css, 12, 1), 0), "a ▀▀ b      ");
    clear_image(&mut dom, i);
    assert!(image(&dom, i).is_none());
    assert_eq!(row(&paint(&mut dom, css, 12, 1), 0), "a a cat b   ");
    let mut dom = doc(r#"<p>a<img id="i" alt="">b<img></p>"#);
    assert_eq!(row(&paint(&mut dom, css, 6, 1), 0), "ab    ");
}

/// Author `::before` content is not drawn over the pixels, as on the web.
#[test]
fn a_replaced_element_has_no_pseudo_elements() {
    let mut dom = page(
        r#"<img id="i" alt="long text here">"#,
        pixels(16, 16, |_, _| R),
    );
    let css = r#"img::before { content: "x" } img::after { content: "y" }"#;
    assert_eq!(row(&paint(&mut dom, css, 4, 1), 0), "▀▀  ");
}

/// Two colors a cell from a palette of sixteen, or of none, are noise.
#[test]
fn few_colors_show_the_alt_text() {
    for (depth, shown) in [
        (ColorDepth::NoColor, "cat "),
        (ColorDepth::Ansi16, "cat "),
        (ColorDepth::Ansi256, "▀▀  "),
    ] {
        let dom = page(r#"<img id="i" alt="cat">"#, pixels(16, 16, |_, _| R));
        let mut app = app(dom, 4, 1).with_color_depth(depth);
        app.draw_if_dirty().unwrap();
        assert_eq!(row(app.terminal().buffer(), 0), shown, "{depth:?}");
    }
}

// ── Under an App ────────────────────────────────────────────────────

/// Pixels set between frames restyle, lay out and paint at the next one;
/// a clone shows the same.
#[test]
fn setting_pixels_redraws_the_app() {
    let dom = doc(r#"<div id="p"><img id="i" alt="cat"></div>"#);
    let mut app = app(dom, 6, 2);
    app.draw_if_dirty().unwrap();
    assert_eq!(row(app.terminal().buffer(), 0), "cat   ");
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, pixels(16, 16, |_, _| R));
    app.draw_if_dirty().unwrap();
    assert_eq!(row(app.terminal().buffer(), 0), "▀▀    ");
    set_image(app.dom_mut(), i, pixels(32, 16, |_, _| G));
    app.draw_if_dirty().unwrap();
    assert_eq!(row(app.terminal().buffer(), 0), "▀▀▀▀  ");

    let copy = app.dom_mut().clone_node(i, true);
    assert_eq!(image(app.dom(), copy).map(ImageData::width), Some(32));
}

/// A style flush between setting the pixels and the layout does not hide
/// that the layout is old.
#[test]
fn new_pixels_after_a_style_flush_are_laid_out() {
    use rdom_tui::runtime::layout_flush::{LayoutFlush, flush_layout};
    use rdom_tui::runtime::style_flush::flush_style;
    let mut app = app(page(r#"<img id="i">"#, pixels(16, 16, |_, _| R)), 8, 2);
    app.draw_if_dirty().unwrap();
    let i = by_id(app.dom(), "i");
    set_image(app.dom_mut(), i, pixels(32, 16, |_, _| G));
    flush_style(app.dom_mut(), i);
    assert_eq!(flush_layout(app.dom_mut()), LayoutFlush::LaidOut);
    assert_eq!(rect(app.dom(), "i").2, 4);
    set_image(app.dom_mut(), i, pixels(48, 16, |_, _| B));
    flush_style(app.dom_mut(), i);
    app.draw_if_dirty().unwrap();
    assert_eq!(row(app.terminal().buffer(), 0), "▀▀▀▀▀▀  ");
}

/// The inspector's box of an `<img>` showing its `alt`: the text's cells,
/// in a line or placed.
#[test]
fn alt_text_has_a_box() {
    use rdom_tui::TuiAccessors;
    for (css, x) in [("", 2), ("img { position: absolute; left: 4; top: 0 }", 4)] {
        let mut dom = doc(r#"<p>a <img id="i" alt="cat"></p>"#);
        styled(&mut dom, &format!("p {{ margin: 0 }} {css}"), 12, 1);
        let i = by_id(&dom, "i");
        let b = rdom_tui::capture::box_model(&dom, i).expect("a box").border;
        assert_eq!((b.x, b.y, b.width, b.height), (x, 0, 3, 1), "{css}");
        assert_eq!(dom.node(i).bounding_rect(), Some(b), "{css}");
    }
}

/// `set_image` is for `<img>`.
#[test]
fn other_elements_take_no_pixels() {
    let mut dom = page(r#"<div id="i">x</div>"#, pixels(16, 16, |_, _| R));
    assert!(image(&dom, by_id(&dom, "i")).is_none());
    assert_eq!(row(&paint(&mut dom, "", 3, 1), 0), "x  ");
}

/// A terminal and a picture can be shared between threads.
#[test]
fn a_terminal_and_a_picture_are_send_and_sync() {
    fn shared<T: Send + Sync>() {}
    shared::<rdom_tui::Terminal<rdom_tui::CrosstermBackend<std::io::Stdout>>>();
    shared::<ImageData>();
}
