//! A frame's pictures as the terminal showed them, kept after the session
//! that drew them is gone: a grid holds an `<img>` or a `<canvas>` as half
//! blocks.

use rdom_tui::render::{Backend, Terminal};

use super::{Image, Raster, Rgb};

/// The cells of one frame that show pixels, drawn at one cell size. Empty
/// where the terminal shows half blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Pictures {
    /// Each cell's place in the frame and its pixels, row by row.
    cells: Vec<(u16, u16, Vec<Rgb>)>,
}

impl Pictures {
    /// The pictures of the frame `terminal` drew last, over the cells'
    /// backgrounds, for an image drawn as `how`.
    pub(crate) fn of<B: Backend>(terminal: &Terminal<B>, how: Raster<'_>) -> Self {
        let [cw, ch] = how.cell_px();
        let mut cells = Vec::new();
        terminal.for_each_image_cell((cw as u16, ch as u16), |cell| {
            let beneath = how.profile.rgb(cell.beneath.into(), false, false);
            let pixels = cell
                .rgba
                .chunks_exact(4)
                .map(|px| {
                    let alpha = u32::from(px[3]);
                    let over = |c: usize| {
                        let sum = u32::from(px[c]) * alpha + u32::from(beneath[c]) * (255 - alpha);
                        ((sum + 127) / 255) as u8
                    };
                    [over(0), over(1), over(2)]
                })
                .collect();
            cells.push((cell.x, cell.y, pixels));
        });
        Pictures { cells }
    }

    /// Draw them on `img`, drawn as `how`, with the frame's first cell at
    /// cell `(x, y)` of it.
    pub(crate) fn draw(&self, img: &mut Image, (x, y): (u32, u32), how: Raster<'_>) {
        let [cw, ch] = how.cell_px();
        for (cx, cy, pixels) in &self.cells {
            let (left, top) = ((x + u32::from(*cx)) * cw, (y + u32::from(*cy)) * ch);
            for (i, &c) in (0u32..).zip(pixels) {
                img.set(left + i % cw, top + i / cw, c);
            }
        }
    }
}
