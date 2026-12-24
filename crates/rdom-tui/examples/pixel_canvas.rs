//! `<canvas>` in pixels: a smooth curve with labels in cells over it, drawn
//! again on a click — real pixels in kitty, Ghostty and iTerm2 3.7.7 or
//! later (outside tmux), half blocks elsewhere.
//!
//! Run: `cargo run --release -p rdom-tui --example pixel_canvas`
//!
//! Self-contained on purpose: this file is the whole program.
//!
//! One screen. An app with several starts from `app.rs` and `docs/APPS.md`.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use rdom_parser::parse_into;
use rdom_tui::render::Style;
use rdom_tui::runtime::builtins::canvas;
use rdom_tui::style::Color;
use rdom_tui::{App, ListenerOptions, PixelContext, TuiDom};

const MARKUP: &str = r#"
<header>A wave that dies out</header>
<canvas id="chart"></canvas>
<footer><button id="more">More waves</button> <button id="less">Fewer</button> Ctrl-C to exit</footer>
"#;

const CSS: &str = r#"
header { color: #7fd6ff; font-weight: bold; padding: 0 1; }
canvas { width: auto; height: 16; margin: 1; border: rounded; border-color: #405060; }
footer { padding: 0 1; color: #a0a0a0; }
"#;

/// The curve at `t` in 0..1, in -1..1.
fn wave(t: f64, waves: f64) -> f64 {
    (t * waves * std::f64::consts::TAU).sin() * (-2.5 * t).exp()
}

/// The curve as a soft-edged line, the area under it shaded, on a grid.
fn draw(px: &mut PixelContext, waves: f64) {
    let (w, h) = (f64::from(px.width()), f64::from(px.height()));
    // A line as thick as an eighth of a row.
    let half = (h / f64::from(px.rows()) / 16.0).max(1.0);
    for x in 0..px.width() {
        let at = |x: f64| (0.5 - 0.45 * wave(x / w, waves)) * h;
        let (fx, y0) = (f64::from(x), at(f64::from(x)));
        // Measured across the line, not straight down, so that it is as
        // thick where it is steep.
        let steep = (at(fx + 1.0) - y0).hypot(1.0);
        for y in 0..px.height() {
            let fy = f64::from(y);
            let on_line = (half + 0.5 - (fy - y0).abs() / steep).clamp(0.0, 1.0);
            let between = (fy - h / 2.0) * (fy - y0) < 0.0;
            let grid = y % (px.height() / 4).max(1) == 0 || x % (px.width() / 8).max(1) == 0;
            let back = match (between, grid) {
                (true, _) => [24.0, 62.0, 84.0],
                (_, true) => [34.0, 40.0, 50.0],
                _ => [12.0, 16.0, 24.0],
            };
            let line = [127.0, 214.0, 255.0];
            let mix = |i: usize| (back[i] + (line[i] - back[i]) * on_line) as u8;
            px.set(x, y, [mix(0), mix(1), mix(2), 255]);
        }
    }
}

fn main() -> io::Result<()> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    parse_into(&mut dom, MARKUP, root).expect("the markup parses");
    let chart = dom.get_element_by_id("chart").expect("#chart");

    let waves = Rc::new(Cell::new(3u32));
    let shown = waves.clone();
    canvas::set_pixels(&mut dom, chart, move |_, px| {
        draw(px, f64::from(shown.get()));
    });
    // Labels are cells, drawn over the pixels.
    let shown = waves.clone();
    canvas::set_paint(&mut dom, chart, move |_, ctx| {
        let label = Style::new().fg(Color::Rgb(200, 210, 220));
        ctx.text(1, 0, "+1", label);
        ctx.text(1, ctx.height().saturating_sub(1), "-1", label);
        let waves = format!("{} waves", shown.get());
        let x = ctx.width().saturating_sub(waves.len() as u16 + 1);
        ctx.text(x, 0, &waves, label);
    });

    for (id, up) in [("more", true), ("less", false)] {
        let button = dom.get_element_by_id(id).expect("a button");
        let waves = waves.clone();
        dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
            let n = waves.get();
            waves.set(if up {
                (n + 1).min(20)
            } else {
                n.saturating_sub(1).max(1)
            });
            canvas::redraw(ctx.dom, chart);
        })
        .expect("the button is live");
    }
    App::new(dom, rdom_css::from_css(CSS))?.run()
}
