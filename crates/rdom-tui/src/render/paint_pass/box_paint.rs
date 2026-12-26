//! One element's paint: its own box — outer shadows, background, inset
//! shadows, border (`paint_box`) — and its content — a canvas callback,
//! an inline formatting context, or `::before` / own text / `::after`,
//! its in-flow children and anonymous blocks, then its scrollbars
//! (`paint_content`). The order between boxes, and which phase paints a
//! box's own box and which its content, is `stacking_walk`'s.

use crate::capture::PaintPart;
use rdom_core::{Dom, NodeId, NodeType};

use super::background::paint_background;
use super::border::paint_border_sides;
use super::inline_paint::paint_selected_replaced;
use super::inline_paint::{
    paint_anonymous_blocks, paint_caret_if_editable, paint_ifc, paint_inline_content,
};
use super::layout_rect_to_grid;
use super::scrollbar;
use super::shadow;
use super::stacking_walk::recurse_children;
use crate::ext::TuiExt;
use crate::layout::{Display, LayoutRect};
use crate::node::TuiNodeExt;
use crate::render::layout_pass::is_ifc_block;
use crate::render::stacking::children_clip;
use crate::render::{Buffer, Rect, pixels};
use crate::runtime::builtins::canvas;
use crate::style::{Color, ComputedStyle};

/// What [`box_frame`] hands to [`paint_content`]: the computed style (a
/// running transition's values included), the border and content rects and the
/// clip the content paints into.
pub(super) struct BoxFrame {
    computed: ComputedStyle,
    outer: LayoutRect,
    inner: LayoutRect,
    pub(super) children_clip: Rect,
    /// The box is drawn (`visibility: visible`, CSS Display 3 §4). A
    /// hidden box paints nothing of its own — no shadow, background,
    /// border, text, canvas or scrollbar — while its descendants paint
    /// by their own `visibility`.
    visible: bool,
}

/// An element's box as paint reads it — its computed style (running
/// transitions' values included), its rects, whether it is drawn and
/// the clip its content paints into (CSS Overflow 3 §3,
/// `stacking::children_clip`). `None` for non-elements and `display:
/// none`, which paint nothing and have no content to paint.
pub(super) fn box_frame(dom: &Dom<TuiExt>, id: NodeId, clip: Rect) -> Option<BoxFrame> {
    if dom.node(id).node_type() != NodeType::Element {
        return None;
    }

    // A running transition's values are in the computed style.
    let computed = dom
        .node(id)
        .computed()
        .cloned()
        .unwrap_or_else(ComputedStyle::initial);

    // `display: none` — element takes no space and neither it
    // nor its children paint. Matches CSS semantics.
    if computed.display == Display::None {
        return None;
    }

    // A table with captions paints its box between them (CSS 2.1 §17.4):
    // its border and background are its table box's, as layout kept it.
    let outer = dom
        .node(id)
        .ext()
        .map(crate::ext::TuiExt::border_box)
        .unwrap_or_default();
    let inner = dom.node(id).content_layout_rect().unwrap_or(outer);
    let visible = crate::render::visibility::shows(dom, id, crate::ext::StyleSlot::Host);
    // Inner paint (text + pseudo-elements + children) happens in
    // `content_layout`, clipped by the element's overflow mode at the
    // padding-box edge per CSS Overflow 3 §3 (`stacking::children_clip`).
    let children_clip = children_clip(dom, id, &computed, clip);
    Some(BoxFrame {
        computed,
        outer,
        inner,
        children_clip,
        visible,
    })
}

