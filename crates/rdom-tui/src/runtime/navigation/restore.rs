//! The scroll offsets and the focus of the screen a navigation led to: as
//! they were when its entry was left, or at the fragment's element (HTML
//! §7.4.6.1, §7.4.6.3).

use rdom_core::{Location, NodeId, NodeType};

use super::state::state;
use crate::TuiDom;
use crate::runtime::focus::{self, FocusOptions, tabindex::is_focusable};
use crate::runtime::layout_flush::flush_layout;
use crate::runtime::layout_flush::pending::{Scroll, scroll_now_or_at_layout};
use crate::runtime::scrollbar::scroll_bounds;
use crate::runtime::smooth_scroll::{
    ScrollBehaviorOption, ScrollIntoViewOptions, ScrollLogicalPosition, ScrollToOptions,
    destination,
};

/// An element, to be found again in a screen that was built anew.
struct Place {
    node: NodeId,
    tag: String,
    id: Option<String>,
    /// A link's.
    href: Option<String>,
}

impl Place {
    fn of(dom: &TuiDom, node: NodeId) -> Self {
        let n = dom.node(node);
        let attribute = |name| n.get_attribute(name).map(str::to_owned);
        let tag = n.tag_name().unwrap_or_default().to_owned();
        Self {
            node,
            id: attribute("id").filter(|id| !id.is_empty()),
            href: attribute("href").filter(|_| tag == "a"),
            tag,
        }
    }

    /// The element, else the one with its `id`, else the first link with its
    /// `href`.
    fn find(&self, dom: &TuiDom) -> Option<NodeId> {
        if is_there(dom, self.node) {
            return Some(self.node);
        }
        let alike = |n: &NodeId| dom.node(*n).tag_name() == Some(&self.tag);
        if let Some(id) = &self.id {
            return by_id(dom, id).filter(alike);
        }
        let href = self.href.as_deref()?;
        elements(dom).find(|n| alike(n) && dom.node(*n).get_attribute("href") == Some(href))
    }
}

/// What an entry had when it was left.
pub(crate) struct Saved {
    scrolled: Vec<(Place, (i32, i32))>,
    focus: Option<Place>,
}

pub(super) fn save(dom: &TuiDom) -> Saved {
    let scrolled = elements(dom).filter(|&n| scrolls(dom, n));
    Saved {
        scrolled: scrolled
            .map(|n| (Place::of(dom, n), destination(dom, n)))
            .collect(),
        focus: dom.focused().map(|n| Place::of(dom, n)),
    }
}

/// The page when a screen's handlers started: what they and the person did
/// since is seen by it.
pub(crate) struct Before {
    focus: Option<NodeId>,
    autofocus: Vec<NodeId>,
    /// What was scrolled, with its children.
    scrolled: Vec<(NodeId, Vec<NodeId>)>,
    moved: Vec<NodeId>,
    typed: bool,
}

impl Before {
    pub(super) fn now(dom: &TuiDom) -> Self {
        let children = |n: NodeId| dom.node(n).child_nodes().map(|c| c.id()).collect();
        let scrolled = elements(dom).filter(|&n| destination(dom, n) != (0, 0));
        Self {
            focus: dom.focused(),
            autofocus: autofocus(dom).collect(),
            scrolled: scrolled.map(|n| (n, children(n))).collect(),
            moved: Vec::new(),
            typed: false,
        }
    }

    pub(super) fn note_typing(&mut self) {
        self.typed = true;
    }

    pub(super) fn note_scrolled(&mut self, element: NodeId) {
        if !self.moved.contains(&element) {
            self.moved.push(element);
        }
    }

    /// The elements that were scrolled and have none of their children left.
    fn emptied(&self, dom: &TuiDom) -> Vec<NodeId> {
        let kept = |n: NodeId, kids: &[NodeId]| {
            let mut now = dom.node(n).child_nodes().map(|c| c.id());
            now.any(|c| kids.contains(&c))
        };
        let emptied = self.scrolled.iter();
        emptied
            .filter(|(n, kids)| is_there(dom, *n) && !kids.is_empty() && !kept(*n, kids))
            .map(|(n, _)| *n)
            .collect()
    }
}

