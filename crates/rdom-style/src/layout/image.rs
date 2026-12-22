//! The replaced-element values (CSS Images 3 §5.5–§5.6): `object-fit`,
//! `object-position`, their computed group [`ImageStyle`], and the
//! rectangle they give an image in its box.

use super::Length;
use crate::calc::CalcExpr;

/// `object-fit` (CSS Images 3 §5.5): how a replaced element's content is
/// sized to its content box.
///
/// Closed (DESIGN): the keywords are the grammar; paint must size by each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ObjectFit {
    /// The initial value: stretched to the box.
    #[default]
    Fill,
    /// The largest size inside the box at the natural ratio.
    Contain,
    /// The smallest size covering the box at the natural ratio.
    Cover,
    /// The natural size.
    None,
    /// The smaller of `none` and `contain`.
    ScaleDown,
}

impl ObjectFit {
    /// Every keyword with its CSS spelling.
    pub const KEYWORDS: &'static [(&'static str, ObjectFit)] = &[
        ("fill", ObjectFit::Fill),
        ("contain", ObjectFit::Contain),
        ("cover", ObjectFit::Cover),
        ("none", ObjectFit::None),
        ("scale-down", ObjectFit::ScaleDown),
    ];

    /// The keyword's CSS spelling.
    pub fn keyword(self) -> &'static str {
        Self::KEYWORDS
            .iter()
            .find(|(_, f)| *f == self)
            .map_or("fill", |(k, _)| k)
    }
}

/// `object-position` (CSS Images 3 §5.6): where the sized content sits in
/// the box — a cell length, or a percentage of the room it leaves.
///
/// Closed (DESIGN): a `<position>` record.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectPosition {
    pub x: Length,
    pub y: Length,
}

impl Default for ObjectPosition {
    /// The initial value, `50% 50%`.
    fn default() -> Self {
        let centre = || Length::calc(CalcExpr::Percent(50.0));
        ObjectPosition {
            x: centre(),
            y: centre(),
        }
    }
}

/// The computed replaced-element properties
/// ([`ComputedStyle::image`](crate::ComputedStyle::image)); none inherit.
///
/// Closed (DESIGN), as the other style groups. `Default` is the initial
/// values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImageStyle {
    /// `object-fit` (CSS Images 3 §5.5).
    pub object_fit: ObjectFit,
    /// `object-position` (§5.6).
    pub object_position: ObjectPosition,
}

impl ImageStyle {
    /// The rectangle `[x, y, width, height]` an image of the natural size
    /// `natural` is drawn in, from the corner of a content box of the size
    /// `area` — all in cells. It may reach outside the box, which clips
    /// it. Nothing to draw is a zero size.
    pub fn object_rect(&self, area: [f64; 2], natural: [f64; 2]) -> [f64; 4] {
        let ([bw, bh], [nw, nh]) = (area, natural);
        if bw <= 0.0 || bh <= 0.0 || nw <= 0.0 || nh <= 0.0 {
            return [0.0; 4];
        }
        let contain = (bw / nw).min(bh / nh);
        let (w, h) = match self.object_fit {
            ObjectFit::Fill => (bw, bh),
            ObjectFit::Contain => (nw * contain, nh * contain),
            ObjectFit::Cover => {
                let s = (bw / nw).max(bh / nh);
                (nw * s, nh * s)
            }
            ObjectFit::None => (nw, nh),
            ObjectFit::ScaleDown => {
                let s = contain.min(1.0);
                (nw * s, nh * s)
            }
        };
        let x = super::clip::percent_of(&self.object_position.x, bw - w);
        let y = super::clip::percent_of(&self.object_position.y, bh - h);
        [x, y, w, h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(fit: ObjectFit, area: [f64; 2], natural: [f64; 2]) -> [f64; 4] {
        ImageStyle {
            object_fit: fit,
            ..ImageStyle::default()
        }
        .object_rect(area, natural)
    }

    /// §5.5's five sizes, centred (§5.6's initial value).
    #[test]
    fn object_fit_sizes_the_image() {
        let (area, wide) = ([10.0, 10.0], [40.0, 20.0]);
        assert_eq!(rect(ObjectFit::Fill, area, wide), [0.0, 0.0, 10.0, 10.0]);
        assert_eq!(rect(ObjectFit::Contain, area, wide), [0.0, 2.5, 10.0, 5.0]);
        assert_eq!(rect(ObjectFit::Cover, area, wide), [-5.0, 0.0, 20.0, 10.0]);
        assert_eq!(rect(ObjectFit::None, area, wide), [-15.0, -5.0, 40.0, 20.0]);
        assert_eq!(
            rect(ObjectFit::ScaleDown, area, wide),
            [0.0, 2.5, 10.0, 5.0]
        );
        let small = [4.0, 2.0];
        assert_eq!(
            rect(ObjectFit::ScaleDown, area, small),
            [3.0, 4.0, 4.0, 2.0]
        );
        assert_eq!(rect(ObjectFit::Contain, [0.0, 5.0], small), [0.0; 4]);
    }

    /// §5.6: a percentage of the room left, a length from the corner.
    #[test]
    fn object_position_places_the_image() {
        let style = ImageStyle {
            object_fit: ObjectFit::None,
            object_position: ObjectPosition {
                x: Length::calc(CalcExpr::Percent(100.0)),
                y: Length::Cells(1),
            },
        };
        assert_eq!(
            style.object_rect([10.0, 10.0], [4.0, 2.0]),
            [6.0, 1.0, 4.0, 2.0]
        );
    }
}
