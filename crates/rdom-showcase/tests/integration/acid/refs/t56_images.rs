//! Tile 56 — replaced elements.
//!
//! Spec: CSS Images 3 §5.5 (`contain` the largest size of the natural
//! ratio inside the box, `cover` the smallest that covers it, `none` the
//! natural size), §5.6 (`object-position`, `<position>` of the image in the
//! box, 50% 50% at first), HTML §15.4.2 (an image that is not available
//! shows its `alt`); DIVERGENCES §1 "`<img>` shows pixels an app sets, as
//! half blocks" (8 pixels a column, 16 a row; a cell's two halves are `▀`
//! in the upper color over the lower).
//!
//! Derivation: 32 × 32 pixels are naturally 4 × 2 cells, a quadrant 2 × 1.
//! `.a`: `contain` in 8 × 2 is 4 × 2 (scale 1), at the left: red, green
//! over blue, yellow on x 0–3, the navy background on x 4–7. `.b`: `cover`
//! is 8 × 4 (scale 2), centred, so a row is cut above and below: row 0 the
//! second row of the upper quadrants, row 1 the first of the lower, each
//! quadrant 4 wide from x 10. `.c`: 4 × 2 in 2 × 1 from the bottom right:
//! the yellow quadrant, x 20–21. `.d`: `pic` at x 24.

use super::super::reference::Reference;

pub const REF: Reference = Reference {
    tile: "56",
    spec: &[
        "CSS Images 3 §5.5, §5.6",
        "HTML §15.4.2",
        "DIVERGENCES §1 <img> as half blocks",
    ],
    legend: &[
        ('r', "fg #ff0000 bg #ff0000"),
        ('g', "fg #00ff00 bg #00ff00"),
        ('b', "fg #0000ff bg #0000ff"),
        ('y', "fg #ffff00 bg #ffff00"),
        ('n', "bg #000080"),
    ],
    grid: r#"
|▀▀▀▀      ▀▀▀▀▀▀▀▀  ▀▀  pic           |
|rrggnnnn..rrrrgggg..yy................|
|▀▀▀▀      ▀▀▀▀▀▀▀▀                    |
|bbyynnnn..bbbbyyyy....................|
"#,
};
