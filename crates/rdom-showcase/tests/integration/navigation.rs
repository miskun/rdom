//! The showcase's screens: every demo has a location, whatever leads there
//! shows it, and Back returns to the last one. Each test drives the app the
//! binary runs, as a person does.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use rdom_showcase::{DEMOS, ShellHandles, shell::base_stylesheet};
use rdom_tui::prelude::*;
use rdom_tui::render::TestBackend;

use crate::common::{showcase_at, shown_demo};

fn press(app: &mut App<TestBackend>, code: KeyCode, modifiers: KeyModifiers) {
    app.handle_event(Event::Key(KeyEvent::new(code, modifiers)));
    app.advance(0).unwrap();
}

fn click(app: &mut App<TestBackend>, node: NodeId) {
    let at = app.dom().node(node).ext().expect("an element").layout;
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        app.handle_event(Event::Mouse(MouseEvent {
            kind,
            column: u16::try_from(at.x).unwrap() + 5,
            row: u16::try_from(at.y).unwrap(),
            modifiers: KeyModifiers::NONE,
        }));
    }
    app.advance(0).unwrap();
}

fn row(app: &App<TestBackend>, slug: &str) -> NodeId {
    let row = format!("[data-demo-slug='{slug}']");
    app.dom().query_selector(&row).expect("a row").id()
}

/// The slug of the sidebar's selected row.
fn selected(app: &App<TestBackend>) -> Option<String> {
    let row = app.dom().query_selector(".sidebar [data-rdom-active]")?;
    row.get_attribute("data-demo-slug").map(str::to_owned)
}

fn shown(app: &App<TestBackend>, shell: ShellHandles) -> Option<&'static str> {
    shown_demo(app.dom(), shell).map(|i| DEMOS[i].slug())
}

fn at(app: &App<TestBackend>) -> String {
    app.dom().location().href()
}

/// Whether the sidebar shows `node`'s row.
fn in_sidebar(app: &App<TestBackend>, node: NodeId) -> bool {
    let tree = app.dom().query_selector(".sidebar-tree").unwrap();
    let port = tree.ext().unwrap().content_layout;
    let y = app.dom().node(node).ext().unwrap().layout.y;
    (port.y..port.y + i32::from(port.height)).contains(&y)
}

#[test]
fn a_click_in_the_sidebar_changes_the_location_and_shows_the_demo() {
    let (mut app, shell) = showcase_at("/", 123, 26);
    assert_eq!(shown(&app, shell), Some("layout/hello-world"));
    let to = row(&app, "layout/border-collapse");
    click(&mut app, to);
    assert_eq!(at(&app), "/layout/border-collapse");
    assert_eq!(shown(&app, shell), Some("layout/border-collapse"));
    assert_eq!(selected(&app).as_deref(), Some("layout/border-collapse"));
}

#[test]
fn alt_left_and_right_go_through_the_demos_and_their_rows() {
    let (mut app, shell) = showcase_at("/", 123, 26);
    for slug in ["layout/flex-row", "layout/border-collapse"] {
        let to = row(&app, slug);
        click(&mut app, to);
    }
    for (key, slug) in [
        (KeyCode::Left, "layout/flex-row"),
        (KeyCode::Left, "layout/hello-world"),
        (KeyCode::Right, "layout/flex-row"),
    ] {
        press(&mut app, key, KeyModifiers::ALT);
        assert_eq!(shown(&app, shell), Some(slug));
        assert_eq!(selected(&app).as_deref(), Some(slug));
    }
    // The arrows go on from the row that Back selected.
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&app).as_deref(), Some("layout/border-collapse"));
}

