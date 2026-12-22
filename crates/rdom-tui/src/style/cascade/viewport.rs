//! The document's viewport (CSS Values 4 §6.1.2: viewport-percentage
//! lengths are relative to the initial containing block, the size of
//! the viewport the document is presented in).
//!
//! Stored as document data (`rdom_core::Dom::set_document_data`), so
//! every cascade form reads the same size: `CascadeExt::set_viewport`
//! sets it, `LayoutExt::layout_dom(area)` records its area, the `App`
//! sets its terminal's size each frame. 0 × 0 until one of them runs —
//! and until then the media size features are unknown
//! (`has_document_viewport`).

use rdom_core::Dom;
use rdom_style::calc::Viewport;

use crate::ext::TuiExt;

/// The document-data slot holding the viewport.
#[derive(Debug, Clone, Copy)]
struct DocumentViewport(Viewport);

/// The viewport `dom`'s style resolves against.
pub(crate) fn document_viewport(dom: &Dom<TuiExt>) -> Viewport {
    dom.document_data::<DocumentViewport>()
        .map_or_else(Viewport::default, |v| v.0)
}

/// Set the viewport `dom`'s style resolves against.
pub(crate) fn set_document_viewport(dom: &mut Dom<TuiExt>, viewport: Viewport) {
    match dom.document_data_mut::<DocumentViewport>() {
        Some(slot) => slot.0 = viewport,
        None => {
            dom.set_document_data(DocumentViewport(viewport));
        }
    }
}

/// How the terminal shows pictures (IMAGES). The document data an `App`
/// keeps it in; paint reads it, layout never does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageOutput {
    /// A cell's width and height in pixels, neither 0.
    pub(crate) cell: (u16, u16),
    /// Real pixels, not half blocks.
    pub(crate) pixels: bool,
}

impl Default for ImageOutput {
    fn default() -> Self {
        ImageOutput {
            cell: (8, 16),
            pixels: false,
        }
    }
}

impl ImageOutput {
    /// How much taller the cells are than the twice-as-tall-as-wide ones
    /// layout sizes images by: what an image's shape on the screen is
    /// corrected by.
    pub(crate) fn stretch(self) -> f64 {
        f64::from(self.cell.1) / (2.0 * f64::from(self.cell.0))
    }
}

/// How `dom`'s terminal shows pictures; the default until an `App` says.
pub(crate) fn image_output(dom: &Dom<TuiExt>) -> ImageOutput {
    dom.document_data().copied().unwrap_or_default()
}

/// Set how the terminal shows pictures; whether that changed.
pub(crate) fn set_image_output(dom: &mut Dom<TuiExt>, cell: (u16, u16), pixels: bool) -> bool {
    let output = ImageOutput {
        cell: (cell.0.max(1), cell.1.max(1)),
        pixels,
    };
    let changed = image_output(dom) != output;
    dom.set_document_data(output);
    changed
}

/// Whether a viewport was ever given (`set_viewport`, a layout, an `App`
/// frame): before it, the media size features are unknown
/// (`MediaEnvironment::viewport_known`, C14G-CONDITIONAL-SPEC).
pub(crate) fn has_document_viewport(dom: &Dom<TuiExt>) -> bool {
    dom.document_data::<DocumentViewport>().is_some()
}
