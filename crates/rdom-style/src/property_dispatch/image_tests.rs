//! Dispatch tests for the replaced-element properties (IMAGES; CSS Images
//! 3 §5.5–§5.6): `object-fit`, `object-position`.

use super::*;
use crate::TuiStyle;

fn round(name: &str, value: &str) -> Option<String> {
    let mut style = TuiStyle::new();
    set(name, value, &mut style).ok()?;
    serialize(name, &style)
}

/// §5.5: `fill | contain | cover | none | scale-down`, not inherited.
#[test]
fn object_fit_parses_its_keywords() {
    for k in ["fill", "contain", "cover", "none", "scale-down"] {
        assert_eq!(round("object-fit", k).as_deref(), Some(k));
        assert_eq!(round("object-fit", &k.to_uppercase()).as_deref(), Some(k));
    }
    for bad in ["", "stretch", "contain cover", "1"] {
        assert_eq!(round("object-fit", bad), None, "{bad}");
    }
    assert!(!inherits("object-fit"));
}

/// §5.6: a `<position>` (CSS Values 4 §8.3), of one, two or four values;
/// a pixel is no cell, so a pixel length is invalid.
#[test]
fn object_position_parses_a_position() {
    for (value, out) in [
        ("center", "50% 50%"),
        ("left", "0% 50%"),
        ("bottom", "50% 100%"),
        ("top right", "100% 0%"),
        ("25% 2", "25% 2"),
        ("right 3 bottom 1", "calc(100% - 3) calc(100% - 1)"),
        ("top 1 left 10%", "10% 1"),
    ] {
        assert_eq!(
            round("object-position", value).as_deref(),
            Some(out),
            "{value}"
        );
    }
    for bad in [
        "",
        "left left",
        "1 2 3",
        "10px 10px",
        "left 1 right 2",
        "center 1 top 2",
        "2 left",
    ] {
        assert_eq!(round("object-position", bad), None, "{bad}");
    }
    assert!(!inherits("object-position"));
}
