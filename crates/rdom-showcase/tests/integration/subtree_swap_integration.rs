//! M3 D6 — end-to-end subtree-swap correctness, exercising the
//! showcase's real `mount_demo` against the M1 D2 substrate
//! contract.
//!
//! The substrate-level tests in
//! `crates/rdom-tui/tests/subtree_replacement_contract.rs`
//! already cover each individual purge case (focus / hover /
//! pointer-capture / selection) when `detach_from_parent`
//! removes a node. These tests assert the same guarantees hold
//! when the showcase's `mount_demo` runs — i.e., that swapping
//! demos through the showcase's actual entry point does not
//! leak interaction state pointing into the old subtree.
//!
//! Each test follows the same shape:
//!   1. Build the shell + mount demo A.
//!   2. Manually set focus / hover / pointer-capture / selection
//!      to a node inside demo A's subtree.
//!   3. Mount demo B.
//!   4. Assert the interaction state no longer references demo A.
//!
//! If any of these fail, the showcase's mount/swap path has
//! drifted away from the substrate contract — a substrate fix,
//! not a showcase fix, is the answer.

use rdom_showcase::{DEMOS, ShellHandles, build_shell, demo_href, mount_demo};
use rdom_tui::render::TestBackend;
use rdom_tui::{App, Event, ListenerOptions, NodeId, Position, Selection, TuiDom};

use crate::common::{showcase_at, shown_demo};

/// Build shell + mount demo 0, returning the shell's handles. Common
/// setup across the tests below.
fn setup() -> (TuiDom, ShellHandles) {
    let mut dom: TuiDom = TuiDom::new();
    let handles = build_shell(&mut dom);
    mount_demo(handles, &mut dom, 0);
    (dom, handles)
}

#[test]
fn focus_on_old_demo_clears_when_swapping_to_new_demo() {
    let (mut dom, handles) = setup();
    let main_id = handles.main;

    // Grab a node from inside demo 0's mounted subtree.
    let demo_root = dom
        .node(main_id)
        .child_nodes()
        .next()
        .expect("demo 0 is mounted")
        .id();
    let target = demo_root; // the demo's own root counts as "inside"
    dom.set_focused(Some(target));
    assert_eq!(dom.focused(), Some(target));

    // Swap to demo 1. The substrate's purge step in
    // `detach_from_parent` should drop the focused id since it
    // now points into a detached subtree.
    mount_demo(handles, &mut dom, 1);

    assert_eq!(
        dom.focused(),
        None,
        "focus on a node in the old subtree must clear on demo swap (substrate contract)"
    );
}

#[test]
fn hover_on_old_demo_clears_when_swapping_to_new_demo() {
    let (mut dom, handles) = setup();
    let main_id = handles.main;

    let demo_root = dom
        .node(main_id)
        .child_nodes()
        .next()
        .expect("demo 0 is mounted")
        .id();
    dom.set_hovered(Some(demo_root));
    assert_eq!(dom.hovered(), Some(demo_root));

    mount_demo(handles, &mut dom, 1);

    assert_eq!(
        dom.hovered(),
        None,
        "hover on a node in the old subtree must clear on demo swap"
    );
}

#[test]
fn pointer_capture_on_old_demo_clears_when_swapping_to_new_demo() {
    let (mut dom, handles) = setup();
    let main_id = handles.main;

    let demo_root = dom
        .node(main_id)
        .child_nodes()
        .next()
        .expect("demo 0 is mounted")
        .id();
    dom.set_pointer_capture(demo_root).unwrap();
    assert_eq!(dom.pointer_capture(), Some(demo_root));

    mount_demo(handles, &mut dom, 1);

    assert_eq!(
        dom.pointer_capture(),
        None,
        "pointer capture pointing into the old subtree must release on demo swap"
    );
}

#[test]
fn selection_inside_old_demo_clears_when_swapping_to_new_demo() {
    let (mut dom, handles) = setup();
    let main_id = handles.main;

    // Anchor a selection inside the mounted demo's subtree. We use
    // the demo's root as the position node — selection model
    // accepts any NodeId.
    let demo_root = dom
        .node(main_id)
        .child_nodes()
        .next()
        .expect("demo 0 is mounted")
        .id();
    let pos = Position::new(demo_root, 0);
    dom.set_selection(Some(Selection::caret(pos)));
    assert!(dom.selection().is_some());

    mount_demo(handles, &mut dom, 1);

    assert_eq!(
        dom.selection(),
        None,
        "selection with both endpoints in the old subtree must clear on demo swap"
    );
}