/// Paint an element's own box — outer shadows, background fill, inset
/// shadows and border (CSS Backgrounds 3 §7.2: the shadows with the
/// background) — and hand back its [`BoxFrame`]. In-flow block-level
/// boxes do this in their paint unit's background phase
/// (`stacking_walk`), before any of its inline content.
pub(super) fn paint_box(
    dom: &Dom<TuiExt>,
    id: NodeId,
    buf: &mut Buffer,
    clip: Rect,
) -> Option<BoxFrame> {
    let frame = box_frame(dom, id, clip)?;
    // CSS 2.1 §17.6.1.1: an empty cell under `empty-cells: hide` draws no
    // border or background.
    if !frame.visible || crate::render::layout_pass::hides_empty_cell(dom, id) {
        return Some(frame);
    }
    // A box a fragmented flow split (CSS Fragmentation 3 §5.4, `slice`):
    // each fragment draws the unfragmented box at its place, cut at its
    // breaks — rows outside a fragment's are another fragment's, while
    // what reaches past the box's own first and last edges (a shadow, an
    // outline) stays.
    if let Some(ext) = dom.node(id).ext()
        && let Some(fragments) = ext.box_fragments()
    {
        let n = fragments.list.len();
        for (i, f) in fragments.drawn(ext.layout).enumerate() {
            // A cloned box draws whole in each (§5.4 `clone`).
            let band = if fragments.clone {
                clip
            } else {
                rows_band(clip, f.rows, i == 0, i + 1 == n)
            };
            paint_own_box(
                dom,
                id,
                buf,
                &frame.computed,
                f.border_box,
                f.content_box,
                band,
            );
        }
        return Some(frame);
    }
    paint_own_box(
        dom,
        id,
        buf,
        &frame.computed,
        frame.outer,
        frame.inner,
        clip,
    );
    Some(frame)
}

/// `clip` cut to the rows of `rows` — open above the first fragment and
/// below the last.
fn rows_band(clip: Rect, rows: LayoutRect, first: bool, last: bool) -> Rect {
    let top = if first {
        i32::from(clip.y)
    } else {
        rows.y.max(i32::from(clip.y))
    };
    let bottom = if last {
        i32::from(clip.bottom())
    } else {
        (rows.y + i32::from(rows.height)).min(i32::from(clip.bottom()))
    };
    if bottom <= top {
        return Rect::new(clip.x, clip.y, clip.width, 0);
    }
    Rect::new(clip.x, top as u16, clip.width, (bottom - top) as u16)
}

/// [`paint_box`]'s drawing of the box `outer` (content box `inner`)
/// styled `computed` into `clip`.
fn paint_own_box(
    dom: &Dom<TuiExt>,
    id: NodeId,
    buf: &mut Buffer,
    computed: &ComputedStyle,
    outer: LayoutRect,
    inner: LayoutRect,
    clip: Rect,
) {
    // 0. Outer shadows, under the background (CSS Backgrounds 3 §6.1);
    // they may show while the box itself is outside the clip.
    buf.painting(Some(id), PaintPart::Shadow, |buf| {
        shadow::paint_outer_shadows(buf, computed, outer, clip)
    });
    // The outline (CSS UI 4 §5), drawn when the stacking context ends.
    super::outline::defer(dom, id, buf, computed, outer, clip);

    // Fast path: element entirely outside the clip.
    let Some(outer_grid) = layout_rect_to_grid(outer, clip) else {
        // Its box is off-screen; its content may still show (a scrolled-
        // off parent's visible children, `overflow: visible`).
        return;
    };
    // 1. Background fill over the `background-clip` box: an opaque
    // fill that clears glyphs from earlier paints (full CSS
    // occlusion). `opacity` is applied when the stacking context's
    // layer composites back, not here. See `background.rs`.
    // Tree rows defer their background to the guide pass
    // (`tree_guides`), which fills the FULL row — including the
    // guide gutter to the left of the indented box — so the
    // `aria-selected` / cursor highlight spans edge to edge. A
    // normal box fill here would both stop at the indented box's
    // left edge AND tint the whole open subtree (the box
    // contains the nested group).
    // The element whose background the canvas took paints none of its
    // own (CSS Backgrounds 3 §2.11.2, `canvas`).
    let is_tree_row = dom.node(id).get_attribute("role") == Some("treeitem");
    if !is_tree_row && !super::canvas::takes_background(dom, id) {
        buf.painting(Some(id), PaintPart::Background, |buf| {
            paint_background(buf, computed, outer, inner, clip)
        });
    }
    // Inset shadows, above the background and below the border.
    buf.painting(Some(id), PaintPart::Shadow, |buf| {
        shadow::paint_inset_shadows(buf, computed, outer, clip)
    });

    // 2. Border. Writes per-cell × per-direction `BorderContribution`s
    // into `buf.border_dirs`; the joiner reads them after the
    // walk and emits the right glyph + color. The origin carries
    // the §11.5 priority ("child wins over ancestor", then "earlier
    // DOM order wins") and the collapse group it resolves in
    // (`border_scope`).
    let origin = super::border_scope::origin_of(dom, id);
    if !computed.border.is_empty() {
        buf.painting(Some(id), PaintPart::Border, |buf| {
            paint_border_sides(buf, computed, outer, outer_grid, clip, origin)
        });
    }
    // 3. A multi-column container's rules, just above its border (CSS
    // Multi-column 1 §4).
    if computed.is_multicol_container() {
        buf.painting(Some(id), PaintPart::ColumnRule, |buf| {
            super::column_rule::paint(dom, id, buf, computed, outer, clip, origin)
        });
    }
}

