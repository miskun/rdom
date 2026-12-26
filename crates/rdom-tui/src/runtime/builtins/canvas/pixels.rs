//! A `<canvas>`'s pixels: the drawing registered with [`set_pixels`], what
//! it draws into ([`PixelContext`]), and the picture kept between frames,
//! shown as an `<img>`'s is (IMAGES).

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use rdom_core::{Dom, NodeId};

use super::palette::{Asked, Palette};
use crate::ext::TuiExt;
use crate::render::graphics;
use crate::runtime::builtins::image::{ImageData, ImageSlot, shows_pictures};
use crate::style::cascade::{ImageOutput, image_output};

type DrawFn = dyn Fn(&Dom<TuiExt>, &mut PixelContext);

/// What a `<canvas>` drawing draws into: the canvas's content box as RGBA
/// pixels, clear to begin with.
///
/// The pixels are the terminal's own, so a line one pixel wide is as fine
/// as the screen shows — up to 32 million of them, more than a screen
/// has; a larger canvas is drawn coarser, in the same shape. Where the terminal draws no pixels
/// ([`real_pixels`](Self::real_pixels)) each cell shows the average of its
/// upper and of its lower half.
#[derive(Debug)]
pub struct PixelContext {
    columns: u16,
    rows: u16,
    width: u32,
    height: u32,
    real: bool,
    rgba: Vec<u8>,
    palette: Option<Palette>,
    asked: Asked,
}

impl PixelContext {
    fn new((columns, rows): (u16, u16), output: ImageOutput) -> Self {
        let (width, height) = graphics::box_pixels((columns, rows), output.cell);
        PixelContext {
            columns,
            rows,
            width,
            height,
            real: output.pixels,
            rgba: vec![0; width as usize * height as usize * 4],
            palette: None,
            asked: Asked::default(),
        }
    }

    /// A canvas of `columns` × `rows` cells of 8 × 16 pixels, to test
    /// drawing code without a terminal.
    pub fn for_test(columns: u16, rows: u16) -> Self {
        Self::new((columns.max(1), rows.max(1)), ImageOutput::default())
    }

    /// The width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The width in cells: column `c` starts at pixel `c * width() /
    /// columns()`, where a label drawn with
    /// [`set_paint`](super::set_paint) starts too.
    pub fn columns(&self) -> u16 {
        self.columns
    }

    /// The height in cells.
    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Whether the terminal shows the pixels, not half blocks made of
    /// them: two colors a cell, where a thin line all but vanishes.
    pub fn real_pixels(&self) -> bool {
        self.real
    }

    /// The color `css` is on this canvas, `[r, g, b, a]`, for
    /// [`set`](Self::set) and [`fill`](Self::fill):
    /// `px.color("var(--success)")`. Reads what
    /// [`RenderContext::color`](super::RenderContext::color) does; the
    /// terminal's default colors, which no program knows, are the black and
    /// white of the color scheme. The canvas is drawn again when a color
    /// it asked for here changes.
    pub fn color(&self, css: &str) -> Option<[u8; 4]> {
        let got = self.palette.as_ref().and_then(|p| p.pixel(css));
        self.asked.note(css, got);
        got
    }

    /// Set the pixel at `(x, y)` to `[r, g, b, a]`; past an edge, nothing.
    pub fn set(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if let Some(i) = self.index(x, y) {
            self.rgba[i..i + 4].copy_from_slice(&rgba);
        }
    }

    /// The pixel at `(x, y)`; `None` past an edge.
    pub fn get(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let i = self.index(x, y)?;
        self.rgba[i..i + 4].try_into().ok()
    }

    /// Set every pixel to `[r, g, b, a]`.
    pub fn fill(&mut self, rgba: [u8; 4]) {
        for p in self.rgba.chunks_exact_mut(4) {
            p.copy_from_slice(&rgba);
        }
    }

    /// Every pixel, `[r, g, b, a]` each with straight alpha, rows from the
    /// top: for a drawing library to draw into.
    pub fn rgba_mut(&mut self) -> &mut [u8] {
        &mut self.rgba
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        (x < self.width && y < self.height)
            .then(|| (y as usize * self.width as usize + x as usize) * 4)
    }
}

/// What a kept picture was drawn for: the box in cells, and the output.
type DrawnFor = ((u16, u16), ImageOutput);

/// A kept picture, and the colors it is made of.
#[derive(Debug)]
struct Drawn {
    made: DrawnFor,
    asked: Asked,
    slot: Rc<ImageSlot>,
}

/// A `<canvas>`'s drawing and the last picture it made.
pub(crate) struct PixelCanvas {
    draw: Box<DrawFn>,
    drawn: RefCell<Option<Drawn>>,
}

