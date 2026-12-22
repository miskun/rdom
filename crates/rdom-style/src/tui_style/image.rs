//! [`ImageDeclarations`]: a style block's declarations of the
//! replaced-element properties, the specified side of
//! [`ImageStyle`](crate::layout::ImageStyle).

use crate::Value;
use crate::layout::{ObjectFit, ObjectPosition};

/// The replaced-element properties a [`TuiStyle`](crate::TuiStyle)
/// declares ([`TuiStyle::image`](crate::TuiStyle::image)), one field per
/// longhand, `None` where the block does not declare it.
///
/// Closed (DESIGN), as the other declaration groups.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageDeclarations {
    /// `object-fit` (CSS Images 3 §5.5).
    pub object_fit: Option<Value<ObjectFit>>,
    /// `object-position` (§5.6).
    pub object_position: Option<Value<ObjectPosition>>,
}
