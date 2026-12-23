//! Replaced elements — an `<img>` showing pixels (IMAGES): their natural
//! size and ratio, and the size their `auto` axes take from them (CSS 2.1
//! §10.3.2, §10.4, §10.6.2; CSS Sizing 4 §5.1).

use rdom_core::{Dom, NodeId};

use super::box_sizing::{Sizer, aspect_cross_from_main};
use super::intrinsic::Keywords;
use crate::ext::TuiExt;
use crate::layout::{
    Align, AspectRatio, Direction, Flow, MaxSize, MinSize, Position, Size, clamp_size,
};
use crate::node::TuiNodeExt;
use crate::runtime::builtins::image::{ImageSlot, shown};
use crate::style::ComputedStyle;

/// Whether `id` is a replaced element: it shows pixels.
pub(super) fn is_replaced(dom: &Dom<TuiExt>, id: NodeId) -> bool {
    shown(dom, id).is_some()
}

/// The ratio `id`'s `auto` axis follows: its `aspect-ratio`, or a replaced
/// element's natural one — which sizes the content box — where that is
/// `auto` or `auto && <ratio>`. `None` where neither gives one.
pub(super) fn used_ratio(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
) -> Option<AspectRatio> {
    let declared = computed.aspect_ratio.filter(|r| r.value().is_some());
    if declared.is_some_and(|r| !r.auto()) {
        return declared;
    }
    match shown(dom, id) {
        Some(image) => {
            let (w, h) = image.data.natural_cells();
            AspectRatio::new(w as f32, h as f32).map(|r| r.with_auto(true))
        }
        None => declared,
    }
}

/// `main` along `from` through `ratio` (`aspect_cross_from_main`). A
/// replaced element's natural size gives its natural one, each rounded
/// from its own pixels, and any size but nothing at least a cell: an image
/// is never lost to rounding.
pub(super) fn transfer(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    ratio: AspectRatio,
    (main, from): (u16, Direction),
    cb_width: u16,
) -> Option<u16> {
    let size = aspect_cross_from_main(main, ratio, from, computed, cb_width)?;
    let Some(image) = shown(dom, id) else {
        return Some(size);
    };
    let (width, height) = (
        Sizer::horizontal(computed, cb_width),
        Sizer::vertical(computed, cb_width),
    );
    let (natural_w, natural_h) = natural_size(image);
    let (from, to, natural_from, natural_to) = match from {
        Direction::Row => (width, height, natural_w, natural_h),
        Direction::Column => (height, width, natural_h, natural_w),
    };
    Some(if main <= from.chrome() {
        size
    } else if !authored_ratio(computed) && main == natural_from.saturating_add(from.chrome()) {
        natural_to.saturating_add(to.chrome())
    } else {
        size.max(to.chrome().saturating_add(1))
    })
}

/// An image's natural size in whole cells, half to even as the ratio
/// rounds, at least one each way.
fn natural_size(image: &ImageSlot) -> (u16, u16) {
    let (w, h) = image.data.natural_cells();
    let cells = |v: f64| v.round_ties_even().max(1.0) as u16;
    (cells(w), cells(h))
}

/// The border-box size of the replaced element `id` along `direction`
/// where that axis is `auto`; `None` for any other element. `cross` is
/// what a measurement is given of the other axis: the border-box width for
/// the height, and for the width of an absolutely positioned box its
/// containing block's height.
pub(super) fn auto_size(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    direction: Direction,
    cross: u16,
    cb_width: u16,
) -> Option<u16> {
    if !is_replaced(dom, id) {
        return None;
    }
    let row = direction == Direction::Row;
    let basis = match is_out_of_flow(computed) {
        true => row.then_some(cross),
        false => containing_height(dom, id),
    };
    let own = auto_sizes(dom, id, computed, basis, cb_width)?;
    if row {
        return Some(own.0);
    }
    let width = column_item_width(dom, id, computed, cross).unwrap_or(cross);
    // The height its `auto` width came from, not that width's again.
    if matches!(computed.width, Size::Auto) && width == own.0 {
        return Some(own.1);
    }
    let ratio = used_ratio(dom, id, computed)?;
    transfer(dom, id, computed, ratio, (width, Direction::Row), cb_width)
}

/// The border-box width of the replaced element `id` where its `width` is
/// `auto` (CSS 2.1 §10.3.2, §10.4): what a definite height, or the natural
/// one within `min-height` / `max-height`, gives through the ratio — the
/// natural width when they change nothing. Percentages resolve against
/// `basis`, the containing block's height when definite. `None` for any
/// other element.
pub(super) fn auto_width(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    basis: Option<u16>,
    cb_width: u16,
) -> Option<u16> {
    auto_sizes(dom, id, computed, basis, cb_width).map(|(width, _)| width)
}