impl PixelCanvas {
    /// The picture for `canvas`'s content box of `size` cells: the one kept,
    /// or drawn now when none is or the box, the terminal's cells or the
    /// colors it asked for changed.
    /// `None` for a box with no cells.
    pub(crate) fn picture(
        &self,
        dom: &Dom<TuiExt>,
        canvas: NodeId,
        size: (u16, u16),
    ) -> Option<Rc<ImageSlot>> {
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        let wanted = (size, image_output(dom));
        let palette = Palette::of(dom, canvas);
        if let Some(drawn) = &*self.drawn.borrow()
            && drawn.made == wanted
            && drawn.asked.holds(palette.as_ref())
        {
            return Some(drawn.slot.clone());
        }
        let mut px = PixelContext::new(size, wanted.1);
        px.palette = palette;
        (self.draw)(dom, &mut px);
        let data = ImageData::new(px.width, px.height, px.rgba).ok()?;
        let slot = ImageSlot::new(data);
        *self.drawn.borrow_mut() = Some(Drawn {
            made: wanted,
            asked: px.asked,
            slot: slot.clone(),
        });
        Some(slot)
    }
}

impl fmt::Debug for PixelCanvas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PixelCanvas(…)")
    }
}

/// Two are equal when they are the same registration.
impl PartialEq for PixelCanvas {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// Draw the `<canvas>` `canvas` in pixels, with `draw`, in place of the
/// drawing it had. Does nothing on any other element.
///
/// `draw` runs in the next frame, then only once [`redraw`] says that what
/// it reads has changed, or when the canvas's size, the terminal's cells or
/// a color it asked for ([`PixelContext::color`]) do; the picture is kept in
/// between. Cells drawn with
/// [`set_paint`](super::set_paint) lie over it.
///
/// ```
/// use rdom_tui::TuiDom;
/// use rdom_tui::runtime::builtins::canvas;
///
/// let mut dom = TuiDom::new();
/// let chart = dom.create_element("canvas");
/// canvas::set_pixels(&mut dom, chart, |_dom, px| {
///     for x in 0..px.width() {
///         let t = f64::from(x) / f64::from(px.width()) * std::f64::consts::TAU;
///         let y = (0.5 - 0.45 * t.sin()) * f64::from(px.height());
///         px.set(x, y as u32, [90, 200, 250, 255]);
///     }
/// });
/// ```
pub fn set_pixels<F>(dom: &mut crate::TuiDom, canvas: NodeId, draw: F)
where
    F: Fn(&Dom<TuiExt>, &mut PixelContext) + 'static,
{
    let is_canvas = dom
        .node(canvas)
        .tag_name()
        .is_some_and(|t| t.eq_ignore_ascii_case("canvas"));
    if is_canvas {
        let pixels = PixelCanvas {
            draw: Box::new(draw),
            drawn: RefCell::new(None),
        };
        store(dom, canvas, Some(Rc::new(pixels)));
    }
}

/// Take the drawing off `canvas`: without a [`set_paint`](super::set_paint)
/// one either, it shows its content.
pub fn clear_pixels(dom: &mut crate::TuiDom, canvas: NodeId) {
    if has_pixels(dom, canvas) {
        store(dom, canvas, None);
    }
}

/// Whether `canvas` has a drawing set with [`set_pixels`].
pub fn has_pixels(dom: &crate::TuiDom, canvas: NodeId) -> bool {
    dom.node(canvas).ext().is_some_and(|e| e.pixels.is_some())
}

/// Draw `canvas` again in the next frame: what its [`set_pixels`] or
/// [`set_paint`](super::set_paint) drawing reads has changed. The whole
/// picture is sent to the terminal again, which suits a chart that changes
/// a few times a second, not video.
pub fn redraw(dom: &mut crate::TuiDom, canvas: NodeId) {
    let Some(ext) = dom.node(canvas).ext() else {
        return;
    };
    if let Some(pixels) = &ext.pixels {
        *pixels.drawn.borrow_mut() = None;
    } else if ext.canvas_paint.is_none() {
        return;
    }
    // Its box does not hang on what is drawn in it.
    if let Some(tracker) = crate::runtime::style_flush::published_tracker(dom) {
        tracker.mark_drawing();
    }
}

/// The drawing `id` shows: `None` too where the terminal has too few colors
/// for a picture.
pub(crate) fn shown(dom: &Dom<TuiExt>, id: NodeId) -> Option<Rc<PixelCanvas>> {
    let pixels = dom.node(id).ext()?.pixels.clone()?;
    shows_pictures(dom).then_some(pixels)
}

fn store(dom: &mut crate::TuiDom, canvas: NodeId, pixels: Option<Rc<PixelCanvas>>) {
    if let Some(ext) = dom.node_mut(canvas).ext_mut() {
        ext.pixels = pixels;
    }
    mark_changed(dom, canvas);
}

fn mark_changed(dom: &mut crate::TuiDom, canvas: NodeId) {
    // No mutation record says so: the `App`'s tracker is told.
    if let Some(tracker) = crate::runtime::style_flush::published_tracker(dom).cloned() {
        tracker.mark_dirty(dom, canvas);
    }
}
