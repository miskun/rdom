//! The replaced-element values (CSS Images 3 §5.5–§5.6): `object-fit`,
//! `object-position`. A position is geometry, so a pixel length is
//! rejected (DESIGN, "Pixel lengths select, cells measure").

use super::numeric::components;
use crate::layout::{ObjectFit, ObjectPosition};
use crate::parse::token::Token;

/// `object-fit: fill | contain | cover | none | scale-down`.
pub fn parse_object_fit(value: &[Token]) -> Option<ObjectFit> {
    let [Token::Ident(k)] = value else {
        return None;
    };
    ObjectFit::KEYWORDS
        .iter()
        .find(|(name, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, f)| *f)
}

/// `object-position: <position>`.
pub fn parse_object_position(value: &[Token]) -> Option<ObjectPosition> {
    let [x, y] = super::position::position(&components(value)?)?;
    Some(ObjectPosition { x, y })
}
