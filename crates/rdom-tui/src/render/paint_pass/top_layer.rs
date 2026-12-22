//! The document's top layer (CSS Position 4 "top layer"; HTML's modal
//! dialogs and showing popovers, `Dom::top_layer`): painted after the
//! whole document, bottom to top — each element's `::backdrop` over the
//! viewport, then the element as a stacking context of its own, clipped
//! by the viewport only. The stacking walk leaves these elements out
//! (`stacking::collect_layers`), so each paints once.

use crate::capture::PaintPart;
use rdom_core::{Dom, NodeId};

use crate::ext::TuiExt;
use crate::render::{Buffer, Rect};
use crate::style::ComputedStyle;

/// Paint every rendered top-layer element, in top-layer order, with its
/// `::backdrop` beneath it (CSS Pseudo-Elements 4 §4: one per element
/// rendered in the top layer).
pub(super) fn paint_top_layer(dom: &Dom<TuiExt>, buf: &mut Buffer, clip: Rect) {
    for &id in dom.top_layer() {
        if !is_rendered(dom, id) {
            continue;
        }
        if let Some(backdrop) = dom.node(id).ext().and_then(|e| e.computed_backdrop()) {
            buf.painting(Some(id), PaintPart::Backdrop, |buf| {
                fill_backdrop(buf, clip, backdrop)
            });
        }
        super::paint_stacking_context(dom, id, buf, clip, clip);
    }
}

/// Whether the top-layer element `id` generates a box: it and every
/// ancestor were cascaded to a `display` other than `none`.
pub(crate) fn is_rendered(dom: &Dom<TuiExt>, id: NodeId) -> bool {
    dom.node(id).ext().is_some_and(|e| e.computed.is_some()) && crate::node::is_rendered(dom, id)
}

/// Fill every cell of `clip` with the backdrop's bg. Uses
/// `Buffer::cell_mut` so the pre-existing symbols are preserved
/// underneath — a translucent backdrop tints them; apps that want a
/// solid wipe set an explicit `content: " "` override on `::backdrop`.
/// Its `color` paints nothing: it is the foreground of the backdrop's own
/// text (CSS 2.1 §14.1), which it has none of — and, inherited from the
/// dialog, it would recolor the page (ACID-FIX-13).
///
/// Its `backdrop-filter` (Filter Effects 2 §3) maps the page behind it
/// first — every cell of the viewport, the backdrop's border box — and its
/// `filter` (Filter Effects 1 §5) maps its own background before it is
/// painted (C15G-EFFECT-GAPS). The backdrop is no stacking context of the
/// document's, so this is the whole of its effects.
fn fill_backdrop(buf: &mut Buffer, clip: Rect, style: &ComputedStyle) {
    use crate::render::compose::{canvas_bg, canvas_fg};
    let scheme = buf.color_scheme();
    let behind = &style.effects.backdrop_filter;
    if behind.maps_colors() {
        buf.map_colors(
            clip,
            |_, _, _| (true, true, true),
            |_, c| super::effects::filtered(behind, 0, canvas_bg(c, scheme)),
            |_, c| super::effects::filtered(behind, 0, canvas_fg(c, scheme)),
            Some((behind, true)),
        );
    }
    let own = &style.effects.filter;
    let bg = if own.maps_colors() && style.bg.alpha() > 0 {
        super::effects::filtered(own, 0, canvas_bg(style.bg, scheme))
    } else {
        style.bg
    };
    // A translucent backdrop (`rgb(0 0 0 / 50%)`, the common web dim)
    // composites over the page (C3-ALPHA).
    buf.tint(clip, bg);
}