/// Paint an element's content: its canvas callback, or its inline
/// formatting context, or `::before` / own text / `::after` plus its
/// in-flow children and anonymous blocks; then its scrollbars. The
/// caller exits `frame.saved_ctx` afterwards.
pub(super) fn paint_content(
    dom: &Dom<TuiExt>,
    id: NodeId,
    buf: &mut Buffer,
    clip: Rect,
    viewport: Rect,
    frame: &BoxFrame,
) {
    let computed = &frame.computed;
    let inner = frame.inner;
    let children_clip = frame.children_clip;

    // A replaced element's content is its pixels (IMAGES).
    if let Some(slot) = crate::runtime::builtins::image::shown(dom, id) {
        if frame.visible {
            let stretch = crate::style::cascade::image_output(dom).stretch();
            let object = pixels::object_rect(&slot.data, computed, stretch, inner);
            buf.painting(Some(id), PaintPart::Content, |buf| {
                pixels::paint(id, slot, object, inner, children_clip, buf)
            });
            paint_selected_replaced(dom, id, (inner, children_clip), buf);
        }
        return;
    }

    // C.9 `<canvas>` escape hatch: when an element has a
    // registered canvas paint callback, invoke it with a bounded
    // `RenderContext` instead of running the normal inline paint
    // path + child recursion. No callback → fall through to the
    // normal paint (HTML fallback-content behavior).
    // Its pixels (`canvas::set_pixels`) lie beneath the callback's cells.
    let drawing = canvas::pixels::shown(dom, id);
    let cells = dom.node(id).ext().and_then(|e| e.canvas_paint.clone());
    if drawing.is_some() || cells.is_some() {
        if !frame.visible {
            return;
        }
        buf.painting(Some(id), PaintPart::Content, |buf| {
            let size = (inner.width, inner.height);
            if let Some(slot) = drawing.and_then(|d| d.picture(dom, id, size)) {
                let whole = [0.0, 0.0, f64::from(size.0), f64::from(size.1)];
                pixels::paint(id, &slot, whole, inner, children_clip, buf);
            }
            let Some(paint) = cells else { return };
            let mut ctx = canvas::RenderContext::new(
                buf,
                inner.x,
                inner.y,
                inner.width,
                inner.height,
                children_clip,
            )
            .styled_as(dom, id);
            paint.call(dom, &mut ctx);
        });
        paint_selected_replaced(dom, id, (inner, children_clip), buf);
        buf.painting(Some(id), PaintPart::Scrollbar, |buf| {
            scrollbar::paint_scrollbars(dom, id, computed, buf, clip)
        });
        return;
    }

    // IFC block: paint the inline formatting context (interleaved
    // text + inline element children, each with its own cascaded
    // style) and skip both the default own-text paint and child
    // recursion.
    if is_ifc_block(dom, id) {
        // Text rows are addressed through the *scrolled* content rect so
        // a scroll container's first `scroll_y` lines sit above the port.
        let text_inner = crate::render::inline::scrolled_content_rect(dom, id).unwrap_or(inner);
        buf.painting(Some(id), PaintPart::Content, |buf| {
            paint_ifc(dom, id, text_inner, buf, children_clip, viewport)
        });
        // Caret overlay — paint at the end so it sits on top of
        // every fragment in the inline flow. IFC blocks always have
        // an `inline_layout`, so this fires unconditionally.
        buf.painting(Some(id), PaintPart::Caret, |buf| {
            paint_caret_if_editable(dom, buf, id, children_clip)
        });
        // Scrollbar overlay — on top of any content that might
        // have leaked into the gutter (it can't, but paint order
        // still puts scrollbars last so any future strategy
        // change stays correct). `clip` (the incoming clip, NOT
        // children_clip) so the scrollbar can sit in the gutter
        // which is outside children_clip when overflow clips.
        if frame.visible {
            buf.painting(Some(id), PaintPart::Scrollbar, |buf| {
                scrollbar::paint_scrollbars(dom, id, computed, buf, clip)
            });
        }
        return;
    }

    // Compute ::before / own text / ::after paint positions.
    let text_inner = crate::render::inline::scrolled_content_rect(dom, id).unwrap_or(inner);
    buf.painting(Some(id), PaintPart::Content, |buf| {
        paint_inline_content(
            dom,
            id,
            computed,
            text_inner,
            buf,
            (children_clip, viewport),
        )
    });

    // Caret overlay for pure-text leaf blocks (e.g. <input>,
    // <textarea>) — they go through `paint_inline_content` rather
    // than `paint_ifc`, so the caret has to be painted at this call
    // site too. `paint_caret_if_editable` is a no-op for elements
    // that aren't the inline-flow container of the focused caret.
    if crate::render::inline::has_inline_layout(dom, id) {
        buf.painting(Some(id), PaintPart::Caret, |buf| {
            paint_caret_if_editable(dom, buf, id, children_clip)
        });
    }

    // Recurse into in-flow element children (they paint at their own
    // layouts).
    recurse_children(dom, id, buf, (children_clip, clip), viewport);

    // Paint each anonymous block box synthesized by the block
    // layout pass (BFC-1 phase 3). Anonymous boxes wrap runs of
    // inline-level children inside a block container that also
    // has block children; each carries its own `InlineLayout` +
    // rect on `TuiExt.anonymous_blocks`. No-op when the Vec is
    // empty (pure-flex, pure-IFC, or pure-block containers).
    // A generated flex item's own box, under its lines.
    super::generated_box::paint_generated_boxes(dom, id, buf, children_clip);
    buf.painting(Some(id), PaintPart::Content, |buf| {
        paint_anonymous_blocks(dom, id, buf, children_clip, viewport)
    });

    // A tree's guide lines, over its rows (they are part of its paint).
    if super::tree_guides::is_tree(dom, id) {
        buf.painting(Some(id), PaintPart::TreeGuide, |buf| {
            super::tree_guides::paint_tree_guides(dom, id, buf, children_clip)
        });
    }

    // Scrollbar overlay (after children so it sits on top if
    // anything encroached).
    if frame.visible {
        buf.painting(Some(id), PaintPart::Scrollbar, |buf| {
            scrollbar::paint_scrollbars(dom, id, computed, buf, clip)
        });
    }
}

/// True when `bg` fills a box: any color that is not fully transparent
/// (CSS Color 4 §6.3). `transparent` — `background-color`'s initial
/// value — leaves the cells to what is beneath; the terminal's default
/// background (`Color::Reset`, what `Canvas` and `reset` are) *paints*:
/// the cells are blanked in SGR 49, as a browser paints `Canvas`.
pub(crate) fn fills(bg: Color) -> bool {
    bg.alpha() > 0
}
