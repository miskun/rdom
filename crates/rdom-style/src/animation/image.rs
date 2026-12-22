//! Interpolation of `object-position` (CSS Images 3 §5.6: "as repeatable
//! list", here of one position): by axis.

use super::value::{Animate, Cx};
use crate::layout::ObjectPosition;

impl Animate for ObjectPosition {
    fn animate(&self, to: &Self, p: f64, cx: &Cx) -> Option<Self> {
        Some(ObjectPosition {
            x: self.x.animate(&to.x, p, cx)?,
            y: self.y.animate(&to.y, p, cx)?,
        })
    }
}
