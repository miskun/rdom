//! Navigation — the location says which demo is shown.
//!
//! Each demo lives at `/<slug>`, and `/` shows the first one. One
//! `navigate` listener on the root ([`wire_screens`]) shows the demo of the
//! location: for a row of the sidebar, for Alt+Left and Alt+Right, for
//! `--demo`, and at the start. The sidebar only navigates
//! ([`wire_sidebar_click`]). There is no "current demo" variable:
//! [`demo_at`] reads it from the location.
//!
//! Showing a demo is a subtree swap: clear `<main>`, build the demo's
//! subtree, append it. Only the shown demo's CSS is on the App's stylesheet
//! stack; it is swapped with the demo, before the frame that shows it.
//!
//! The focus, selection, hover and pointer capture that pointed into the old
//! subtree are cleaned up by the DOM, and the navigation then focuses the
//! demo's `[autofocus]` element, or brings back what Back returns to.

use std::cell::Cell;
use std::rc::Rc;

use rdom_tui::prelude::{Location, NavigationType};
use rdom_tui::runtime::timers::TimerCtx;
use rdom_tui::{
    ListenerOptions, NodeId, ScrollIntoViewOptions, ScrollLogicalPosition, StylesheetId,
    TuiAccessorsMut, TuiDocAccessors, TuiDom, TuiNavigate,
};

use crate::{DEMOS, Demo, ShellHandles};

/// Which of [`DEMOS`] is at `location`: the one with its path as slug, or
/// the first one at `/`.
pub fn demo_at(location: &Location) -> Option<usize> {
    match location.segments()[..] {
        [] => Some(0),
        ref path => DEMOS
            .iter()
            .position(|d| d.slug().split('/').eq(path.iter().copied())),
    }
}

/// Where `DEMOS[demo_idx]` is.
pub fn demo_href(demo_idx: usize) -> String {
    format!("/{}", DEMOS[demo_idx].slug())
}

/// Install the one listener that shows a demo: the location's, with its
/// stylesheet and its row of the sidebar.
pub fn wire_screens(dom: &mut TuiDom, shell: ShellHandles) {
    // The shown demo's, to take it off when the next one comes.
    let sheet: Rc<Cell<Option<StylesheetId>>> = Rc::default();
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let to = ctx.event.detail.as_navigate().expect("a `navigate` event");
        // The start keeps the sidebar at its top.
        let reveals = to.navigation_type != NavigationType::Replace;
        let sheet = Rc::clone(&sheet);
        ctx.intercept(async move |page| {
            page.with(|ctx| {
                show(ctx, shell, &sheet);
                if reveals {
                    // After the navigation has put the scroll offsets back.
                    ctx.request_animation_frame(move |ctx, _| {
                        reveal_tree_cursor(ctx.dom, shell.sidebar);
                    });
                }
            });
        });
    })
    .expect("dom.root() is valid");
}

/// Show what is at the location.
fn show(ctx: &mut TimerCtx<'_>, shell: ShellHandles, sheet: &Cell<Option<StylesheetId>>) {
    if let Some(before) = sheet.take() {
        ctx.remove_stylesheet(before);
    }
    let at = ctx.dom.location();
    let Some(demo_idx) = demo_at(&at) else {
        mount_nothing(shell, ctx.dom, &at);
        return;
    };
    mount_demo(shell, ctx.dom, demo_idx);
    seed_tree_cursor(ctx.dom, shell.sidebar, demo_idx);
    sheet.set(Some(ctx.push_stylesheet(DEMOS[demo_idx].stylesheet())));
}

/// Put `DEMOS[demo_idx]` in the place of what `<main>` shows: its subtree,
/// its source below, and the default hints, as the scroll position in the
/// status bar was the last demo's. The stylesheet and the focus are the
/// navigation's ([`wire_screens`]).
///
/// The `expect`s hold because the handles are [`crate::build_shell`]'s,
/// which live as long as the App, and a new node has no parent.
pub fn mount_demo(shell: ShellHandles, dom: &mut TuiDom, demo_idx: usize) {
    let demo = DEMOS[demo_idx];
    dom.clear_children(shell.main).expect("in the shell");
    let demo_root = demo.build(dom);
    dom.append_child(shell.main, demo_root).expect("just made");
    clear_source_disclosure(dom, shell.source_disclosure);
    fill_source_disclosure(dom, shell.source_disclosure, demo);
    crate::status_bar::seed_default_hints(dom, shell.status_bar_hints);
}