#[test]
fn swap_leaves_main_with_exactly_one_demo_subtree() {
    // Sanity guard: after N swaps, `<main>` still has exactly one
    // child — the currently-mounted demo's root. Catches an
    // append-without-clear regression.
    let (mut dom, handles) = setup();
    let main_id = handles.main;

    for idx in [1usize, 2, 0, 2, 1] {
        mount_demo(handles, &mut dom, idx);
        let children: Vec<_> = dom.node(main_id).child_nodes().collect();
        assert_eq!(
            children.len(),
            1,
            "after mounting demo {idx}, <main> has exactly one child"
        );
    }
}

#[test]
fn swap_to_same_demo_does_not_disturb_focus() {
    // The row of the demo that is shown leads nowhere: the demo keeps its
    // subtree and the focus in it. (A navigation to it would build it anew.)
    for href in ["/", "/layout/hello-world"] {
        let (mut app, handles) = showcase_at(href, 80, 24);
        let demo_root = app
            .dom()
            .node(handles.main)
            .child_nodes()
            .next()
            .expect("demo 0 is mounted")
            .id();
        app.dom_mut().set_focused(Some(demo_root));

        let row = find_li_for_demo(app.dom(), handles.sidebar, 0);
        // The tree at the root would take the focus for a click in it.
        app.dom_mut()
            .add_event_listener(
                handles.sidebar,
                "click",
                ListenerOptions::default(),
                |ctx| {
                    ctx.event.stop_propagation();
                },
            )
            .unwrap();
        click(&mut app, row);

        assert_eq!(
            app.dom().focused(),
            Some(demo_root),
            "the row of the same demo doesn't rebuild the subtree or disturb focus"
        );
    }
}

#[test]
fn swap_renders_clean_at_full_viewport() {
    // After a swap, the renderer must successfully paint the new
    // subtree under the full chrome — no panics from stale
    // cascade / dirty-tracker state pointing at detached nodes.
    // Paints between mounts to exercise dirty-tracker through
    // interleaved swap-then-paint, not just one terminal paint
    // after multiple swaps.
    let (mut app, handles) = showcase_at("/", 80, 24);
    for idx in [1usize, 2, 0, 2, 1] {
        app.navigate(&demo_href(idx)).unwrap();
        assert_eq!(shown_demo(app.dom(), handles), Some(idx));
        app.advance(0).unwrap();
        assert_eq!(
            app.style_sheets().len(),
            2,
            "base + the mounted demo's sheet"
        );
    }
}

// ─── End-to-end listener tests ──────────────────────────────────────
//
// These tests fire synthetic `click` events through
// `Dom::dispatch_event` against a showcase wired the way `main::run`
// wires it (`assemble`) and assert the click
// path actually swaps the mounted demo. The ARIA tree built-in
// (`runtime::builtins::tree`) routes BOTH pointer and keyboard
// activation through a bubbling `click` on the active treeitem, so a
// dispatched click is exactly the activation signal `wire_sidebar_click`
// must turn into a navigation. Keyboard navigation itself (arrows / Enter /
// Space + the active-descendant cursor) is owned by the built-in and
// exercised end-to-end against a real `App` in `keyboard_nav.rs`,
// where its keydown listeners are actually installed.

/// Find the first `<li data-demo-slug="…">` under `sidebar` whose
/// slug matches the demo at `demo_idx`. Used to target synthetic
/// events at a specific demo's row.
fn find_li_for_demo(dom: &TuiDom, sidebar: NodeId, demo_idx: usize) -> NodeId {
    let target_slug = DEMOS[demo_idx].slug();
    let mut stack = vec![sidebar];
    while let Some(id) = stack.pop() {
        let node = dom.node(id);
        if node.tag_name() == Some("li")
            && node.get_attribute("data-demo-slug") == Some(target_slug)
        {
            return id;
        }
        for child in node.child_nodes() {
            stack.push(child.id());
        }
    }
    panic!("no <li> for demo idx {demo_idx} ({target_slug}) in sidebar");
}

/// The showcase as the binary runs it, at demo 0. Returns (app, handles,
/// sidebar-id).
fn wired_setup() -> (App<TestBackend>, ShellHandles, NodeId) {
    let (app, handles) = showcase_at("/", 80, 24);
    (app, handles, handles.sidebar)
}

/// Dispatch a `click` at `target`, and let what it started run.
fn click(app: &mut App<TestBackend>, target: NodeId) {
    app.dom_mut()
        .dispatch_event(target, &mut Event::new("click"))
        .unwrap();
    app.advance(0).unwrap();
}

#[test]
fn click_on_li_mounts_that_demo() {
    let (mut app, handles, sidebar) = wired_setup();
    assert_eq!(shown_demo(app.dom(), handles), Some(0));

    let target_li = find_li_for_demo(app.dom(), sidebar, 2);
    click(&mut app, target_li);

    assert_eq!(
        shown_demo(app.dom(), handles),
        Some(2),
        "clicking demo 2's <li> mounts demo 2"
    );
}

