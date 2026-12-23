//! A contact sheet: several grids laid out as one, each under a label
//! line, for `matrix` — composed in cells and drawn by the same
//! rasterizer, so it has its limits and its determinism.

use super::{Image, Pictures, Raster, RasterError, render};
use crate::capture::{Attr, ColorValue, Grid, Run};

/// One tile of a sheet drawn as an image.
pub(crate) struct Tile<'a> {
    pub label: String,
    pub grid: &'a Grid,
    pub pictures: Option<&'a Pictures>,
}

/// The [`sheet`] of `tiles` drawn as `how`, each tile's pictures over its
/// grid.
pub(crate) fn draw(
    tiles: &[Tile<'_>],
    columns: usize,
    how: Raster<'_>,
) -> Result<Image, RasterError> {
    let grids: Vec<(String, &Grid)> = tiles.iter().map(|t| (t.label.clone(), t.grid)).collect();
    let mut img = render(&sheet(&grids, columns), how)?;
    let slots = Slots::of(&grids, columns);
    for (k, tile) in tiles.iter().enumerate() {
        if let Some(pictures) = tile.pictures {
            let (x, y) = slots.at(k);
            pictures.draw(&mut img, (x as u32, y as u32 + 1), how);
        }
    }
    Ok(img)
}

/// Where a sheet's tiles are: each in a slot as large as the largest tile
/// plus its label line, one blank column and row between slots.
struct Slots {
    columns: usize,
    w: u16,
    h: u16,
}

impl Slots {
    fn of(tiles: &[(String, &Grid)], columns: usize) -> Self {
        Slots {
            columns: columns.clamp(1, tiles.len().max(1)),
            w: tiles.iter().map(|(_, g)| g.width).max().unwrap_or(0),
            h: tiles.iter().map(|(_, g)| g.height).max().unwrap_or(0) + 1,
        }
    }

    /// The cell of slot `k`'s label.
    fn at(&self, k: usize) -> (usize, usize) {
        (
            (k % self.columns) * (usize::from(self.w) + 1),
            (k / self.columns) * (usize::from(self.h) + 1),
        )
    }
}

/// Which of a film's `n` frames its filmstrip shows: at most 24, evenly
/// spaced, the last always among them (the end state).
pub(crate) fn filmstrip(n: usize) -> Vec<usize> {
    let every = n.div_ceil(24).max(1);
    let mut picks: Vec<usize> = (0..n).step_by(every).collect();
    if n > 0 && picks.last() != Some(&(n - 1)) {
        if picks.len() == 24 {
            picks.pop();
        }
        picks.push(n - 1);
    }
    picks
}

/// `tiles` (each a label and a grid) laid out `columns` to a row, each in
/// a slot as large as the largest tile plus its label line, one blank
/// column and row between slots.
pub fn sheet(tiles: &[(String, &Grid)], columns: usize) -> Grid {
    let slots = Slots::of(tiles, columns);
    let (columns, slot_w, slot_h) = (slots.columns, slots.w, slots.h);
    let rows_of_tiles = tiles.len().div_ceil(columns);
    let width = (slot_w as usize * columns + columns.saturating_sub(1)).min(usize::from(u16::MAX));
    let height = (usize::from(slot_h) * rows_of_tiles + rows_of_tiles.saturating_sub(1))
        .min(usize::from(u16::MAX));
    let mut rows: Vec<Vec<Run>> = vec![Vec::new(); height];
    for (k, (label, grid)) in tiles.iter().enumerate() {
        let (x0, y0) = slots.at(k);
        let fits = |x: usize, w: usize| x + w <= width;
        // The label: bold, cut to the slot's width.
        let mut text = String::new();
        let mut w = 0;
        for c in label.chars() {
            let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if w + cw > usize::from(slot_w) {
                break;
            }
            text.push(c);
            w += cw;
        }
        if w > 0 && y0 < height && fits(x0, w) {
            rows[y0].push(run(
                x0,
                w,
                text,
                ColorValue::Default,
                ColorValue::Default,
                vec![Attr::Bold],
                None,
            ));
        }
        for (dy, src) in grid.rows.iter().enumerate() {
            let y = y0 + 1 + dy;
            if y >= height {
                break;
            }
            for r in src {
                let cells = r.cells();
                for (i, glyph) in cells.iter().enumerate() {
                    if glyph.is_empty() {
                        continue;
                    }
                    let w = if cells.get(i + 1).is_some_and(|g| g.is_empty()) {
                        2
                    } else {
                        1
                    };
                    let x = x0 + usize::from(r.x) + i;
                    if !fits(x, w) {
                        continue;
                    }
                    let (fg, bg) = r.shown_colors();
                    rows[y].push(run(
                        x,
                        w,
                        (*glyph).to_string(),
                        fg,
                        bg,
                        r.mods.clone(),
                        r.ul,
                    ));
                }
            }
        }
    }
    // A grid's runs tile each row exactly: the gaps are blank runs.
    let rows = rows
        .into_iter()
        .map(|mut row| {
            row.sort_by_key(|r| r.x);
            let mut tiled = Vec::with_capacity(row.len() * 2 + 1);
            let mut x = 0;
            for r in row {
                if usize::from(r.x) > x {
                    tiled.push(blank(x, usize::from(r.x) - x));
                }
                x = usize::from(r.x + r.w);
                tiled.push(r);
            }
            if x < width {
                tiled.push(blank(x, width - x));
            }
            tiled
        })
        .collect();
    Grid {
        width: width as u16,
        height: height as u16,
        rows,
    }
}

/// `w` blank cells at `x`.
fn blank(x: usize, w: usize) -> Run {
    run(
        x,
        w,
        " ".repeat(w),
        ColorValue::Default,
        ColorValue::Default,
        Vec::new(),
        None,
    )
}

fn run(
    x: usize,
    w: usize,
    text: String,
    fg: ColorValue,
    bg: ColorValue,
    mods: Vec<Attr>,
    ul: Option<ColorValue>,
) -> Run {
    Run {
        x: x as u16,
        w: w as u16,
        text,
        glyphs: None,
        fg,
        bg,
        fg_shown: None,
        bg_shown: None,
        mods,
        ul,
        link: None,
    }
}

#[cfg(test)]
mod tests {
    use rdom_tui::{Buffer, ColorDepth, Rect, Style};

    use super::sheet;
    use crate::capture::Grid;

    fn grid(w: u16, h: u16, text: &str) -> Grid {
        let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
        buf.set_string(0, 0, text, Style::default());
        Grid::from_buffer(&buf, ColorDepth::TrueColor)
    }

    #[test]
    fn tiles_are_laid_out_under_their_labels() {
        let (a, b, c) = (grid(4, 2, "aa"), grid(6, 3, "bbb"), grid(4, 2, "c"));
        let s = sheet(&[("A".into(), &a), ("B".into(), &b), ("C".into(), &c)], 2);
        // Slots 6 × (3 + 1), a gutter between: 2 × 6 + 1 wide, 2 × 4 + 1 high.
        assert_eq!((s.width, s.height), (13, 9));
        assert_eq!(
            s.row_text(0).trim_end(),
            "A      B",
            "the labels of the first row of tiles"
        );
        assert_eq!(&s.row_text(1)[..2], "aa");
        assert_eq!(&s.row_text(1)[7..10], "bbb");
        assert_eq!(&s.row_text(5)[..1], "C");
        assert_eq!(&s.row_text(6)[..1], "c");
        // The runs tile every row.
        for row in &s.rows {
            assert_eq!(row.iter().map(|r| r.w).sum::<u16>(), s.width);
        }
    }
}
