//! `nav` tests: mounting, swapping and the sidebar wiring.

use super::*;
use crate::{assemble, build_shell, shell::base_stylesheet};
use rdom_tui::render::{Terminal, TestBackend};
use rdom_tui::{App, Event};

/// The showcase as the binary runs it, at `href`.
fn app_at(href: &str) -> (App<TestBackend>, ShellHandles) {
    let mut dom = TuiDom::new();
    let handles = assemble(&mut dom);
    let terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let app = App::with_backend(dom, base_stylesheet(), terminal).unwrap();
    let mut app = app.with_location(href).unwrap();
    app.draw_if_dirty().unwrap();
    (app, handles)
}

/// The markup in the source disclosure: the shown demo's.
fn shown_markup(dom: &TuiDom, handles: ShellHandles) -> String {
    let disclosure = dom.node(handles.source_disclosure);
    let pre = disclosure
        .child_nodes()
        .find(|n| n.tag_name() == Some("pre"));
    pre.expect("a demo is shown").text_content()
}

#[test]
fn mount_demo_initial_attaches_first_demo() {
    let mut dom: TuiDom = TuiDom::new();
    let handles = build_shell(&mut dom);

    mount_demo(handles, &mut dom, 0);

    assert_eq!(shown_markup(&dom, handles), DEMOS[0].source().markup);
    let main_children: Vec<_> = dom.node(handles.main).child_nodes().collect();
    assert_eq!(
        main_children.len(),
        1,
        "main has exactly one child (the mounted demo's root)"
    );
}

#[test]
fn mount_demo_runs_autofocus_on_demo_subtree() {
    // A demo with an `[autofocus]` element has the focus on it when it
    // is shown, at the start and when it is switched to: the navigation
    // does it. The permission_dialog demo marks its first radio.
    let (start, _) = app_at("/forms/permission-dialog");
    let (mut switched, _) = app_at("/");
    switched.navigate("/forms/permission-dialog").unwrap();
    for mut app in [start, switched] {
        // The frame that styles the demo focuses it.
        app.draw_if_dirty().unwrap();
        assert_first_radio_focused(app.dom());
    }
}

fn assert_first_radio_focused(dom: &TuiDom) {
    let focused = dom.focused().expect("autofocus moved focus into demo");
    let node = dom.node(focused);
    assert_eq!(node.tag_name(), Some("input"));
    assert_eq!(node.get_attribute("type"), Some("radio"));
    assert_eq!(
        node.get_attribute("id"),
        Some("allow-once"),
        "first radio (autofocus target) is focused"
    );
}

#[test]
fn mount_demo_swap_replaces_subtree() {
    let mut dom: TuiDom = TuiDom::new();
    let handles = build_shell(&mut dom);

    mount_demo(handles, &mut dom, 0);
    let first_demo_root = dom
        .node(handles.main)
        .child_nodes()
        .next()
        .expect("first demo mounted")
        .id();

    mount_demo(handles, &mut dom, 1);

    assert_eq!(shown_markup(&dom, handles), DEMOS[1].source().markup);
    let main_children: Vec<_> = dom.node(handles.main).child_nodes().collect();
    assert_eq!(
        main_children.len(),
        1,
        "main has exactly one child after swap"
    );
    let new_root = main_children[0].id();
    assert_ne!(
        new_root, first_demo_root,
        "main's child is a different node than before the swap"
    );
}

#[test]
fn seed_tree_cursor_marks_mounted_demo_leaf() {
    // Boot-time seeding: the cursor lands on the leaf for the
    // given demo, so the navigator highlights "where you are"
    // before any arrow press.
    let mut dom: TuiDom = TuiDom::new();
    let handles = build_shell(&mut dom);

    let idx = 0;
    seed_tree_cursor(&mut dom, handles.sidebar, idx);

    let active = find_active(&dom, handles.sidebar).expect("a leaf is marked active");
    assert_eq!(
        dom.node(active).get_attribute("data-demo-slug"),
        Some(DEMOS[idx].slug()),
        "the active-descendant cursor is on the mounted demo's leaf"
    );
}