#[test]
fn click_on_text_inside_li_bubbles_up_and_mounts() {
    // The click target is usually the text node inside the <li>,
    // not the <li> itself — the ancestor walk has to find the
    // <li> with data-demo-slug.
    let (mut app, handles, sidebar) = wired_setup();
    let target_li = find_li_for_demo(app.dom(), sidebar, 1);
    let text_node = app
        .dom()
        .node(target_li)
        .child_nodes()
        .next()
        .expect("<li> has a text child")
        .id();

    click(&mut app, text_node);

    assert_eq!(shown_demo(app.dom(), handles), Some(1));
}

#[test]
fn click_on_category_branch_does_not_mount_anything() {
    // Clicking a category branch treeitem toggles its expanded
    // state (handled by the tree built-in); it must NOT trigger a
    // demo swap. Only treeitems carrying `data-demo-slug` (the
    // leaves) fire `mount_demo` — a branch's ancestor walk finds no
    // slug and bails.
    let (mut app, handles, sidebar) = wired_setup();
    let initial = shown_demo(app.dom(), handles);

    // Find the first branch treeitem (has aria-expanded, no slug).
    let mut stack = vec![sidebar];
    let branch = loop {
        let id = stack
            .pop()
            .expect("sidebar has a branch treeitem somewhere");
        let node = app.dom().node(id);
        if node.get_attribute("role") == Some("treeitem")
            && node.has_attribute("aria-expanded")
            && node.get_attribute("data-demo-slug").is_none()
        {
            break id;
        }
        for child in node.child_nodes() {
            stack.push(child.id());
        }
    };

    click(&mut app, branch);

    assert_eq!(
        shown_demo(app.dom(), handles),
        initial,
        "clicking a category branch must not change the mounted demo"
    );
}

// ─── M7 D1 — source disclosure (<details>) ──────────────────────────

#[test]
fn source_disclosure_populates_on_mount() {
    // M7 D1 (refactored): <details class="source-disclosure"> in
    // <main> holds the active demo's MARKUP + CSS as two labeled
    // <pre> blocks. UA's <details> handles open/close.
    let (app, handles, _sidebar) = wired_setup();
    let disclosure = handles.source_disclosure;
    let pres: Vec<_> = app
        .dom()
        .node(disclosure)
        .child_nodes()
        .filter(|n| n.tag_name() == Some("pre"))
        .collect();
    assert_eq!(
        pres.len(),
        2,
        "source disclosure carries MARKUP + CSS as two <pre> blocks"
    );
    // Summary stays put across remounts — UA's open-state, focus,
    // and click handler all attach to it.
    let summary = app
        .dom()
        .node(disclosure)
        .child_nodes()
        .find(|n| n.tag_name() == Some("summary"));
    assert!(summary.is_some(), "summary preserved");
}

#[test]
fn source_disclosure_swaps_content_when_demo_changes() {
    let (mut app, handles, _sidebar) = wired_setup();
    let disclosure = handles.source_disclosure;

    let pre_text_before = first_pre_text(app.dom(), disclosure);

    app.navigate(&demo_href(2)).unwrap();

    let pre_text_after = first_pre_text(app.dom(), disclosure);
    assert_ne!(
        pre_text_before, pre_text_after,
        "source disclosure body rebuilt with the new demo's markup"
    );
}

#[test]
fn source_disclosure_summary_persists_across_demo_switches() {
    // Switching demos rebuilds the disclosure body but MUST keep
    // the <summary> intact so the UA's open-state and click
    // handler keep working.
    let (mut app, handles, _sidebar) = wired_setup();
    let disclosure = handles.source_disclosure;

    let summary_before = app
        .dom()
        .node(disclosure)
        .child_nodes()
        .find(|n| n.tag_name() == Some("summary"))
        .map(|n| n.id());

    for idx in [1usize, 2, 0] {
        app.navigate(&demo_href(idx)).unwrap();
        let summary_after = app
            .dom()
            .node(disclosure)
            .child_nodes()
            .find(|n| n.tag_name() == Some("summary"))
            .map(|n| n.id());
        assert_eq!(
            summary_before, summary_after,
            "summary node identity preserved across demo {idx}"
        );
    }
}

fn first_pre_text(dom: &TuiDom, disclosure: NodeId) -> String {
    let pre = dom
        .node(disclosure)
        .child_nodes()
        .find(|n| n.tag_name() == Some("pre"))
        .expect("at least one <pre>");
    let mut out = String::new();
    for child in pre.child_nodes() {
        if let Some(t) = child.node_value() {
            out.push_str(t);
        }
    }
    out
}
