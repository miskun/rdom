//! The example's pager (`acid::page_through`): each page has a location.

use crossterm::event::{Event as CtEvent, KeyCode, KeyEvent, KeyModifiers};
use rdom_showcase::demos::acid;
use rdom_tui::prelude::*;
use rdom_tui::render::TestBackend;

/// The example's app at `href`, drawn, its load scripts run.
fn pager_at(href: &str, w: u16, h: u16) -> App<TestBackend> {
    let mut dom = TuiDom::new();
    acid::add_pager_footer(&mut dom);
    acid::page_through(&mut dom);
    let terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut app = App::with_backend(dom, acid::stylesheet(), terminal)
        .unwrap()
        .with_import_loader(acid::import_loader())
        .with_location(href)
        .unwrap();
    app.push_stylesheet(acid::late_stylesheet());
    app.push_stylesheet(acid::pager_stylesheet());
    settle(&mut app);
    app
}

fn settle(app: &mut App<TestBackend>) {
    for _ in 0..3 {
        app.advance(0).unwrap();
    }
}

fn press(app: &mut App<TestBackend>, code: KeyCode, modifiers: KeyModifiers) {
    app.handle_event(CtEvent::Key(KeyEvent::new(code, modifiers)));
}

/// The footer's text, and whether page `page` is the one in the document.
fn footer_and_page(app: &App<TestBackend>, page: u8) -> (String, bool) {
    let dom = app.dom();
    let label = dom.query_selector(".acid-pager-page").expect("a footer");
    let shown: Vec<u8> = (1..=acid::page_count())
        .filter(|p| dom.query_selector(&format!(".acid-page-{p}")).is_some())
        .collect();
    (label.text_content(), shown == [page])
}

/// Every page is at `/<page>`: the keys and Back go there, and the footer
/// says so.
#[test]
fn the_examples_pages_have_locations_and_a_history() {
    let (ctrl, alt) = (KeyModifiers::CONTROL, KeyModifiers::ALT);
    let mut app = pager_at("/3", 120, 51);
    let last = acid::page_count();
    for (code, modifiers, page) in [
        (KeyCode::Null, KeyModifiers::NONE, 3),
        (KeyCode::Char('n'), ctrl, 4),
        (KeyCode::Char('p'), ctrl, 3),
        (KeyCode::Char('p'), ctrl, 2),
        (KeyCode::Left, alt, 3),
        (KeyCode::Left, alt, 4),
        (KeyCode::Right, alt, 3),
    ] {
        press(&mut app, code, modifiers);
        settle(&mut app);
        assert_eq!(app.dom().location().href(), format!("/{page}"));
        let shown = (format!("acid page {page}/{last}"), true);
        assert_eq!(footer_and_page(&app, page), shown);
    }
}

#[test]
fn the_example_says_when_there_is_no_such_page() {
    for href in ["/0", "/99", "/one", "/1/2"] {
        let mut app = pager_at(href, 120, 51);
        let said = app.dom().query_selector(".acid").unwrap().text_content();
        assert_eq!(said, format!("There is nothing at {href}."));
        press(&mut app, KeyCode::Char('n'), KeyModifiers::CONTROL);
        settle(&mut app);
        assert_eq!(app.dom().location().href(), "/1");
        assert!(footer_and_page(&app, 1).1);
    }
}

/// Load scripts wait for the page's first frame. Those of a page left before
/// it do not run: its tiles are gone.
#[test]
fn a_page_left_before_its_first_frame_runs_no_scripts() {
    let mut app = pager_at("/1", 120, 51);
    for _ in 0..acid::page_count() {
        press(&mut app, KeyCode::Char('n'), KeyModifiers::CONTROL);
    }
    settle(&mut app);
    assert!(footer_and_page(&app, 1).1, "all the way round");
}

/// In a terminal too small for the page, the footer is over it on every page.
#[test]
fn the_footer_stays_over_every_page_in_a_small_terminal() {
    let mut app = pager_at("/1", 100, 40);
    for page in 1..=acid::page_count() {
        let buf = app.terminal().buffer();
        let row: String = (0..100)
            .map(|x| buf.cell(x, 39).unwrap().symbol())
            .collect();
        assert!(row.starts_with(&format!(" acid page {page}/")), "{row:?}");
        press(&mut app, KeyCode::Char('n'), KeyModifiers::CONTROL);
        settle(&mut app);
    }
}
