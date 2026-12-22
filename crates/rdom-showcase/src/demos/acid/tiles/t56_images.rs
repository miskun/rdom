//! Tile 56 — replaced elements (HTML §4.8.3, §15.4.2; CSS Images 3 §5.5,
//! §5.6; IMAGES).
//!
//! A 32 × 32 pixel picture of four quadrants — red, green over blue,
//! yellow — in an 8 × 2 frame by `object-fit: contain` at its left edge, in
//! one by `cover`, and in a 2 × 1 one by `none` from its bottom right
//! corner; and an `<img>` without a picture, which shows its `alt`.

use rdom_tui::runtime::builtins::image::set_image;
use rdom_tui::{ImageData, NodeId, TuiDom};

use super::super::Tile;

pub const TILE: Tile = Tile {
    id: "56",
    title: "Images: object-fit, alt",
    class: "acid-t56",
    page: 13,
    x: 81,
    y: 45,
    w: 38,
    h: 2,
    markup: r#"
<img class="a"><img class="b"><img class="c"><img class="d" alt="pic">
"#,
    css: r#"
.acid-t56 img { position: absolute; top: 0; }
.acid-t56 .a {
  left: 0; width: 8; height: 2; object-fit: contain; object-position: left;
  background-color: rgb(0, 0, 128);
}
.acid-t56 .b { left: 10; width: 8; height: 2; object-fit: cover; }
.acid-t56 .c { left: 20; width: 2; height: 1; object-fit: none; object-position: right bottom; }
.acid-t56 .d { left: 24; }
"#,
    late_css: "",
    setup: Some(load),
    script: None,
};

/// The page's script: the first three images' pixels.
fn load(dom: &mut TuiDom, tile: NodeId) {
    let quadrants: Vec<u8> = (0..32)
        .flat_map(|y| (0..32).map(move |x| (x < 16, y < 16)))
        .flat_map(|at| match at {
            (true, true) => [255, 0, 0, 255],
            (false, true) => [0, 255, 0, 255],
            (true, false) => [0, 0, 255, 255],
            (false, false) => [255, 255, 0, 255],
        })
        .collect();
    let picture = ImageData::new(32, 32, quadrants).expect("32 × 32 RGBA");
    for class in [".a", ".b", ".c"] {
        let img = dom
            .query_selector_in(tile, class)
            .expect("a valid selector")
            .expect("the tile holds it");
        set_image(dom, img, picture.clone());
    }
}