/// The screen at `at` is there: scroll and focus. `before` is `None` where
/// nobody intercepted, so nothing was built. `false` when a listener went
/// elsewhere meanwhile.
pub(super) fn finish(
    dom: &mut TuiDom,
    at: &Location,
    saved: Option<&Saved>,
    before: Option<Before>,
) -> bool {
    let this = state(dom).committed;
    let _ = flush_layout(dom);
    // As it is written, else decoded (HTML §7.4.6.4).
    let written = at.hash();
    let target =
        by_id(dom, written.trim_start_matches('#')).or_else(|| by_id(dom, &at.fragment_id()?));
    dom.set_target(target);

    let moved = before.as_ref().map_or(&[][..], |b| &b.moved);
    let mut offsets: Vec<(NodeId, (i32, i32))> = Vec::new();
    if let Some(before) = &before {
        offsets.extend(before.emptied(dom).into_iter().map(|n| (n, (0, 0))));
    }
    for (place, to) in saved.iter().flat_map(|s| &s.scrolled) {
        offsets.extend(place.find(dom).map(|n| (n, *to)));
    }
    offsets.retain(|(n, _)| !moved.contains(n));
    let reveal = target.filter(|_| saved.is_none() && moved.is_empty());

    // The focus first: its listeners see the screen before it is scrolled,
    // and what they scroll is the navigation's to correct.
    let focus_moved = before
        .as_ref()
        .is_some_and(|b| dom.focused().is_some() && (b.typed || dom.focused() != b.focus));
    if !focus_moved {
        let focusable = |n: &NodeId| is_focusable(dom, *n);
        let known = match saved {
            Some(s) => s.focus.as_ref().and_then(|p| p.find(dom)),
            None => target,
        };
        let known = known.filter(focusable);
        let new = || {
            let old = &before.as_ref()?.autofocus;
            autofocus(dom).find(|n| !old.contains(n) && focusable(n))
        };
        if let Some(n) = known {
            let options = FocusOptions::new().prevent_scroll(true);
            focus::focus_node_with_options(dom, Some(n), options);
        } else if let Some(n) = new() {
            focus::focus_node(dom, Some(n));
        }
        if state(dom).committed != this {
            return false;
        }
    }
    for (n, to) in offsets {
        let to = ScrollToOptions::new()
            .left(to.0)
            .top(to.1)
            .behavior(ScrollBehaviorOption::Instant);
        scroll_now_or_at_layout(dom, Scroll::To(n, to));
    }
    if let Some(n) = reveal {
        let options = ScrollIntoViewOptions::new().block(ScrollLogicalPosition::Start);
        scroll_now_or_at_layout(dom, Scroll::IntoView(n, options));
    }
    true
}

/// The element of the page with this `id`. `get_element_by_id` also answers
/// one that was taken out.
fn by_id(dom: &TuiDom, id: &str) -> Option<NodeId> {
    let named = Some(id).filter(|id| !id.is_empty());
    let found = named.and_then(|id| dom.get_element_by_id(id));
    found.filter(|&n| is_there(dom, n))
}

fn is_there(dom: &TuiDom, node: NodeId) -> bool {
    dom.contains(node) && dom.node(node).is_connected()
}

/// The root and the elements in it, in tree order.
fn elements(dom: &TuiDom) -> impl Iterator<Item = NodeId> + '_ {
    let root = dom.root();
    let element = |n: &NodeId| dom.node(*n).node_type() == NodeType::Element;
    std::iter::once(root).chain(dom.descendants(root).filter(element))
}

fn autofocus(dom: &TuiDom) -> impl Iterator<Item = NodeId> + '_ {
    elements(dom).filter(|n| dom.node(*n).has_attribute("autofocus"))
}

fn scrolls(dom: &TuiDom, node: NodeId) -> bool {
    let bounds = scroll_bounds(dom, node);
    bounds.is_some_and(|b| b.clamp(i32::MIN, i32::MIN) != b.clamp(i32::MAX, i32::MAX))
}
