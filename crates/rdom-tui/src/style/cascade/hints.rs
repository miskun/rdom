//! Presentational hints (CSS Cascade 4 §6.4.4): attributes HTML maps to
//! CSS declarations of the author origin with specificity zero, before
//! every author rule. rdom maps the list attributes (HTML §15.3.8):
//!
//! - `<ol start=N>`: `counter-reset: list-item N-1`, or with `reversed`
//!   `counter-reset: reversed(list-item) N+1`;
//! - `<li value=N>`: `counter-set: list-item N`;
//! - `<ol type>` / `<li type>`: `1`, `a`, `A`, `i`, `I` → `list-style-type`
//!   `decimal`, `lower-alpha`, `upper-alpha`, `lower-roman`, `upper-roman`,
//!   matched case-sensitively; `<ul type>` / `<li type>`: `none`, `disc`,
//!   `circle`, `square`, matched ASCII case-insensitively.
//!
//! And an `<img>`'s dimension attributes (HTML §15.4.3): `width` /
//! `height` in pixels, eight a column and sixteen a row (IMAGES), or in
//! percent.
//!
//! (`ol[reversed]` without `start` is the UA rule `counter-reset:
//! reversed(list-item)`. HTML §15.3.8 writes the `type` mappings as
//! selectors with the `s` / `i` attribute flags — `ol[type=a s]` — that
//! are "expected to apply, as presentational hints"; this module is that
//! mapping, comparing the values as the flags say.)

use rdom_core::{Dom, NodeId};

use crate::ext::TuiExt;
use crate::layout::{ListStyleType, Size};
use crate::style::{CounterOp, CounterStyle, TuiStyle};

/// The presentational hints of the element `id`, `None` when it has
/// none (the common case: one tag comparison).
pub(super) fn presentational_hints(dom: &Dom<TuiExt>, id: NodeId) -> Option<TuiStyle> {
    let node = dom.node(id);
    let tag = node.tag_name()?;
    let mut style: Option<TuiStyle> = None;
    let mut hint = |f: &dyn Fn(TuiStyle) -> TuiStyle| {
        style = Some(f(style.take().unwrap_or_default()));
    };
    match tag {
        "ol" => {
            if let Some(start) = node.get_attribute("start").and_then(parse_html_integer) {
                let op = if node.get_attribute("reversed").is_some() {
                    CounterOp::reversed("list-item", Some(start.saturating_add(1)))
                } else {
                    CounterOp::new("list-item", start.saturating_sub(1))
                };
                hint(&|s| s.counter_reset(vec![op.clone()]));
            }
        }
        "li" => {
            if let Some(value) = node.get_attribute("value").and_then(parse_html_integer) {
                hint(&|s| s.counter_set(vec![CounterOp::new("list-item", value)]));
            }
        }
        "ul" => {}
        "img" => {
            let size = |name, pixels| {
                node.get_attribute(name)
                    .and_then(|v| parse_html_dimension(v, pixels))
            };
            if let Some(width) = size("width", 8.0) {
                hint(&|s| s.width(width.clone()));
            }
            if let Some(height) = size("height", 16.0) {
                hint(&|s| s.height(height.clone()));
            }
        }
        _ => return None,
    }
    if let Some(list_type) = node.get_attribute("type").and_then(|t| list_type(tag, t)) {
        hint(&|s| s.list_style_type(list_type.clone()));
    }
    style
}

/// HTML §15.3.8's `type` attribute mapping for the list element `tag`: the
/// ordinal keywords on `ol` and `li` (case-sensitive), the bullet keywords
/// on `ul` and `li` (ASCII case-insensitive).
fn list_type(tag: &str, value: &str) -> Option<ListStyleType> {
    let named = |name| Some(ListStyleType::Style(CounterStyle::named(name)));
    let ordinal = match value {
        "1" => Some("decimal"),
        "a" => Some("lower-alpha"),
        "A" => Some("upper-alpha"),
        "i" => Some("lower-roman"),
        "I" => Some("upper-roman"),
        _ => None,
    };
    if let Some(name) = ordinal.filter(|_| matches!(tag, "ol" | "li")) {
        return named(name);
    }
    if !matches!(tag, "ul" | "li") {
        return None;
    }
    if value.eq_ignore_ascii_case("none") {
        return Some(ListStyleType::None);
    }
    ["disc", "circle", "square"]
        .into_iter()
        .find(|k| value.eq_ignore_ascii_case(k))
        .and_then(named)
}

/// HTML §2.3.4.4 "rules for parsing dimension values": a number with an
/// optional fraction, then `%` or anything else. Lengths are in cells of
/// `pixels` image pixels, at least one unless the length is zero.
fn parse_html_dimension(s: &str, pixels: f32) -> Option<Size> {
    let s = s.trim_start_matches([' ', '\t', '\n', '\u{c}', '\r']);
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(s);
    if end == 0 {
        return None;
    }
    if s[end..].starts_with('.') {
        end += 1 + digits(&s[end + 1..]);
    }
    let value: f32 = s[..end].parse().ok()?;
    if s[end..].starts_with('%') {
        return Some(Size::Percent(value));
    }
    let least = if value > 0.0 { 1.0 } else { 0.0 };
    // Saturating: an absurd length is the longest one.
    Some(Size::Fixed((value / pixels).round().max(least) as u16))
}

/// HTML §2.3.4.1 "rules for parsing integers": leading ASCII whitespace
/// skipped, an optional `-` / `+`, then at least one ASCII digit; what
/// follows the digits is ignored. Clamped to `i32`.
pub(super) fn parse_html_integer(s: &str) -> Option<i32> {
    let s = s.trim_start_matches([' ', '\t', '\n', '\u{c}', '\r']);
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let end = digits
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let mut value: i64 = 0;
    for b in digits[..end].bytes() {
        value = (value * 10 + i64::from(b - b'0')).min(i64::from(i32::MAX) + 1);
    }
    let value = if negative { -value } else { value };
    Some(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

#[cfg(test)]
mod tests {
    use super::parse_html_integer;

    /// HTML §2.3.4.1.
    #[test]
    fn html_integers_parse_leniently() {
        assert_eq!(parse_html_integer("5"), Some(5));
        assert_eq!(parse_html_integer("  -2xyz"), Some(-2));
        assert_eq!(parse_html_integer("+7"), Some(7));
        assert_eq!(parse_html_integer("x"), None);
        assert_eq!(parse_html_integer("-"), None);
        assert_eq!(parse_html_integer(""), None);
        assert_eq!(parse_html_integer("99999999999999"), Some(i32::MAX));
        assert_eq!(parse_html_integer("-99999999999999"), Some(i32::MIN));
    }
}
