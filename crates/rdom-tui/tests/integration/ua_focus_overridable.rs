//! Focus-indicator semantics (`UA-FOCUS-OVERRIDABLE-1` → `FOCUS-VOCAB-1`).
//!
//! 1. The focus background tint is non-important, so authors can override
//!    it (was unoverridable when `!important`).
//! 2. The tint is **scoped to atomic controls** (button/input/textarea/
//!    select/summary/a). A focused container — `<canvas>`, `<div>`, table,
//!    scroll region — gets **no** background fill (the web shows those an
//!    outline, which rdom can't fill-substitute; containers express focus
//!    via the scrollbar thumb / an internal cursor / the consumer's CSS).
//!    This replaced the old generic `:focus` tint + its `canvas:focus`
//!    opt-out hack.
//! 3. The text-field family keeps the tint over the UA's field background,
//!    and an author's rule wins over it there too.

use rdom_tui::prelude::*;
use rdom_tui::render::{Terminal, TestBackend};
use rdom_tui::style::Color;

const FOCUS_BG: Color = Color::Rgb(0x2d, 0x2f, 0x31);

fn cascade_focused(dom: &mut TuiDom, sheet: &Stylesheet, focus: NodeId) -> Color {
    dom.set_focused(Some(focus));
    dom.cascade(sheet);
    dom.node(focus).computed().cloned().unwrap().bg
}

#[test]
fn focused_canvas_is_clean_by_default() {
    // No author rule, no inline style — a focused canvas must NOT be
    // tinted. This is the behavior a web dev expects (focus never
    // repaints a canvas), with zero consumer effort.
    let mut dom = TuiDom::new();
    let root = dom.root();
    let canvas = dom.create_element("canvas");
    dom.append_child(root, canvas).unwrap();

    assert_eq!(
        cascade_focused(&mut dom, &Stylesheet::new(), canvas),
        Color::TRANSPARENT,
        "a focused <canvas> must keep its (transparent) background by default"
    );
}

#[test]
fn focused_container_gets_no_tint() {
    // The tint is scoped to atomic controls — a focused container (div,
    // table, canvas, …) is NOT flooded with the focus background. It's the
    // same clean result canvas got via its old opt-out hack, now the default
    // for every non-control.
    let mut dom = TuiDom::new();
    let root = dom.root();
    let div = dom.create_element("div");
    dom.append_child(root, div).unwrap();

    assert_eq!(
        cascade_focused(&mut dom, &Stylesheet::new(), div),
        Color::TRANSPARENT,
        "a focused container must not be flooded with the focus tint"
    );
}

#[test]
fn focused_control_gets_the_tint() {
    // The affordance is intact where it belongs: a focused atomic control
    // (here a <button>) shows the focus background.
    let mut dom = TuiDom::new();
    let root = dom.root();
    let button = dom.create_element("button");
    dom.append_child(root, button).unwrap();

    assert_eq!(
        cascade_focused(&mut dom, &Stylesheet::new(), button),
        FOCUS_BG,
        "a focused control keeps the focus tint"
    );
}

#[test]
fn author_can_paint_a_focused_canvas_if_it_wants() {
    // Canvas opts out by default, but an app that *wants* a focused-
    // canvas background can still set one (the exemption isn't a lock).
    let mut dom = TuiDom::new();
    let root = dom.root();
    let canvas = dom.create_element("canvas");
    dom.append_child(root, canvas).unwrap();
    let sheet = Stylesheet::new()
        .rule("canvas:focus", TuiStyle::new().bg(Color::Rgb(0, 0, 255)))
        .unwrap();
    assert_eq!(
        cascade_focused(&mut dom, &sheet, canvas),
        Color::Rgb(0, 0, 255),
    );
}

#[test]
fn author_can_express_focus_on_a_container() {
    // Containers get no default focus fill, but an author can express focus
    // however they like — here a `div:focus` background.
    let mut dom = TuiDom::new();
    let root = dom.root();
    let div = dom.create_element("div");
    dom.append_child(root, div).unwrap();
    let sheet = Stylesheet::new()
        .rule("div:focus", TuiStyle::new().bg(Color::Rgb(0, 0, 255)))
        .unwrap();
    assert_eq!(
        cascade_focused(&mut dom, &sheet, div),
        Color::Rgb(0, 0, 255)
    );
}

