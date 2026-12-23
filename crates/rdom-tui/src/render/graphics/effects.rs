//! Effects on an image's pixels: a filtered or faded surface is one of its
//! own, derived from the one it changes and remembered there, so an effect
//! that stays the same is worked out and sent once.

use std::sync::Arc;

use super::{CellImage, Surface};
use crate::layout::FilterList;
use crate::render::compose::{alpha_blend, canvas_bg, rgb_of};
use crate::style::Color;
use rdom_style::color::ColorScheme;

/// One change to every pixel of a surface.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Edit {
    /// The color functions of a `filter`; alpha kept.
    Filter(FilterList<Color>),
    /// Alpha times this: `opacity`.
    Fade(f32),
    /// The pixels over a color, opaque from then on.
    Over([u8; 3]),
    /// This color laid over them at this alpha, theirs kept: a selection's.
    Tint([u8; 3], f32),
}

/// The most colors one surface is laid over, the last frame's among them:
/// four that change at once. Each is a surface to send, and a gradient
/// behind a clear pixel has one a cell.
const MAX_OVER: usize = 8;

impl Edit {
    pub(super) fn apply(&self, rgba: &mut [u8]) {
        for p in rgba.chunks_exact_mut(4) {
            match self {
                Edit::Filter(_) if p[3] == 0 => {}
                Edit::Filter(list) => {
                    let (r, g, b) = list.filter_rgb((p[0], p[1], p[2]));
                    p[..3].copy_from_slice(&[r, g, b]);
                }
                Edit::Fade(alpha) => p[3] = (f32::from(p[3]) * alpha).round() as u8,
                Edit::Over(under) => {
                    let a = f32::from(p[3]) / 255.0;
                    for (c, u) in p.iter_mut().zip(under) {
                        *c = (f32::from(*c) * a + f32::from(*u) * (1.0 - a)).round() as u8;
                    }
                    p[3] = u8::MAX;
                }
                Edit::Tint(color, alpha) => {
                    for (c, t) in p.iter_mut().zip(color) {
                        *c = (f32::from(*t) * alpha + f32::from(*c) * (1.0 - alpha)).round() as u8;
                    }
                }
            }
        }
    }
}

/// Whether anything but its parent's memory holds `s` or what was derived
/// from it: a cell of a frame.
fn shown(s: &Arc<Surface>) -> bool {
    Arc::strong_count(s) > 1 || s.derived().iter().any(shown)
}

impl Surface {
    /// This surface with `edit` made to it: the same one while a frame
    /// shows it. `None` for a color past [`MAX_OVER`].
    pub(super) fn edited(&self, edit: Edit) -> Option<Arc<Surface>> {
        let mut derived = self.derived();
        if let Some(s) = derived.iter().find(|s| s.edits.last() == Some(&edit)) {
            return Some(s.clone());
        }
        derived.retain(shown);
        let over = |e: Option<&Edit>| matches!(e, Some(Edit::Over(_)));
        let laid = derived.iter().filter(|s| over(s.edits.last())).count();
        if over(Some(&edit)) && laid >= MAX_OVER {
            return None;
        }
        let mut edits = self.edits.clone();
        edits.push(edit);
        let s = Arc::new(Surface {
            drawn: self.drawn.clone(),
            ..Surface::with(self.line, self.data.clone(), self.object, self.size, edits)
        });
        derived.push(s.clone());
        Some(s)
    }
}

impl CellImage {
    /// The surface over `beneath`, opaque.
    fn over_beneath(&self, scheme: ColorScheme) -> Option<Arc<Surface>> {
        let (r, g, b) = rgb_of(canvas_bg(self.beneath, scheme));
        self.surface.edited(Edit::Over([r, g, b]))
    }

    /// The image through `list`; the background beneath too where the
    /// filtered element painted it, or where the filter is on `everything`.
    pub(crate) fn filtered(
        &self,
        list: &FilterList<Color>,
        everything: bool,
        scheme: ColorScheme,
    ) -> Option<CellImage> {
        let mut out = self.clone();
        if !list.maps_colors() {
            return Some(out);
        }
        if !self.opaque && (self.beneath_painted || everything) {
            // Together: a function that clamps maps a blend otherwise than
            // its two colors.
            out.surface = self.over_beneath(scheme)?;
            out.opaque = true;
        }
        out.surface = out.surface.edited(Edit::Filter(list.clone()))?;
        Some(out)
    }

    /// The image under `color` at `alpha`, what its clear pixels show too.
    pub(crate) fn tinted(&self, color: Color, alpha: f32, scheme: ColorScheme) -> Option<Self> {
        let (r, g, b) = rgb_of(color);
        Some(CellImage {
            surface: self.surface.edited(Edit::Tint([r, g, b], alpha))?,
            beneath: alpha_blend(color, alpha, canvas_bg(self.beneath, scheme)),
            ..self.clone()
        })
    }

    /// The image at `alpha` over a cell of the background `backdrop`. What
    /// its clear pixels showed — `beneath`, when the faded group painted it
    /// — fades with it.
    pub(crate) fn faded(
        &self,
        alpha: f32,
        backdrop: Color,
        scheme: ColorScheme,
    ) -> Option<CellImage> {
        let under = canvas_bg(self.beneath, scheme);
        let surface = if self.opaque || under == canvas_bg(backdrop, scheme) {
            self.surface.clone()
        } else {
            self.over_beneath(scheme)?
        };
        Some(CellImage {
            surface: surface.edited(Edit::Fade(alpha))?,
            beneath: backdrop,
            opaque: false,
            ..self.clone()
        })
    }
}