/// The page of a location without a demo.
fn mount_nothing(shell: ShellHandles, dom: &mut TuiDom, at: &Location) {
    dom.clear_children(shell.main).expect("in the shell");
    let note = dom.create_element("p");
    let text = dom.create_text_node(&format!("There is nothing at {at}."));
    dom.append_child(note, text).expect("just made");
    dom.append_child(shell.main, note).expect("just made");
    clear_source_disclosure(dom, shell.source_disclosure);
    crate::status_bar::seed_default_hints(dom, shell.status_bar_hints);
    if let Some(row) = find_active(dom, shell.sidebar) {
        let _ = dom.remove_attribute(row, ACTIVE_ATTR);
    }
}

/// Empty the `<details class="source-disclosure">`, all but the `<summary>`
/// that the shell put there: its open state, focus and click handler stay.
fn clear_source_disclosure(dom: &mut TuiDom, disclosure: NodeId) {
    let to_remove: Vec<NodeId> = dom
        .node(disclosure)
        .child_nodes()
        .filter(|c| c.tag_name() != Some("summary"))
        .map(|c| c.id())
        .collect();
    for child in to_remove {
        let _ = dom.remove_child(disclosure, child);
    }
}

/// Add `demo`'s markup and CSS below the `<summary>`.
fn fill_source_disclosure(dom: &mut TuiDom, disclosure: NodeId, demo: &dyn Demo) {
    let source = demo.source();
    append_labeled_pre(dom, disclosure, "Markup", source.markup);
    append_labeled_pre(dom, disclosure, "CSS", source.css);
}

/// Append `<h3>label</h3><pre>body</pre>` to `parent`. Used by
/// the source disclosure to render the demo's MARKUP / CSS.
fn append_labeled_pre(dom: &mut TuiDom, parent: NodeId, label: &str, body: &str) {
    let h = dom.create_element("h3");
    let h_text = dom.create_text_node(label);
    dom.append_child(h, h_text).unwrap();
    dom.append_child(parent, h).unwrap();

    let pre = dom.create_element("pre");
    let body_text = dom.create_text_node(body);
    dom.append_child(pre, body_text).unwrap();
    dom.append_child(parent, pre).unwrap();
}

/// Install the scroll-indicator listener. Fires on every `scroll`
/// event bubbling up from any element in the document; only
/// updates the indicator when the event target is a descendant
/// of `view_root` (the view-content mount) AND has scrollable
/// content. Filters out scroll events from outside the demo
/// panel (e.g. a hypothetical scrollable sidebar `<details>`)
/// so the indicator stays meaningful.
///
/// rdom currently fires `scroll` events with `bubbles = true`
/// for all targets, which is a deliberate divergence from
/// CSSOM View Module §6 (browsers fire scroll on non-Document
/// elements as a non-bubbling event). The bubble lets us install
/// a single listener on `dom.root()` instead of re-installing
/// per-scrollable on every demo mount. See
/// [`specs/DIVERGENCES.md`](../../specs/DIVERGENCES.md) §Events.
pub fn wire_scroll_indicator(dom: &mut TuiDom, view_root: NodeId, indicator: NodeId) {
    let root = dom.root();
    dom.add_event_listener(root, "scroll", ListenerOptions::default(), move |ctx| {
        let Some(target) = ctx.event.target else {
            return;
        };
        if !is_descendant_of(ctx.dom, target, view_root) {
            return;
        }
        let Some(info) = read_scroll_info(ctx.dom, target) else {
            return;
        };
        let text = format_scroll_text(&info);
        write_indicator_text(ctx.dom, indicator, &text);
    })
    .expect("dom.root() is valid");
}

/// `true` if `id` is a descendant of `ancestor` (or equal to it).
/// Walks `parent_node()` up to the document root.
fn is_descendant_of(dom: &TuiDom, id: NodeId, ancestor: NodeId) -> bool {
    let mut cur = Some(id);
    while let Some(n) = cur {
        if n == ancestor {
            return true;
        }
        cur = dom.node(n).parent_node().map(|p| p.id());
    }
    false
}

