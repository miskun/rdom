//! The colors a `<canvas>` drawing has from CSS: what
//! [`RenderContext::color`](super::RenderContext::color) and
//! [`PixelContext::color`](super::PixelContext::color) read.

use std::cell::RefCell;
use std::rc::Rc;

use rdom_core::{Dom, NodeId};
use rdom_style::backend::SubstitutionContext;
use rdom_style::property_dispatch;

use crate::ext::TuiExt;
use crate::node::TuiNodeExt;
use crate::render::compose::{canvas_fg, rgb_of};
use crate::style::cascade::CascadeExt;
use crate::style::{ComputedStyle, VarMap};
use crate::{Color, ColorContext, ColorScheme, TuiColor, TuiStyle};

/// A canvas's computed style and used color scheme.
#[derive(Debug, Clone)]
pub(crate) struct Palette {
    style: Rc<ComputedStyle>,
    scheme: ColorScheme,
}

impl Palette {
    /// `canvas`'s; `None` before a cascade.
    pub(crate) fn of(dom: &Dom<TuiExt>, canvas: NodeId) -> Option<Self> {
        let style = dom.node(canvas).computed_rc()?;
        let scheme = style.color_scheme.used(dom.color_scheme());
        Some(Palette { style, scheme })
    }

    fn vars(&self) -> &VarMap {
        let style = &self.style;
        style.animated_vars.as_ref().unwrap_or(&style.vars)
    }

    /// `css` as the value of a `color` declaration on the canvas, `None`
    /// where that is no color.
    fn specified(&self, css: &str) -> Option<TuiColor> {
        let mut style = TuiStyle::new();
        property_dispatch::set("color", css, &mut style).ok()?;
        let style = style.substituted(self.vars(), &SubstitutionContext::new());
        style.fg?.as_specified().cloned()
    }

    fn resolve(&self, color: &TuiColor) -> Option<Color> {
        let cx = ColorContext::new(self.style.fg).with_scheme(self.scheme);
        color.resolve(self.vars(), &cx)
    }

    /// `css` as a cell shows it: the terminal's own colors stay its own.
    pub(crate) fn cell(&self, css: &str) -> Option<Color> {
        self.resolve(&self.specified(css)?)
    }

    /// `css` as a pixel, `[r, g, b, a]`: the terminal's own colors are what
    /// rdom takes them for ([`ColorScheme::canvas`]).
    pub(crate) fn pixel(&self, css: &str) -> Option<[u8; 4]> {
        let specified = self.specified(css)?;
        let color = match specified {
            TuiColor::System(s) => s.definite(self.scheme),
            other => canvas_fg(self.resolve(&other)?, self.scheme),
        };
        let (r, g, b) = rgb_of(color);
        Some([r, g, b, color.alpha()])
    }
}

/// The colors a drawing asked for and got: it is drawn again when it would
/// get others.
#[derive(Debug, Default)]
pub(crate) struct Asked(RefCell<Vec<(String, Option<[u8; 4]>)>>);

impl Asked {
    pub(crate) fn note(&self, css: &str, got: Option<[u8; 4]>) {
        let mut asked = self.0.borrow_mut();
        if !asked.iter().any(|(a, _)| a == css) {
            asked.push((css.to_owned(), got));
        }
    }

    /// Whether `palette` still gives the same.
    pub(crate) fn holds(&self, palette: Option<&Palette>) -> bool {
        let now = |css: &str| palette?.pixel(css);
        self.0.borrow().iter().all(|(css, got)| now(css) == *got)
    }
}