/// The sidebar is scrolled to the row, whatever its offset was when the demo
/// was left, and also when its category was collapsed since.
#[test]
fn back_brings_the_row_of_its_demo_into_view() {
    let (mut app, shell) = showcase_at("/", 123, 16);
    press(&mut app, KeyCode::End, KeyModifiers::NONE);
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let last = selected(&app).expect("a demo");
    assert_eq!(shown(&app, shell), Some(&*last));
    let first = row(&app, "layout/hello-world");
    assert!(!in_sidebar(&app, first), "scrolled away");
    // The first row is in view again, but not where the entry was left.
    let tree = app.dom().query_selector(".sidebar-tree").unwrap().id();
    app.dom_mut().node_mut(tree).set_scroll_top(0).unwrap();
    let category = app.dom().node(first).parent_node().unwrap();
    let category = category.parent_node().unwrap().id();
    app.dom_mut()
        .set_attribute(category, "aria-expanded", "false")
        .unwrap();
    app.advance(0).unwrap();

    press(&mut app, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(shown(&app, shell), Some("layout/hello-world"));
    app.advance(0).unwrap();
    assert!(in_sidebar(&app, first));
    press(&mut app, KeyCode::Right, KeyModifiers::ALT);
    app.advance(0).unwrap();
    let last = row(&app, &last);
    assert!(in_sidebar(&app, last));
}

#[test]
fn it_starts_at_any_demo() {
    for demo in DEMOS {
        let (app, shell) = showcase_at(&format!("/{}", demo.slug()), 123, 26);
        assert_eq!(shown(&app, shell), Some(demo.slug()));
        assert_eq!(selected(&app).as_deref(), Some(demo.slug()));
    }
}

#[test]
fn an_unknown_location_says_so_and_back_leads_away() {
    let (mut app, shell) = showcase_at("/layout/no-such-demo", 123, 26);
    let said = |app: &App<TestBackend>| app.dom().node(shell.main).text_content();
    assert_eq!(said(&app), "There is nothing at /layout/no-such-demo.");
    assert_eq!(shown(&app, shell), None);
    assert_eq!(selected(&app), None);
    assert_eq!(app.style_sheets().len(), 1, "the base sheet only");

    let to = row(&app, "layout/flex-row");
    click(&mut app, to);
    app.navigate("/nowhere").unwrap();
    app.advance(0).unwrap();
    assert_eq!(said(&app), "There is nothing at /nowhere.");
    assert_eq!(app.style_sheets().len(), 1);
    press(&mut app, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(shown(&app, shell), Some("layout/flex-row"));
}

#[test]
fn the_last_demos_stylesheet_is_gone_wherever_one_goes() {
    let rules = |sheet: &Stylesheet| -> Vec<String> {
        let rules = sheet.rules().iter();
        rules.map(|r| r.source_text.clone()).collect()
    };
    let (mut app, _) = showcase_at("/", 123, 26);
    let on_stack = |app: &App<TestBackend>| -> Vec<Vec<String>> {
        app.style_sheets().into_iter().map(rules).collect()
    };
    let only = |i: usize| vec![rules(&base_stylesheet()), rules(&DEMOS[i].stylesheet())];
    assert_eq!(on_stack(&app), only(0));
    for i in [1, 2] {
        let to = row(&app, DEMOS[i].slug());
        click(&mut app, to);
        assert_eq!(on_stack(&app), only(i), "a click");
    }
    press(&mut app, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(on_stack(&app), only(1), "Back");
    app.dom_mut().navigation().reload().unwrap();
    app.advance(0).unwrap();
    assert_eq!(on_stack(&app), only(1), "a reload");
}

/// Enter or a click on a row puts the focus where the demo wants it, and
/// typing goes there. (The tree took it back before.)
#[test]
fn a_row_leads_into_the_demos_autofocus_field() {
    for by_mouse in [false, true] {
        let (mut app, _) = showcase_at("/", 123, 60);
        let to = row(&app, "forms/tab-form");
        if by_mouse {
            click(&mut app, to);
        } else {
            while selected(&app).as_deref() != Some("forms/tab-form") {
                press(&mut app, KeyCode::Down, KeyModifiers::NONE);
            }
            press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        }
        press(&mut app, KeyCode::Char('A'), KeyModifiers::NONE);
        let field = app.dom().query_selector("[name=name]").unwrap();
        assert_eq!(app.dom().focused(), Some(field.id()), "mouse: {by_mouse}");
        assert_eq!(field.value().as_deref(), Some("A"));
    }
}

/// A demo that scrolls starts at its top, and the status bar says where it is,
/// not where the last one was.
#[test]
fn a_tall_demo_after_a_scrolled_one_starts_at_its_top() {
    let (mut app, shell) = showcase_at("/builtins/dom-api", 80, 16);
    let pane = shell.main;
    app.dom_mut().node_mut(pane).set_scroll_top(10).unwrap();
    app.advance(0).unwrap();
    let bar = |app: &App<TestBackend>| app.dom().node(shell.status_bar_hints).text_content();
    assert!(bar(&app).contains("cell 10/"), "{}", bar(&app));

    app.navigate("/builtins/ua-chrome").unwrap();
    for _ in 0..3 {
        app.advance(0).unwrap();
    }
    assert_eq!(app.dom().node(pane).scroll_top(), Some(0));
    assert!(bar(&app).contains("cell 0/"), "{}", bar(&app));

    press(&mut app, KeyCode::Left, KeyModifiers::ALT);
    app.advance(0).unwrap();
    assert_eq!(
        app.dom().node(pane).scroll_top(),
        Some(10),
        "as it was left"
    );
}