#[derive(Debug, Clone, Copy)]
struct ScrollInfo {
    scroll_y: usize,
    content_height: usize,
    viewport_height: usize,
}

fn read_scroll_info(dom: &TuiDom, target: NodeId) -> Option<ScrollInfo> {
    use rdom_tui::node::TuiNodeExt;
    let ext = dom.node(target).tui_ext()?;
    let viewport_height = ext.content_layout.height as usize;
    let content_height = ext.scroll_content_height;
    if content_height <= viewport_height {
        return None;
    }
    Some(ScrollInfo {
        // `scrollTop` is signed (negative in a `column-reverse` box);
        // this demo's panes scroll from the top.
        scroll_y: usize::try_from(ext.scroll_y).unwrap_or(0),
        content_height,
        viewport_height,
    })
}

fn format_scroll_text(info: &ScrollInfo) -> String {
    let max_scroll = info.content_height.saturating_sub(info.viewport_height);
    // `checked_div` collapses the zero-divisor case (no scrollable
    // range → pinned at 100% by convention).
    let percent = info
        .scroll_y
        .saturating_mul(100)
        .checked_div(max_scroll)
        .map(|p| p.min(100))
        .unwrap_or(100);
    // Cell-aware label: the substrate scrolls by cells regardless
    // of row height. For fixed-row demos (scrollable_list)
    // "cell Y of H" reads as rows; for mixed-height demos it
    // doesn't lie about row counts.
    format!(
        "{percent}% — cell {y}/{h}",
        y = info.scroll_y,
        h = info.content_height
    )
}

fn write_indicator_text(dom: &mut TuiDom, indicator: NodeId, text: &str) {
    // Replace the indicator's children with a single text node.
    let _ = dom.clear_children(indicator);
    let t = dom.create_text_node(text);
    let _ = dom.append_child(indicator, t);
}

/// Install a `mousemove` listener on the document root that writes
/// the cursor's current `X:<col> Y:<row>` into `indicator` (the
/// status bar). Useful as a live debugging gauge: if motion-event
/// delivery breaks (terminal-side mouse-tracking quirk), the
/// numbers freeze immediately and the user can tell at a glance,
/// without tailing a trace log.
///
/// `mousemove` is dispatched at the hit target and bubbles up; the
/// document-root listener catches every motion event in the app.
pub fn wire_mouse_position_indicator(dom: &mut TuiDom, indicator: NodeId) {
    let root = dom.root();
    dom.add_event_listener(root, "mousemove", ListenerOptions::default(), move |ctx| {
        let mouse = match ctx.event.detail.as_mouse() {
            Some(m) => m,
            None => {
                rdom_tui::rdom_trace!("mousemove listener: event.detail is not Mouse — skipping");
                return;
            }
        };
        let text = format!("X: {} Y: {}", mouse.client_x, mouse.client_y);
        rdom_tui::rdom_trace!(
            "mousemove listener: writing '{text}' to indicator NodeId({indicator:?})"
        );
        write_indicator_text(ctx.dom, indicator, &text);
    })
    .expect("dom.root() is valid");
}

/// Install the sidebar's click listener: a demo's row leads to its demo.
///
/// The row is an ARIA treeitem, not a link, as a tree is one Tab stop with a
/// cursor of its own. The tree dispatches a `click` for the pointer and for
/// Enter and Space, so this one listener has them all.
///
/// The row of the demo that is shown does nothing: the demo stays as the
/// person left it. (A navigation to where one is would build it anew.)
pub fn wire_sidebar_click(dom: &mut TuiDom, sidebar: NodeId) {
    dom.add_event_listener(sidebar, "click", ListenerOptions::default(), move |ctx| {
        let row = ctx.event.target;
        let Some(idx) = row.and_then(|n| find_demo_idx_from_target(ctx.dom, n)) else {
            return;
        };
        if demo_at(&ctx.dom.location()) != Some(idx) {
            ctx.dom.navigation().navigate(&demo_href(idx)).ok();
        }
    })
    .expect("sidebar is a valid node");
}