/// [`auto_width`] and the border-box height it follows from.
fn auto_sizes(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    basis: Option<u16>,
    cb_width: u16,
) -> Option<(u16, u16)> {
    let ratio = used_ratio(dom, id, computed)?;
    let (natural_w, natural_h) = natural_size(shown(dom, id)?);
    let natural_w = natural_w.saturating_add(Sizer::horizontal(computed, cb_width).chrome());
    let sizer = Sizer::vertical(computed, cb_width);
    let through = |v| transfer(dom, id, computed, ratio, v, cb_width);
    let declared = match &computed.height {
        Size::Fixed(_) | Size::Percent(_) | Size::Calc(_) => computed.height.cells(basis),
        _ => None,
    }
    .map(|n| sizer.outer(n));
    let height = match declared {
        Some(h) => h,
        None if authored_ratio(computed) => through((natural_w, Direction::Row))?,
        None => natural_h.saturating_add(sizer.chrome()),
    };
    // Lengths and percentages only: an intrinsic limit is the image's own
    // height, which limits nothing.
    let min = match &computed.min_height {
        MinSize::Cells(_) | MinSize::Percent(_) | MinSize::Calc(_) => {
            computed.min_height.cells(basis)
        }
        _ => None,
    };
    let max = match &computed.max_height {
        MaxSize::Cells(_) | MaxSize::Percent(_) | MaxSize::Calc(_) => {
            computed.max_height.cells(basis)
        }
        _ => None,
    };
    let used = clamp_size(height, sizer.outer_opt(min), sizer.outer_opt(max));
    let width = if declared.is_none() && used == height {
        natural_w
    } else {
        through((used, Direction::Column))?
    };
    Some((width, used))
}

/// Whether the author's `aspect-ratio` stands in for the natural one.
fn authored_ratio(computed: &ComputedStyle) -> bool {
    computed
        .aspect_ratio
        .is_some_and(|r| r.value().is_some() && !r.auto())
}

fn is_out_of_flow(computed: &ComputedStyle) -> bool {
    matches!(computed.position, Position::Absolute | Position::Fixed)
}

/// Whether the replaced element `id` is compressible (CSS Sizing 3
/// §5.2.2): a percentage `width` or `max-width` lets it be as narrow as
/// its container, so it asks that container for nothing.
pub(super) fn is_compressible(dom: &Dom<TuiExt>, id: NodeId, computed: &ComputedStyle) -> bool {
    let width = match &computed.width {
        Size::Percent(_) => true,
        Size::Calc(e) => e.contains_percent(),
        _ => false,
    };
    let max_width = match &computed.max_width {
        MaxSize::Percent(_) => true,
        MaxSize::Calc(e) => e.contains_percent(),
        _ => false,
    };
    (width || max_width) && is_replaced(dom, id)
}

/// The height of the in-flow box `id`'s containing block, as
/// [`declared_height`] knows it. `None` for a grid item: its grid area's
/// is the grid's to say (`grid::arrange`).
fn containing_height(dom: &Dom<TuiExt>, id: NodeId) -> Option<u16> {
    let block = containing_block(dom, id);
    let in_grid = block
        .and_then(|p| box_style(dom, p))
        .is_some_and(|c| c.flow == Flow::Grid);
    if in_grid {
        return None;
    }
    declared_height(dom, block)
}

/// The box whose content box is the in-flow `id`'s containing block (CSS
/// 2.1 §10.1): its nearest ancestor that is not an inline box.
fn containing_block(dom: &Dom<TuiExt>, id: NodeId) -> Option<NodeId> {
    let mut parent = crate::render::box_tree::box_parent(dom, id);
    while let Some(p) = parent
        && box_style(dom, p).is_some_and(crate::render::inline::is_inline_box)
    {
        parent = crate::render::box_tree::box_parent(dom, p);
    }
    parent
}

/// `id`'s own style. `None` for the root fragment, the initial containing
/// block, for which `computed()` answers with the root element's.
fn box_style(dom: &Dom<TuiExt>, id: NodeId) -> Option<&ComputedStyle> {
    dom.node(id).ext()?.computed.as_deref()
}