#[test]
fn text_input_still_shows_focus_tint() {
    // Regression guard: the field background must NOT hide the focus tint.
    let mut dom = TuiDom::new();
    let root = dom.root();
    let input = dom.create_element("input");
    dom.append_child(root, input).unwrap();

    assert_eq!(
        cascade_focused(&mut dom, &Stylesheet::new(), input),
        FOCUS_BG,
        "text input must still show the focus tint over its field background"
    );
}

// ── The fields: an author's rule wins, and the colors follow the scheme ──

const AUTHOR: Color = Color::Rgb(10, 20, 30);

/// `tag` as `sheet` styles it, at rest and with the focus.
fn field(tag: &str, sheet: &Stylesheet, scheme: ColorScheme) -> [(Color, Color); 2] {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let field = dom.create_element(tag);
    dom.append_child(root, field).unwrap();
    let terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
    let mut app = App::with_backend(dom, sheet.clone(), terminal)
        .unwrap()
        .with_color_scheme(scheme);
    [None, Some(field)].map(|focus| {
        app.dom_mut().set_focused(focus);
        app.draw_if_dirty().unwrap();
        let style = app.dom().node(field).computed().cloned().unwrap();
        (style.fg, style.bg)
    })
}

#[test]
fn an_author_rule_themes_the_focus_of_a_field() {
    let sheet = Stylesheet::new()
        .rule(":focus-visible", TuiStyle::new().bg(AUTHOR))
        .unwrap();
    for tag in ["input", "textarea", "select"] {
        let [_, focused] = field(tag, &sheet, ColorScheme::Dark);
        assert_eq!(focused.1, AUTHOR, "{tag}");
    }
}

/// How light a color is, 0 to 255; the terminal's default text is black on
/// a light terminal and white on a dark one.
fn lightness(color: Color, scheme: ColorScheme) -> i32 {
    match color {
        Color::Rgb(r, g, b) => (i32::from(r) + i32::from(g) + i32::from(b)) / 3,
        Color::Reset if scheme == ColorScheme::Light => 0,
        Color::Reset => 255,
        other => panic!("not a definite color: {other:?}"),
    }
}

#[test]
fn a_field_can_be_read_in_either_scheme_and_shows_its_focus() {
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        for tag in ["input", "textarea", "select"] {
            let styles = field(tag, &Stylesheet::new(), scheme);
            assert_ne!(
                styles[0].1, styles[1].1,
                "{tag} {scheme:?}: the focus shows"
            );
            for (text, background) in styles {
                let (text, background) = (lightness(text, scheme), lightness(background, scheme));
                assert!(
                    (text - background).abs() > 150,
                    "{tag} {scheme:?}: {text} on {background}"
                );
                assert_eq!(background > 128, scheme == ColorScheme::Light, "{tag}");
            }
        }
    }
}

/// An app with a dark theme and no `color-scheme`, in a light terminal: a
/// field has a text color of its own there and does not take the page's.
/// Under a dark scheme it does.
#[test]
fn a_dark_page_in_a_light_terminal_has_fields_one_can_read() {
    let sheet = rdom_css::from_css(":root { background: #111; color: #eee }");
    for tag in ["input", "textarea", "select"] {
        for (text, background) in field(tag, &sheet, ColorScheme::Light) {
            let light = ColorScheme::Light;
            let (text, background) = (lightness(text, light), lightness(background, light));
            assert!(background - text > 150, "{tag}: {text} on {background}");
        }
    }
    let page = Color::Rgb(0xee, 0xee, 0xee);
    for tag in ["input", "textarea"] {
        assert_eq!(field(tag, &sheet, ColorScheme::Dark)[0].0, page, "{tag}");
        let plain = field(tag, &Stylesheet::new(), ColorScheme::Dark);
        assert_eq!(plain[0].0, Color::Reset, "{tag}: the terminal's own");
    }
}

#[test]
fn the_field_system_color_is_the_fields_own() {
    let sheet = rdom_css::from_css(
        "p { background: Field } b { background: color-mix(in srgb, Field, Field) }",
    );
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        let [input, _] = field("input", &sheet, scheme);
        for tag in ["p", "b"] {
            assert_eq!(field(tag, &sheet, scheme)[0].1, input.1, "{tag} {scheme:?}");
        }
    }
}
