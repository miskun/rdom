//! What a terminal pastes (a bracketed paste, `Event::Paste`) is a paste:
//! one `paste` event and its default action, never keys.

use std::cell::RefCell;
use std::rc::Rc;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use rdom_core::ListenerOptions;

use super::App;
use crate::render::{Terminal, TestBackend};
use crate::{NodeId, Stylesheet, TuiAccessorsMut, TuiDom};

type Log = Rc<RefCell<Vec<String>>>;

/// An app with a focused `tag` in a form, and what it fires.
fn app_with(tag: &str) -> (App<TestBackend>, NodeId, Log) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let form = dom.create_element("form");
    let field = dom.create_element(tag);
    dom.append_child(root, form).unwrap();
    dom.append_child(form, field).unwrap();
    let log = Log::default();
    for name in ["keydown", "beforeinput", "input", "submit", "paste"] {
        let log = Rc::clone(&log);
        dom.add_event_listener(root, name, ListenerOptions::default(), move |ctx| {
            let text = ctx.event.detail.as_string().unwrap_or_default();
            log.borrow_mut()
                .push(format!("{name} {text}").trim_end().to_string());
        })
        .unwrap();
    }
    let terminal = Terminal::new(TestBackend::new(40, 6)).unwrap();
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal).unwrap();
    app.draw_if_dirty().unwrap();
    app.dom_mut().node_mut(field).focus();
    app.draw_if_dirty().unwrap();
    (app, field, log)
}

fn paste(app: &mut App<TestBackend>, text: &str) {
    app.handle_event(Event::Paste(text.to_string()));
}

fn value(app: &App<TestBackend>, field: NodeId) -> String {
    use crate::TuiAccessors;
    app.dom().node(field).value().unwrap_or_default()
}

#[test]
fn it_is_one_paste_and_no_keys() {
    let (mut app, field, log) = app_with("input");
    paste(&mut app, "qx");
    assert_eq!(value(&app, field), "qx");
    let fired = log.borrow().clone();
    assert_eq!(fired[0], "paste qx");
    let count = |name: &str| fired.iter().filter(|e| e.starts_with(name)).count();
    assert_eq!(
        (count("paste"), count("input"), count("keydown")),
        (1, 1, 0),
        "{fired:?}"
    );

    // One undo step takes it back.
    let undo = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);
    app.handle_event(Event::Key(undo));
    assert_eq!(value(&app, field), "");
}

#[test]
fn a_line_break_in_it_does_not_send_the_form() {
    let (mut app, field, log) = app_with("input");
    paste(&mut app, "one\rtwo\r");
    assert_eq!(value(&app, field), "one two", "a text field holds one line");
    assert!(!log.borrow().iter().any(|e| e == "submit"), "{log:?}");
}

#[test]
fn a_terminals_line_ends_are_line_feeds() {
    // Terminals send a carriage return for each line end they paste.
    let (mut app, field, log) = app_with("textarea");
    paste(&mut app, "a\rb\r\nc\nd");
    assert_eq!(value(&app, field), "a\nb\nc\nd");
    assert_eq!(log.borrow()[0], "paste a\nb\nc\nd");
}

#[test]
fn with_no_field_focused_it_runs_none_of_the_apps_keys() {
    let (mut app, _, log) = app_with("input");
    app.dom_mut().set_focused(None);
    log.borrow_mut().clear();
    paste(&mut app, "quit");
    assert_eq!(*log.borrow(), ["paste quit"]);
    assert!(!app.should_quit());
}

#[test]
fn a_listener_can_take_it() {
    let (mut app, field, _) = app_with("input");
    let taken = ListenerOptions::default();
    app.dom_mut()
        .add_event_listener(field, "paste", taken, |ctx| ctx.event.prevent_default())
        .unwrap();
    paste(&mut app, "x");
    assert_eq!(value(&app, field), "");
}

#[test]
fn it_shows_in_the_next_frame() {
    let (mut app, _, _) = app_with("input");
    paste(&mut app, "hello");
    app.draw_if_dirty().unwrap();
    let row: String = (0..12)
        .filter_map(|x| {
            app.terminal()
                .buffer()
                .cell(x, 0)
                .map(|c| c.symbol().to_string())
        })
        .collect();
    assert!(row.contains("hello"), "{row:?}");
}

#[test]
fn an_empty_one_leaves_the_selection() {
    // A terminal may send one for a clipboard without text.
    let (mut app, field, log) = app_with("input");
    paste(&mut app, "keep");
    let all = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
    app.handle_event(Event::Key(all));
    log.borrow_mut().clear();
    for nothing in ["", "\r"] {
        paste(&mut app, nothing);
        assert_eq!(value(&app, field), "keep", "{nothing:?}");
    }
    assert!(
        !log.borrow().iter().any(|e| e.starts_with("input")),
        "{log:?}"
    );
}

#[test]
fn a_listener_may_move_the_focus_or_drop_the_field() {
    let (mut app, area, _) = app_with("textarea");
    let form = app.dom().node(area).parent_node().unwrap().id();
    let line = app.dom_mut().create_element("input");
    app.dom_mut().append_child(form, line).unwrap();
    app.draw_if_dirty().unwrap();
    app.dom_mut()
        .add_event_listener(area, "paste", ListenerOptions::default(), move |ctx| {
            ctx.dom.node_mut(line).focus();
        })
        .unwrap();
    paste(&mut app, "a\rb");
    assert_eq!(value(&app, area), "");
    assert_eq!(
        value(&app, line),
        "a b",
        "the field it goes to holds one line"
    );

    app.dom_mut()
        .add_event_listener(line, "paste", ListenerOptions::default(), move |ctx| {
            ctx.dom.drop_subtree(line).unwrap();
        })
        .unwrap();
    paste(&mut app, "x");
    assert_eq!(app.dom().focused(), None);
}
