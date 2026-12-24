//! "Search as you type" (`demos::live_search`): what its first frame shows,
//! and that a late answer never replaces a newer search's.

use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use rdom_showcase::demos::live_search;
use rdom_tui::prelude::*;

type Page = App<TestBackend>;

fn open() -> (Page, NodeId, NodeId) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let demo = live_search::build(&mut dom);
    dom.append_child(root, demo).unwrap();
    let find = |s: &str| dom.query_selector_in(root, s).unwrap().unwrap();
    let (field, status) = (find(".query"), find(".status"));
    dom.node_mut(field).focus();
    let terminal = Terminal::new(TestBackend::new(70, 16)).unwrap();
    let mut app = App::with_backend(dom, live_search::stylesheet(), terminal)
        .unwrap()
        .with_virtual_clock();
    app.advance(0).unwrap();
    (app, demo, status)
}

fn type_in(app: &mut Page, text: &str) {
    for c in text.chars() {
        app.handle_event(Event::Key(KeyEvent::new(
            KeyCode::Char(c),
            KeyModifiers::NONE,
        )));
    }
}

fn text(app: &Page, node: NodeId) -> String {
    app.dom().node(node).text_content().to_string()
}

/// Until every search has ended.
fn finish(app: &mut Page) {
    let limit = Duration::from_secs(20);
    assert!(app.wait_until(limit, |a| a.pending_tasks() == 0).unwrap());
}

#[test]
fn a_new_key_ends_the_search_before() {
    let (mut app, demo, status) = open();
    type_in(&mut app, "tri");
    assert_eq!(text(&app, status), "Searching for \"tri\" …");
    // Two were ended by the keys after them; their threads still run.
    app.advance(0).unwrap();
    assert_eq!(app.pending_tasks(), 1);
    finish(&mut app);
    assert_eq!(text(&app, status), "1 found.");
    let found = app.dom().query_selector_in(demo, "li").unwrap().unwrap();
    assert_eq!(text(&app, found), "Triton");
}

#[test]
fn a_failed_search_says_why() {
    let (mut app, _, status) = open();
    type_in(&mut app, "7");
    finish(&mut app);
    assert_eq!(text(&app, status), "Failed: names have no digits.");
    assert!(app.dom().has_class(status, "failed"));
}

/// Leaving the page drops its elements while a search still runs: its answer
/// finds nothing to change.
#[test]
fn an_answer_for_a_page_that_is_gone_does_nothing() {
    let (mut app, demo, _) = open();
    type_in(&mut app, "io");
    let root = app.dom().root();
    app.dom_mut().remove_child_dropping(root, demo).unwrap();
    let nodes = app.dom().len();
    finish(&mut app);
    assert_eq!(app.dom().node(root).child_nodes().count(), 0);
    assert!(app.dom().len() <= nodes + 3);
}
