//! Pixels as half-block cells: a cell shows two colors, one above the
//! other, each the average of the image under that half (`▀`).
//!
//! Only the cells that show are sampled, and the last sampling is kept
//! with the image, so an unchanged one costs a copy per frame.

use crate::layout::ImageStyle;
use crate::layout::LayoutRect;
use crate::render::compose::{alpha_blend, canvas_bg};
use crate::render::{Buffer, Rect, Style};
use crate::runtime::builtins::image::{ImageData, ImageSlot};
use crate::style::Color;

type Rgba = [u8; 4];

/// What a sampling is of: where the image is drawn and which cells of its
/// box show, both in cells from the box's corner.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    object: [f64; 4],
    /// Column, row, columns, rows.
    cells: [u16; 4],
}

/// An image's last sampling: the upper and lower half of each cell of its
/// view, row by row.
#[derive(Debug)]
pub(crate) struct Rendered {
    view: View,
    cells: Vec<[Rgba; 2]>,
}

/// Paint `slot` in the content box `inner`, clipped to `clip`.
pub(crate) fn paint(
    slot: &ImageSlot,
    style: &ImageStyle,
    inner: LayoutRect,
    clip: Rect,
    buf: &mut Buffer,
) {
    let left = inner.x.max(i32::from(clip.x));
    let top = inner.y.max(i32::from(clip.y));
    let right = (inner.x + i32::from(inner.width)).min(i32::from(clip.right()));
    let bottom = (inner.y + i32::from(inner.height)).min(i32::from(clip.bottom()));
    if left >= right || top >= bottom {
        return;
    }
    // Within `u16`: `clip` is a `Rect`, and `inner`'s size is `u16`.
    let cells = [
        (left - inner.x) as u16,
        (top - inner.y) as u16,
        (right - left) as u16,
        (bottom - top) as u16,
    ];
    let (natural_w, natural_h) = slot.data.natural_cells();
    let object = style.object_rect(
        [f64::from(inner.width), f64::from(inner.height)],
        [natural_w, natural_h],
    );
    let view = View { object, cells };
    let mut rendered = slot.rendered.borrow_mut();
    if rendered.as_ref().is_none_or(|r| r.view != view) {
        *rendered = Some(Rendered {
            view,
            cells: sample(&slot.data, view),
        });
    }
    let Some(rendered) = rendered.as_ref() else {
        return;
    };
    let columns = usize::from(cells[2]);
    for (i, halves) in rendered.cells.iter().enumerate() {
        let x = left as u16 + (i % columns) as u16;
        let y = top as u16 + (i / columns) as u16;
        put(buf, x, y, *halves);
    }
}

/// Write one cell: `▀` in the upper half's color over the lower's, `▄`
/// where only the lower half shows, so an uncovered half keeps the
/// background beneath — the terminal's default one too.
fn put(buf: &mut Buffer, x: u16, y: u16, [upper, lower]: [Rgba; 2]) {
    if upper[3] == 0 && lower[3] == 0 {
        return;
    }
    let Some(cell) = buf.cell(x, y) else { return };
    let beneath = canvas_bg(cell.bg, buf.color_scheme());
    let over = |[r, g, b, a]: Rgba| alpha_blend(Color::Rgb(r, g, b), f32::from(a) / 255.0, beneath);
    let (glyph, style) = if upper[3] == 0 {
        ("▄", Style::new().fg(over(lower)))
    } else if lower[3] == 0 {
        ("▀", Style::new().fg(over(upper)))
    } else {
        ("▀", Style::new().fg(over(upper)).bg(over(lower)))
    };
    buf.write_text(x, y, glyph, 1, style, true);
}

/// A run of image pixels along one axis, `from..to` with fractions, and
/// the length it would have were the image endless.
struct Span {
    from: f64,
    to: f64,
    full: f64,
}

impl Span {
    /// The pixels, of `pixels` drawn `extent` cells long from `start`,
    /// under the part `at..at + size` of the box.
    fn new(at: f64, size: f64, start: f64, extent: f64, pixels: u32) -> Self {
        let pixels = f64::from(pixels);
        let scale = pixels / extent;
        let from = (at - start) * scale;
        Span {
            from: from.clamp(0.0, pixels),
            to: (from + size * scale).clamp(0.0, pixels),
            full: size * scale,
        }
    }

    /// Each pixel touched and how much of it is.
    fn weights(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        (self.from.floor() as usize..self.to.ceil() as usize)
            .map(|p| (p, self.to.min(p as f64 + 1.0) - self.from.max(p as f64)))
    }
}

/// `view`'s cells: per half, the image under it averaged by area with
/// alpha weighing the colors; a half partly beside the image is that much
/// more transparent.
fn sample(data: &ImageData, view: View) -> Vec<[Rgba; 2]> {
    let [x, y, w, h] = view.object;
    let [column, row, columns, rows] = view.cells;
    if w <= 0.0 || h <= 0.0 {
        return vec![[[0; 4]; 2]; usize::from(columns) * usize::from(rows)];
    }
    let across: Vec<Span> = (0..columns)
        .map(|c| Span::new(f64::from(column) + f64::from(c), 1.0, x, w, data.width()))
        .collect();
    let mut out = Vec::with_capacity(usize::from(columns) * usize::from(rows));
    for r in 0..rows {
        let top = f64::from(row) + f64::from(r);
        let halves = [top, top + 0.5].map(|at| Span::new(at, 0.5, y, h, data.height()));
        out.extend(
            across
                .iter()
                .map(|across| [0, 1].map(|half| average(data, across, &halves[half]))),
        );
    }
    out
}

fn average(data: &ImageData, across: &Span, down: &Span) -> Rgba {
    let (mut color, mut alpha) = ([0.0f64; 3], 0.0f64);
    let stride = data.width() as usize * 4;
    for (py, wy) in down.weights() {
        let line = &data.rgba()[py * stride..][..stride];
        for (px, wx) in across.weights() {
            let p = &line[px * 4..][..4];
            let a = f64::from(p[3]) * wx * wy;
            alpha += a;
            for (sum, channel) in color.iter_mut().zip(p) {
                *sum += f64::from(*channel) * a;
            }
        }
    }
    let covered = (alpha / (across.full * down.full)).round() as u8;
    if covered == 0 {
        return [0; 4];
    }
    let [r, g, b] = color.map(|c| (c / alpha).round() as u8);
    [r, g, b, covered]
}
