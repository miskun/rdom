//! Pixels as half-block cells: a cell shows two colors, one above the
//! other, each the average of the image under that half (`▀`).
//!
//! Only the cells that show are sampled, and the last sampling is kept
//! with the image, so an unchanged one costs a copy per frame.

use std::sync::Arc;

use crate::layout::{ImageStyle, LayoutRect, ObjectFit, Size};
use crate::render::buffer::coverage;
use crate::render::compose::{alpha_blend, canvas_bg};
use crate::render::graphics::{CellImage, Surface};
use crate::render::{Buffer, Rect, Style};
use crate::runtime::builtins::image::{ImageData, ImageSlot};
use crate::style::{Color, ComputedStyle};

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
    /// The whole box's pixels, for a terminal that shows them; kept while
    /// the box and the fit are the same.
    surface: Option<Arc<Surface>>,
}

/// Where `data` is drawn in a content box `area` cells large, on cells
/// `stretch` times taller than the ones the box was sized by, so that it
/// has its own shape on the screen: by `object-fit`, except that `fill` in
/// a box which follows the image's ratio — where a browser's `fill`
/// distorts nothing — leaves a strip of the box instead of stretching.
fn object_rect(
    data: &ImageData,
    computed: &ComputedStyle,
    stretch: f64,
    area @ [w, h]: [f64; 2],
) -> [f64; 4] {
    let style = &computed.image;
    let (natural_w, natural_h) = data.natural_cells();
    let sized_by_ratio = (matches!(computed.width, Size::Auto)
        || matches!(computed.height, Size::Auto))
        // Within the rounding of either side to cells.
        && ((w * natural_h / natural_w - h).abs() <= 1.0
            || (h * natural_w / natural_h - w).abs() <= 1.0);
    if style.object_fit == ObjectFit::Fill && sized_by_ratio {
        let contain = ImageStyle {
            object_fit: ObjectFit::Contain,
            object_position: style.object_position.clone(),
        };
        // The box, as the cells' shape would have it.
        return contain.object_rect(area, [w, h / stretch]);
    }
    style.object_rect(area, [natural_w, natural_h / stretch])
}

/// Paint `slot`, styled `computed`, in the content box `inner`, clipped to
/// `clip`, on cells `stretch` times taller than twice their width.
pub(crate) fn paint(
    slot: &ImageSlot,
    (computed, stretch): (&ComputedStyle, f64),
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
    let area = [f64::from(inner.width), f64::from(inner.height)];
    let object = object_rect(&slot.data, computed, stretch, area);
    let view = View { object, cells };
    let mut rendered = slot.rendered.borrow_mut();
    if rendered.as_ref().is_none_or(|r| r.view != view) {
        let size = (inner.width, inner.height);
        let surface = rendered
            .take()
            .and_then(|r| r.surface)
            .filter(|s| s.object == object && s.size == size)
            .or_else(|| Surface::new(slot.data.clone(), object, size));
        *rendered = Some(Rendered {
            view,
            cells: sample(&slot.data, view),
            surface,
        });
    }
    let Some(rendered) = rendered.as_ref() else {
        return;
    };
    let columns = usize::from(cells[2]);
    for (i, halves) in rendered.cells.iter().enumerate() {
        let (column, row) = ((i % columns) as u16, (i / columns) as u16);
        let (x, y) = (left as u16 + column, top as u16 + row);
        let part = (cells[0] + column, cells[1] + row);
        put(
            buf,
            x,
            y,
            *halves,
            rendered.surface.as_ref().map(|s| (s, part)),
        );
    }
}

/// Write one cell: `▀` in the upper half's color over the lower's, `▄`
/// where only the lower half shows, so an uncovered half keeps the
/// background beneath — the terminal's default one too — and note which
/// column and row of the surface it stands for.
fn put(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    [upper, lower]: [Rgba; 2],
    surface: Option<(&Arc<Surface>, (u16, u16))>,
) {
    if upper[3] == 0 && lower[3] == 0 {
        return;
    }
    let Some(cell) = buf.cell(x, y) else { return };
    let beneath = cell.bg;
    let beneath_painted = buf
        .index_of(x, y)
        .is_some_and(|i| buf.coverage_of(i) & coverage::BG != 0);
    let canvas = canvas_bg(beneath, buf.color_scheme());
    let over = |[r, g, b, a]: Rgba| alpha_blend(Color::Rgb(r, g, b), f32::from(a) / 255.0, canvas);
    let (glyph, style) = if upper[3] == 0 {
        ("▄", Style::new().fg(over(lower)))
    } else if lower[3] == 0 {
        ("▀", Style::new().fg(over(upper)))
    } else {
        ("▀", Style::new().fg(over(upper)).bg(over(lower)))
    };
    buf.write_text(x, y, glyph, 1, style, true);
    if let (Some((surface, (column, row))), Some(cell)) = (surface, buf.cell_mut(x, y)) {
        let (fg, bg) = (cell.fg, cell.bg);
        cell.set_image(CellImage {
            surface: surface.clone(),
            column,
            row,
            beneath,
            beneath_painted,
            opaque: upper[3] == u8::MAX && lower[3] == u8::MAX,
            glyph,
            fg,
            bg,
        });
    }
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

/// A box `size` cells large as `width` × `height` RGBA pixels, `data` drawn
/// at `object` (in cells from its corner): each the average of the image
/// under it, transparent beside it.
pub(crate) fn raster(
    data: &ImageData,
    [x, y, w, h]: [f64; 4],
    size: (u16, u16),
    (width, height): (u32, u32),
) -> Vec<u8> {
    let spans = |cells: u16, pixels: u32, start, extent, source| -> Vec<Span> {
        let step = f64::from(cells) / f64::from(pixels);
        (0..pixels)
            .map(|p| Span::new(f64::from(p) * step, step, start, extent, source))
            .collect()
    };
    let across = spans(size.0, width, x, w, data.width());
    let down = spans(size.1, height, y, h, data.height());
    let mut out = Vec::with_capacity(across.len() * down.len() * 4);
    for down in &down {
        for across in &across {
            out.extend_from_slice(&average(data, across, down));
        }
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
