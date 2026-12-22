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

/// The document-data slot holding a cell's width and height in pixels.
#[derive(Debug, Clone, Copy)]
struct CellPixels((u16, u16));

/// How much taller the terminal's cells are than the twice-as-tall-as-wide
/// ones layout sizes images by (IMAGES): what an image's shape on the
/// screen is corrected by. Never read by layout. 1 until an `App` says.
pub(crate) fn cell_stretch(dom: &Dom<TuiExt>) -> f64 {
    let (w, h) = dom.document_data::<CellPixels>().map_or((8, 16), |c| c.0);
    f64::from(h) / (2.0 * f64::from(w))
}

/// Set the size of the terminal's cells; whether their shape changed.
pub(crate) fn set_cell_pixels(dom: &mut Dom<TuiExt>, (w, h): (u16, u16)) -> bool {
    let before = cell_stretch(dom);
    dom.set_document_data(CellPixels((w.max(1), h.max(1))));
    cell_stretch(dom) != before
}

/// Whether a viewport was ever given (`set_viewport`, a layout, an `App`
/// frame): before it, the media size features are unknown
/// (`MediaEnvironment::viewport_known`, C14G-CONDITIONAL-SPEC).
pub(crate) fn has_document_viewport(dom: &Dom<TuiExt>) -> bool {
    dom.document_data::<DocumentViewport>().is_some()
}
