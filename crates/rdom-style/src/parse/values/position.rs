//! `<position>` (CSS Values 4 §8.3) in cells and percentages: one value,
//! two, or two edges each with an offset from it.

use super::numeric::{LengthPercentage, Range, cells_i32, length_percentage};
use crate::calc::{CalcExpr, CalcOp};
use crate::layout::Length;
use crate::parse::token::Token;

/// One component: a keyword on the axes it may name, or a length.
enum Part {
    /// `left` / `right`: a percentage across.
    Across(f64),
    /// `top` / `bottom`: a percentage down.
    Down(f64),
    Center,
    Length(Length),
}

fn percent(p: f64) -> Length {
    Length::calc(CalcExpr::Percent(p))
}

fn read(c: &[Token]) -> Option<Part> {
    if let [Token::Ident(k)] = c {
        return Some(match k.to_ascii_lowercase().as_str() {
            "left" => Part::Across(0.0),
            "right" => Part::Across(100.0),
            "top" => Part::Down(0.0),
            "bottom" => Part::Down(100.0),
            "center" => Part::Center,
            _ => return None,
        });
    }
    Some(Part::Length(match length_percentage(c, Range::Any)? {
        LengthPercentage::Integer(n) => Length::Cells(n),
        LengthPercentage::Cells(v) => Length::Cells(cells_i32(v)),
        LengthPercentage::Expr(e) => Length::calc(e),
    }))
}

/// `offset` in from the edge at `edge` percent: from the far one,
/// `calc(100% - offset)`.
fn from_edge(edge: f64, offset: Length) -> Option<Length> {
    if edge == 0.0 {
        return Some(offset);
    }
    let offset = match offset {
        Length::Cells(n) => CalcExpr::Length(n),
        Length::Calc(e) => match &*e {
            CalcExpr::Percent(p) => return Some(percent(edge - p)),
            e => e.clone(),
        },
        Length::Auto => return None,
    };
    Some(Length::calc(CalcExpr::Binary {
        op: CalcOp::Sub,
        lhs: Box::new(CalcExpr::Percent(edge)),
        rhs: Box::new(offset),
    }))
}

/// A `<position>`'s components as `[x, y]`. Two keywords go in either
/// order; beside a length the first value is across, the second down.
pub(super) fn position(parts: &[&[Token]]) -> Option<[Length; 2]> {
    use Part::{Across, Center, Down, Length as Len};
    let centre = || percent(50.0);
    match parts {
        [a] => Some(match read(a)? {
            Across(p) => [percent(p), centre()],
            Down(p) => [centre(), percent(p)],
            Center => [centre(), centre()],
            Len(l) => [l, centre()],
        }),
        [a, b] => {
            let (a, b) = match (read(a)?, read(b)?) {
                (a @ (Down(_) | Center), b @ (Across(_) | Center)) => (b, a),
                pair => pair,
            };
            let x = match a {
                Across(p) => percent(p),
                Center => centre(),
                Len(l) => l,
                Down(_) => return None,
            };
            let y = match b {
                Down(p) => percent(p),
                Center => centre(),
                Len(l) => l,
                Across(_) => return None,
            };
            Some([x, y])
        }
        [a, ao, b, bo] => {
            let (Len(ao), Len(bo)) = (read(ao)?, read(bo)?) else {
                return None;
            };
            match (read(a)?, read(b)?) {
                (Across(x), Down(y)) => Some([from_edge(x, ao)?, from_edge(y, bo)?]),
                (Down(y), Across(x)) => Some([from_edge(x, bo)?, from_edge(y, ao)?]),
                _ => None,
            }
        }
        _ => None,
    }
}