#[test]
fn seed_tree_cursor_expands_collapsed_ancestor_branches() {
    // A deep-linked demo whose category branch was collapsed
    // must become visible: seeding expands every ancestor
    // branch treeitem.
    let mut dom: TuiDom = TuiDom::new();
    let handles = build_shell(&mut dom);

    // Pick a demo, find its leaf + parent branch, collapse it.
    let idx = crate::DEMOS.len() - 1; // TreeNav, in Built-ins
    let leaf = find_leaf_by_slug(&dom, handles.sidebar, DEMOS[idx].slug()).unwrap();
    // Walk to the nearest ancestor branch treeitem.
    let mut branch = dom.node(leaf).parent_node().map(|p| p.id());
    while let Some(id) = branch {
        let node = dom.node(id);
        if node.get_attribute("role") == Some("treeitem") && node.has_attribute("aria-expanded") {
            break;
        }
        branch = node.parent_node().map(|p| p.id());
    }
    let branch = branch.expect("leaf has an ancestor branch");
    dom.set_attribute(branch, "aria-expanded", "false").unwrap();

    seed_tree_cursor(&mut dom, handles.sidebar, idx);

    assert_eq!(
        dom.node(branch).get_attribute("aria-expanded"),
        Some("true"),
        "seeding re-expands the collapsed ancestor branch"
    );
}

#[test]
fn seed_tree_cursor_moves_a_stale_cursor() {
    // Re-seeding clears the previous active marker so exactly
    // one leaf is ever the cursor.
    let mut dom: TuiDom = TuiDom::new();
    let handles = build_shell(&mut dom);

    seed_tree_cursor(&mut dom, handles.sidebar, 0);
    seed_tree_cursor(&mut dom, handles.sidebar, 1);

    // Count every node carrying the marker under the sidebar.
    fn count_active(dom: &TuiDom, id: NodeId) -> usize {
        let mut n = if dom.node(id).has_attribute(ACTIVE_ATTR) {
            1
        } else {
            0
        };
        for c in dom.node(id).child_nodes() {
            n += count_active(dom, c.id());
        }
        n
    }
    assert_eq!(
        count_active(&dom, handles.sidebar),
        1,
        "exactly one leaf carries the active-descendant cursor after re-seeding"
    );
    let active = find_active(&dom, handles.sidebar).unwrap();
    assert_eq!(
        dom.node(active).get_attribute("data-demo-slug"),
        Some(DEMOS[1].slug()),
        "the cursor moved to the most recently seeded demo"
    );
}

#[test]
fn mount_demo_same_index_is_noop() {
    // The row of the shown demo leaves it as it is, also where `/` shows it.
    for href in ["/", "/layout/hello-world"] {
        let (mut app, handles) = app_at(href);
        let shown = |app: &App<TestBackend>| {
            let mut children = app.dom().node(handles.main).child_nodes();
            children.next().expect("demo mounted").id()
        };
        let root_a = shown(&app);

        let row = find_leaf_by_slug(app.dom(), handles.sidebar, DEMOS[0].slug()).unwrap();
        app.dom_mut()
            .dispatch_event(row, &mut Event::new("click"))
            .unwrap();
        app.advance(0).unwrap();

        assert_eq!(
            root_a,
            shown(&app),
            "re-mounting the same demo doesn't rebuild the subtree"
        );
        assert_eq!(app.dom().location().pathname(), href);
    }
}

#[test]
fn every_demo_has_its_own_location() {
    for (idx, demo) in DEMOS.iter().enumerate() {
        let at = Location::parse(&demo_href(idx)).unwrap();
        assert_eq!(demo_at(&at), Some(idx), "{}", demo.slug());
    }
    let demo_at = |href| demo_at(&Location::parse(href).unwrap());
    assert_eq!(demo_at("/"), Some(0));
    assert_eq!(demo_at("/layout/hello-world/?q=1#top"), Some(0));
    for nowhere in ["/layout", "/layout/hello", "/layout/hello-world/x"] {
        assert_eq!(demo_at(nowhere), None, "{nowhere}");
    }
}