/// Walk up from `start` looking for an `<li>` element carrying
/// `data-demo-slug`. Returns the matching demo's index in
/// [`DEMOS`], or `None` if no such ancestor exists.
///
/// **Why pinned to `<li>`:** the contract is "demo activation is
/// triggered only by interacting with a demo's `<li>` row in the
/// sidebar." If a `data-demo-slug` somehow ended up on a different
/// element (e.g. a future `<details>` with a slug attribute would
/// fire both a category toggle AND a demo swap on every header
/// click — silent footgun), the ancestor walk would still hit it
/// and trigger a swap. Restricting the match to `<li>` makes the
/// contract a tag-and-attribute pair rather than just an attribute.
fn find_demo_idx_from_target(dom: &TuiDom, start: NodeId) -> Option<usize> {
    let mut cur = Some(start);
    while let Some(id) = cur {
        let node = dom.node(id);
        if node.tag_name() == Some("li")
            && let Some(slug) = node.get_attribute("data-demo-slug")
            && let Some(idx) = DEMOS.iter().position(|d| d.slug() == slug)
        {
            return Some(idx);
        }
        cur = node.parent_node().map(|p| p.id());
    }
    None
}

/// The active-descendant cursor attribute used by the ARIA tree
/// built-in (`runtime::builtins::tree`), which moves it on every arrow and
/// click. The showcase puts it on the shown demo's row.
const ACTIVE_ATTR: &str = "data-rdom-active";

/// Put the sidebar tree's cursor on the row of `demo_idx`, and expand the
/// branches it is in, so that the sidebar says where the person is.
///
/// Every navigation does it. After a click or Enter on the row the cursor
/// is there already; at the start (`--demo <slug>`) and for Back and Forward
/// it is not. The next ArrowDown goes on from here.
pub fn seed_tree_cursor(dom: &mut TuiDom, sidebar: NodeId, demo_idx: usize) {
    let slug = DEMOS[demo_idx].slug();
    let Some(leaf) = find_leaf_by_slug(dom, sidebar, slug) else {
        return;
    };

    // Clear any stale cursor, then mark the target leaf.
    if let Some(prev) = find_active(dom, sidebar)
        && prev != leaf
    {
        let _ = dom.remove_attribute(prev, ACTIVE_ATTR);
    }
    let _ = dom.set_attribute(leaf, ACTIVE_ATTR, "");

    // Expand every ancestor branch treeitem so the leaf is visible.
    let mut cur = dom.node(leaf).parent_node().map(|p| p.id());
    while let Some(id) = cur {
        let role = dom.node(id).get_attribute("role").map(str::to_string);
        let is_branch = dom.node(id).has_attribute("aria-expanded");
        if role.as_deref() == Some("treeitem") && is_branch {
            let _ = dom.set_attribute(id, "aria-expanded", "true");
        }
        if role.as_deref() == Some("tree") {
            break;
        }
        cur = dom.node(id).parent_node().map(|p| p.id());
    }
}

/// Scroll the sidebar as little as shows its cursor.
fn reveal_tree_cursor(dom: &mut TuiDom, sidebar: NodeId) {
    if let Some(row) = find_active(dom, sidebar) {
        let options = ScrollIntoViewOptions::new().block(ScrollLogicalPosition::Nearest);
        dom.node_mut(row).scroll_into_view_with(options).ok();
    }
}

/// First `<li data-demo-slug=slug>` under `root`, document order.
fn find_leaf_by_slug(dom: &TuiDom, root: NodeId, slug: &str) -> Option<NodeId> {
    let node = dom.node(root);
    if node.tag_name() == Some("li") && node.get_attribute("data-demo-slug") == Some(slug) {
        return Some(root);
    }
    for child in node.child_nodes() {
        if let Some(found) = find_leaf_by_slug(dom, child.id(), slug) {
            return Some(found);
        }
    }
    None
}

/// First element under `root` carrying the active-descendant marker.
fn find_active(dom: &TuiDom, root: NodeId) -> Option<NodeId> {
    for child in dom.node(root).child_nodes() {
        if child.has_attribute(ACTIVE_ATTR) {
            return Some(child.id());
        }
        if let Some(found) = find_active(dom, child.id()) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
#[path = "nav_tests.rs"]
mod tests;
