//! The replaced-element setters of the `TuiStyle` builder.

use super::super::{ImportantMask, TuiStyle};
use crate::Value;
use crate::layout::{ObjectFit, ObjectPosition};

impl TuiStyle {
    /// Set the `object-fit` property to `v`. Chainable.
    pub fn object_fit(mut self, v: ObjectFit) -> Self {
        self.image.object_fit = Some(Value::Specified(v));
        self
    }

    /// Like `object_fit` but also marks the declaration `!important`.
    pub fn object_fit_important(mut self, v: ObjectFit) -> Self {
        self.important |= ImportantMask::OBJECT_FIT;
        self.object_fit(v)
    }

    /// Set the `object-position` property to `v`. Chainable.
    pub fn object_position(mut self, v: ObjectPosition) -> Self {
        self.image.object_position = Some(Value::Specified(v));
        self
    }

    /// Like `object_position` but also marks the declaration `!important`.
    pub fn object_position_important(mut self, v: ObjectPosition) -> Self {
        self.important |= ImportantMask::OBJECT_POSITION;
        self.object_position(v)
    }
}
