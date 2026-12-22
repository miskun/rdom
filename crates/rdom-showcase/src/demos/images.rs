//! Images — a gallery of framed pictures and a chart drawn in pixels: real
//! pixels in kitty, Ghostty and iTerm2 3.7.7 or later, half blocks
//! elsewhere, in the same boxes.
//!
//! The landscapes are drawn by code and handed over with `set_image`; the
//! heart is an `<img src>` holding its own file; the last frame's file does
//! not exist, so its `alt` shows. Everything else is CSS: `object-fit`,
//! `filter`, `opacity`, a caption lying over a picture.

use std::io;

use rdom_parser::parse_into;
use rdom_tui::runtime::builtins::{canvas, image};
use rdom_tui::{App, ImageData, NodeId, PixelContext, Stylesheet, TuiDom};

use crate::{Category, Demo, Source};

pub const MARKUP: &str = r#"<div class="images">
  <div class="gallery">
    <figure><img class="scene" alt="hills at dusk"><figcaption>as it is</figcaption></figure>
    <figure><img class="scene gray" alt="hills at dusk"><figcaption>grayscale</figcaption></figure>
    <figure><img class="scene faded" alt="hills at dusk"><figcaption>opacity 0.4</figcaption></figure>
    <figure><img class="scene whole" alt="hills at dusk"><figcaption>contain</figcaption></figure>
    <figure><img class="whole" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACwAAAAoCAMAAACyy+glAAAABlBMVEUAAADrUG4QYZeFAAAAAXRSTlMAQObYZgAAAElJREFUeNrtkzEKADAIA+P/P93FQpEG7VID7Y1yt0XAMQcLu5uKbAF2U5HtgC+/JVf3QVfXJGcB/e5mmQVgiMgxQIaIPANUuS8PvccEYfkt++QAAAAASUVORK5CYII=" alt="a heart"><figcaption>a data: URL</figcaption></figure>
    <figure><img src="no/such/file.png" alt="no such file"><figcaption>alt text</figcaption></figure>
  </div>
  <div class="plot"><canvas class="chart"></canvas><b class="label">load, last hour</b></div>
</div>"#;

pub const CSS: &str = r#"
.images { padding: 0 1; }
.images .gallery {
  display: flex;
  flex-wrap: wrap;
  gap: 0 1;
}
.images figure {
  margin: 0;
  width: 16;
  border: rounded;
  border-color: rgb(90, 110, 140);
}
.images img {
  display: block;
  width: 100%;
  height: 4;
  object-fit: cover;
}
.images img.whole { object-fit: contain; }
.images img.gray { filter: grayscale(1); }
.images img.faded { opacity: 0.4; }
.images figcaption {
  text-align: center;
  color: rgb(160, 175, 195);
}
.images .plot {
  position: relative;
  width: 52;
  margin-top: 1;
}
.images .chart {
  display: block;
  width: 52;
  height: 6;
}
.images .label {
  position: absolute;
  top: 0;
  left: 1;
  color: rgb(200, 215, 230);
}
"#;

/// Hills at dusk, a low sun behind them.
fn scene() -> ImageData {
    let (w, h) = (256u32, 96u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (f64::from(x), f64::from(y));
            let near = 74.0 + 9.0 * (fx / 23.0).sin();
            let far = 60.0 + 12.0 * (fx / 37.0 + 2.0).sin();
            let sun = (fx - 130.0).hypot(fy - 44.0);
            let [r, g, b] = if fy > near {
                [24.0, 44.0, 52.0]
            } else if fy > far {
                [52.0, 66.0, 96.0]
            } else if sun < 15.0 {
                [255.0, 226.0, 150.0]
            } else {
                let t = fy / 72.0;
                [70.0 + 180.0 * t, 60.0 + 80.0 * t, 130.0 - 20.0 * t]
            };
            rgba.extend([r as u8, g as u8, b as u8, 255]);
        }
    }
    ImageData::new(w, h, rgba).expect("four bytes a pixel")
}

/// A filled curve on a dark ground.
fn chart(px: &mut PixelContext) {
    let (w, h) = (f64::from(px.width()), f64::from(px.height()));
    for x in 0..px.width() {
        let t = f64::from(x) / w * 12.0;
        let load = 0.45 + 0.22 * t.sin() + 0.12 * (2.7 * t).sin();
        let top = (1.0 - load) * h;
        for y in 0..px.height() {
            let below = f64::from(y) - top;
            let color = if below < 0.0 {
                [16, 20, 30, 255]
            } else if below < h / 32.0 {
                [120, 220, 170, 255]
            } else {
                [24, 74, 66, 255]
            };
            px.set(x, y, color);
        }
    }
}

pub fn build(dom: &mut TuiDom) -> NodeId {
    let host = dom.create_element("div");
    parse_into(dom, MARKUP, host).expect("template parses");
    let picture = scene();
    for node in dom.descendants(host).collect::<Vec<_>>() {
        if dom.has_class(node, "scene") {
            image::set_image(dom, node, picture.clone());
        } else if dom.has_class(node, "chart") {
            canvas::set_pixels(dom, node, |_, px| chart(px));
        }
    }
    host
}

pub fn stylesheet() -> Stylesheet {
    rdom_css::from_css(CSS)
}

pub fn run_standalone() -> io::Result<()> {
    let mut dom: TuiDom = TuiDom::new();
    let root = dom.root();
    let demo_root = build(&mut dom);
    dom.append_child(root, demo_root).unwrap();
    App::new(dom, stylesheet())?.run()
}

pub struct Images;

impl Demo for Images {
    fn slug(&self) -> &'static str {
        "built-ins/images"
    }

    fn title(&self) -> &'static str {
        "Images"
    }

    fn category(&self) -> Category {
        Category::BuiltIns
    }

    fn build(&self, dom: &mut TuiDom) -> NodeId {
        build(dom)
    }

    fn stylesheet(&self) -> Stylesheet {
        stylesheet()
    }

    fn source(&self) -> Source {
        Source {
            markup: MARKUP,
            css: CSS,
        }
    }
}
