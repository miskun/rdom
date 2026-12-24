//! `<img>`: one picture in frames of different shapes, under text, and in
//! a scroll box, with effects — real pixels in kitty, Ghostty and iTerm2 3.7.7 or later
//! (outside tmux), half blocks elsewhere.
//!
//! Run: `cargo run -p rdom-tui --example images`
//!
//! Self-contained on purpose: this file is the whole program. It draws the
//! picture itself; `ImageData::new` takes any RGBA bytes.
//!
//! One screen. An app with several starts from `app.rs` and `docs/APPS.md`.

use std::io;

use rdom_parser::parse_into;
use rdom_tui::runtime::builtins::image::set_image;
use rdom_tui::{App, ImageData, ImageSupport, TuiDom};

const MARKUP: &str = r#"
<header>Images: <b id="how"></b></header>
<main>
  <figure><img class="fill"><figcaption>fill</figcaption></figure>
  <figure><img class="contain"><figcaption>contain</figcaption></figure>
  <figure><img class="cover"><figcaption>cover</figcaption></figure>
</main>
<main>
  <div class="over"><img><b>text over it</b></div>
  <div class="scroll" tabindex="0"><img></div>
</main>
<main class="effects">
  <figure><img class="faded"><figcaption>opacity</figcaption></figure>
  <figure><img class="gray"><figcaption>grayscale</figcaption></figure>
  <figure><img class="hue"><figcaption>hue-rotate</figcaption></figure>
</main>
<footer>Scroll the right picture with the wheel · point at the faded one · Ctrl-C to exit</footer>
"#;

const CSS: &str = r#"
header, footer { padding: 0 1; color: #a0a0a0; }
#how { color: #ffb060; }
main { display: flex; gap: 2; padding: 0 1; margin-top: 1; }
figure { margin: 0; }
figure img { width: 20; height: 6; border: rounded; border-color: #606060; }
figcaption { color: #a0a0a0; text-align: center; }
.contain { object-fit: contain; }
.cover { object-fit: cover; }
.over { position: relative; }
.over img { display: block; height: 8; }
.over b { position: absolute; left: 3; top: 3; background: #202020; color: white; padding: 0 1; }
.scroll { width: 32; height: 8; overflow: auto; }
.effects figure img { width: 16; height: auto; border: none; }
.faded { opacity: 0.4; transition: opacity 1s; }
.faded:hover { opacity: 1; }
.gray { filter: grayscale(1); }
.hue { filter: hue-rotate(120deg); }
.scroll img { display: block; width: 60; }
"#;

/// A sun setting behind hills.
fn picture() -> ImageData {
    let (w, h) = (480u32, 300u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (f64::from(x) / f64::from(w), f64::from(y) / f64::from(h));
            let sun = ((fx - 0.62) * 1.6).hypot(fy - 0.45);
            let far = 0.62 + 0.05 * (fx * 9.0).sin() + 0.03 * (fx * 23.0).sin();
            let near = 0.78 + 0.07 * (fx * 5.0 + 1.0).sin();
            let [r, g, b] = if fy > near {
                [20.0, 30.0, 40.0]
            } else if fy > far {
                [70.0, 50.0, 90.0]
            } else if sun < 0.14 {
                [255.0, 240.0, 190.0]
            } else {
                let glow = (1.0 - sun).max(0.0);
                [
                    60.0 + 190.0 * glow,
                    50.0 + 100.0 * fy + 40.0 * glow,
                    130.0 - 60.0 * fy,
                ]
            };
            rgba.extend([r as u8, g as u8, b as u8, 255]);
        }
    }
    ImageData::new(w, h, rgba).expect("four bytes a pixel")
}

fn main() -> io::Result<()> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    parse_into(&mut dom, MARKUP, root).expect("the markup parses");
    let picture = picture();
    let imgs: Vec<_> = dom
        .query_selector_all("img")
        .iter()
        .map(|n| n.id())
        .collect();
    for img in imgs {
        set_image(&mut dom, img, picture.clone());
    }
    let mut app = App::new(dom, rdom_css::from_css(CSS))?;
    let how = match app.image_support() {
        ImageSupport::HalfBlocks => "half blocks",
        _ => "real pixels",
    };
    let label = app.dom().get_element_by_id("how").expect("#how");
    app.dom_mut()
        .set_text_content(label, how)
        .expect("an element");
    app.run()
}