#[cfg(test)]
thread_local! {
    /// The calls of [`declared_height`].
    pub(super) static HEIGHTS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The content height of `container` as its styles alone give it, before
/// any layout: a declared length, a percentage of such a height, up to
/// the viewport's, or the height of a stretched item in a row of one — and,
/// for an absolutely positioned box, what its containing block, laid out by
/// then, gives. `None` where only layout knows (an `auto` height, one a
/// column gave by its flex factors). Percentage padding, whose basis is a
/// width layout has not given yet, counts 0 (DIVERGENCES).
pub(super) fn declared_height(dom: &Dom<TuiExt>, container: Option<NodeId>) -> Option<u16> {
    #[cfg(test)]
    HEIGHTS_ASKED.with(|c| c.set(c.get() + 1));
    let Some((id, computed)) = container.and_then(|p| Some((p, box_style(dom, p)?))) else {
        // The initial containing block (CSS 2.1 §10.1).
        return Some(crate::style::cascade::document_viewport(dom).rows);
    };
    let placed = is_out_of_flow(computed);
    if matches!(computed.height, Size::Auto) && !placed && !fills_row(dom, id, computed) {
        return None;
    }
    // Asked for once: each container asks its own.
    let basis = match placed {
        true => Some(placed_in_height(dom, id)),
        false => containing_height(dom, id),
    };
    let sizer = Sizer::vertical(computed, 0);
    let outer = match computed.height {
        Size::Fixed(_) | Size::Percent(_) | Size::Calc(_) => {
            sizer.outer(computed.height.cells(basis)?)
        }
        Size::Auto if placed => between_insets(computed, basis?)?,
        // Its containing block is the row.
        Size::Auto => less_margins(computed, basis?, 0),
        _ => return None,
    };
    let height = clamp_size(
        outer,
        sizer.outer_opt(computed.min_height.cells(basis)),
        sizer.outer_opt(computed.max_height.cells(basis)),
    );
    Some(height.saturating_sub(sizer.chrome()))
}

/// The height of the containing block of the absolutely positioned `id`:
/// such a box is laid out after the one that contains it.
fn placed_in_height(dom: &Dom<TuiExt>, id: NodeId) -> u16 {
    let v = crate::style::cascade::document_viewport(dom);
    let viewport = crate::layout::LayoutRect::new(0, 0, v.cols, v.rows);
    super::positioning::containing_block(dom, id, viewport).height
}

/// The border-box height two insets leave of `basis` (CSS 2.1 §10.6.4; the
/// margins too would come off, `ABS-MARGIN-1`). `None` where either is
/// `auto`.
fn between_insets(computed: &ComputedStyle, basis: u16) -> Option<u16> {
    let basis = i32::from(basis);
    let (top, bottom) = (computed.top.cells(basis)?, computed.bottom.cells(basis)?);
    Some((basis - top - bottom).clamp(0, i32::from(u16::MAX)) as u16)
}

/// Whether the flex item styled `computed` is stretched on its cross axis
/// in `container` (Flexbox §8.3): `stretch`, which `normal` is here, and no
/// `auto` margin on that axis.
fn is_stretched(container: &ComputedStyle, computed: &ComputedStyle) -> bool {
    let align = match computed.align_self.keyword {
        Align::Auto => container.align_items.keyword,
        own => own,
    };
    let margin = &computed.margin;
    let (start, end) = match container.direction {
        Direction::Row => (&margin.top, &margin.bottom),
        Direction::Column => (&margin.left, &margin.right),
    };
    matches!(align, Align::Normal | Align::Stretch) && !start.is_auto() && !end.is_auto()
}

/// The border-box height of the item `id` stretched in a single-line row
/// flex container of declared height: definite before layout (Flexbox
/// §9.8), so its ratio follows it. `None` for any other box.
pub(super) fn stretched_row_height(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    cb_width: u16,
) -> Option<u16> {
    if !fills_row(dom, id, computed) {
        return None;
    }
    let row = declared_height(dom, crate::render::box_tree::box_parent(dom, id))?;
    Some(less_margins(computed, row, cb_width))
}

/// Whether the box `id` of `auto` height is an item stretched in a
/// single-line row flex container.
fn fills_row(dom: &Dom<TuiExt>, id: NodeId, computed: &ComputedStyle) -> bool {
    let parent = crate::render::box_tree::box_parent(dom, id);
    parent
        .and_then(|p| dom.node(p).computed())
        .is_some_and(|row| {
            row.flow == Flow::Flex
                && row.direction == Direction::Row
                && row.flex_wrap == crate::layout::FlexWrap::NoWrap
                && matches!(computed.height, Size::Auto)
                && is_stretched(row, computed)
        })
}

/// `height` less the vertical margins, percentages of `cb_width`.
fn less_margins(computed: &ComputedStyle, height: u16, cb_width: u16) -> u16 {
    let margin = &computed.margin;
    let fill = i32::from(height)
        - i32::from(margin.top.resolve(cb_width))
        - i32::from(margin.bottom.resolve(cb_width));
    fill.clamp(0, i32::from(u16::MAX)) as u16
}

/// The border-box width the item `id` of a column flex container will
/// have, when the container's content width is `available`: such an item's
/// height is measured before its width is resolved (Flexbox §9.2 step 3),
/// and through a ratio the available width would not do. `None` for a box
/// that is not one, whose own width is given.
fn column_item_width(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    available: u16,
) -> Option<u16> {
    let parent = crate::render::box_tree::box_parent(dom, id)?;
    let container = dom.node(parent).computed()?;
    if container.flow != Flow::Flex
        || container.direction != Direction::Column
        || is_out_of_flow(computed)
    {
        return None;
    }
    let margin = &computed.margin;
    let fill = i32::from(available)
        - i32::from(margin.left.resolve(available))
        - i32::from(margin.right.resolve(available));
    let fill = fill.clamp(0, i32::from(u16::MAX)) as u16;
    let kw = Keywords::new(dom, id, computed, Direction::Row, 0, available);
    let width = kw
        .size(&computed.width, Some(available), fill)
        .or_else(|| {
            if is_stretched(container, computed) {
                return Some(fill);
            }
            auto_size(dom, id, computed, Direction::Row, 0, available)
        })?;
    Some(kw.sizer().floor(clamp_size(
        width,
        kw.min(&computed.min_width, Some(available), fill),
        kw.max(&computed.max_width, Some(available), fill),
    )))
}
