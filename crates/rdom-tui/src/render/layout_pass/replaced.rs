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

/// `main` along `from` through `ratio` (`aspect_cross_from_main`), at least
/// a cell of content for a replaced element: an image is never lost to
/// rounding.
pub(super) fn transfer(
    dom: &Dom<TuiExt>,
    id: NodeId,
    computed: &ComputedStyle,
    ratio: AspectRatio,
    (main, from): (u16, Direction),
    cb_width: u16,
) -> Option<u16> {
    let size = aspect_cross_from_main(main, ratio, from, computed, cb_width)?;
    if !is_replaced(dom, id) {
        return Some(size);
    }
    let sizer = match from {
        Direction::Row => Sizer::vertical(computed, cb_width),
        Direction::Column => Sizer::horizontal(computed, cb_width),
    };
    Some(size.max(sizer.chrome().saturating_add(1)))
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
    if direction == Direction::Row {
        let basis = if is_out_of_flow(computed) {
            Some(cross)
        } else {
            declared_height(dom, crate::render::box_tree::box_parent(dom, id))
        };
        return auto_width(dom, id, computed, basis, cb_width);
    }
    let image = shown(dom, id)?;
    let width = column_item_width(dom, id, computed, cross).unwrap_or(cross);
    let (natural_w, natural_h) = natural_size(image);
    // At its natural width it is naturally tall, not the rounded width's
    // height — unless the author gave a ratio.
    if !authored_ratio(computed)
        && width == natural_w.saturating_add(Sizer::horizontal(computed, cb_width).chrome())
    {
        return Some(natural_h.saturating_add(Sizer::vertical(computed, cb_width).chrome()));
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
    if declared.is_none() && used == height {
        Some(natural_w)
    } else {
        through((used, Direction::Column))
    }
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

/// The content height of `container` as its styles alone give it, before
/// any layout: a declared length, or a percentage of such a height, up to
/// the viewport's. `None` where only layout knows (an `auto` height).
fn declared_height(dom: &Dom<TuiExt>, container: Option<NodeId>) -> Option<u16> {
    let Some((id, computed)) = container.and_then(|p| Some((p, dom.node(p).computed()?))) else {
        // The initial containing block (CSS 2.1 §10.1).
        return Some(crate::style::cascade::document_viewport(dom).rows);
    };
    let basis = match &computed.height {
        Size::Fixed(_) => None,
        Size::Percent(_) | Size::Calc(_) if !is_out_of_flow(computed) => Some(declared_height(
            dom,
            crate::render::box_tree::box_parent(dom, id),
        )?),
        _ => return None,
    };
    let sizer = Sizer::vertical(computed, 0);
    let height = computed.height.cells(basis)?;
    let height = clamp_size(
        height,
        computed.min_height.cells(basis),
        computed.max_height.cells(basis),
    );
    Some(sizer.inner(height))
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
            let align = match computed.align_self.keyword {
                Align::Auto => container.align_items.keyword,
                own => own,
            };
            let stretches = matches!(align, Align::Normal | Align::Stretch)
                && !margin.left.is_auto()
                && !margin.right.is_auto();
            if stretches {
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
