//! The replaced-element properties (CSS Images 3 §5.5–§5.6): `object-fit`
//! and `object-position` — their `set` and `serialize` arms.

use super::value_serializers::{serialize_length, specified};
use crate::parse::token::Token;
use crate::parse::values::{parse_object_fit, parse_object_position};
use crate::{TuiStyle, Value};

/// Parse and write one of the two names. `None` when `name` is neither;
/// `Some(None)` when its value is invalid.
pub(super) fn set(name: &str, value: &[Token], style: &mut TuiStyle) -> Option<Option<()>> {
    Some(match name {
        "object-fit" => {
            parse_object_fit(value).map(|v| style.image.object_fit = Some(Value::Specified(v)))
        }
        "object-position" => parse_object_position(value)
            .map(|v| style.image.object_position = Some(Value::Specified(v))),
        _ => return None,
    })
}

/// Serialize one of the two names. `None` when `name` is neither.
pub(super) fn serialize(name: &str, style: &TuiStyle) -> Option<Option<String>> {
    let i = &style.image;
    Some(match name {
        "object-fit" => i
            .object_fit
            .as_ref()
            .and_then(specified)
            .map(|f| f.keyword().to_string()),
        "object-position" => i
            .object_position
            .as_ref()
            .and_then(specified)
            .map(|p| format!("{} {}", serialize_length(&p.x), serialize_length(&p.y))),
        _ => return None,
    })
}
