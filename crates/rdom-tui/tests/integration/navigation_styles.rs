//! A screen whose styles come with it — a `<style>`, a stylesheet its handler
//! pushes, or the first frame — has its focus and scroll put in place once they
//! are known (`specs/NAVIGATION.md` rule 9).

use rdom_tui::prelude::*;

fn app(
    href: &str,
    sheet: Stylesheet,
    show: fn(&mut TuiEventCtx<'_>, NodeId),
) -> (App<TestBackend>, NodeId) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    rdom_parser::parse_into(&mut dom, "<button autofocus>b</button><main></main>", root).unwrap();
    let main = dom.query_selector("main").unwrap().id();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        show(ctx, main)
    })
    .unwrap();
    let t = Terminal::new(TestBackend::new(20, 5)).unwrap();
    let app = App::with_backend(dom, sheet, t)
        .unwrap()
        .with_location(href)
        .unwrap();
    (app, main)
}

const HIDDEN: &str = "<div popover><input autofocus></div>";
const HIDDEN_AND_STYLE: &str =
    "<style>p { color: red }</style><div popover><input autofocus></div>";

fn fill(ctx: &mut TuiEventCtx<'_>, main: NodeId, html: &'static str) {
    ctx.intercept(async move |page| {
        page.with(|ctx| {
            ctx.dom.clear_children(main).unwrap();
            if ctx.dom.location().pathname() == "/hidden" {
                rdom_parser::parse_into(ctx.dom, html, main).unwrap();
            }
        })
    });
}

#[test]
fn a_hidden_autofocus_gets_nothing() {
    let (mut app, _) = app("/", Stylesheet::new(), |ctx, main| fill(ctx, main, HIDDEN));
    app.draw_if_dirty().unwrap();
    let button = app.dom().query_selector("button").unwrap().id();
    assert_eq!(app.dom().focused(), Some(button));
    app.navigate("/hidden").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(
        app.dom().focused(),
        Some(button),
        "a closed popover's autofocus takes nothing"
    );
}

#[test]
fn one_beside_a_style_element() {
    let (mut app, _) = app("/", Stylesheet::new(), |ctx, main| {
        fill(ctx, main, HIDDEN_AND_STYLE)
    });
    app.draw_if_dirty().unwrap();
    let button = app.dom().query_selector("button").unwrap().id();
    app.navigate("/hidden").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(
        app.dom().focused(),
        Some(button),
        "a closed popover's autofocus takes nothing"
    );
}

#[test]
fn one_at_the_start() {
    let (mut app, _) = app("/hidden", Stylesheet::new(), |ctx, main| {
        fill(ctx, main, HIDDEN)
    });
    app.draw_if_dirty().unwrap();
    let button = app.dom().query_selector("button").unwrap().id();
    assert_eq!(app.dom().focused(), Some(button));
}

#[test]
fn one_a_pushed_sheet_hides() {
    let (mut app, _) = app("/", Stylesheet::new(), |ctx, main| {
        ctx.intercept(async move |page| {
            page.with(|ctx| {
                ctx.dom.clear_children(main).unwrap();
                if ctx.dom.location().pathname() == "/hidden" {
                    rdom_parser::parse_into(ctx.dom, "<div class=h><input autofocus></div>", main)
                        .unwrap();
                    ctx.push_stylesheet(rdom_css::from_css(".h { display: none }"));
                }
            })
        });
    });
    app.draw_if_dirty().unwrap();
    let button = app.dom().query_selector("button").unwrap().id();
    app.navigate("/hidden").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(app.dom().focused(), Some(button));
}

#[test]
fn back_scrolls_what_a_pushed_sheet_makes_scroll() {
    use std::cell::Cell;
    thread_local!(static SHEET: Cell<Option<rdom_tui::StylesheetId>> = const { Cell::new(None) });
    let (mut app, _) = app(
        "/tall",
        rdom_css::from_css("button { display: none }"),
        |ctx, main| {
            ctx.intercept(async move |page| {
                page.with(|ctx| {
                    if let Some(old) = SHEET.take() {
                        ctx.remove_stylesheet(old);
                    }
                    ctx.dom.clear_children(main).unwrap();
                    if ctx.dom.location().pathname() == "/tall" {
                        rdom_parser::parse_into(
                            ctx.dom,
                            "<div id=list><div class=row></div></div>",
                            main,
                        )
                        .unwrap();
                        SHEET.set(Some(ctx.push_stylesheet(rdom_css::from_css(
                            "#list { height: 4; overflow: auto } .row { height: 40 }",
                        ))));
                    }
                })
            });
        },
    );
    app.draw_if_dirty().unwrap();
    let list = |app: &App<TestBackend>| app.dom().query_selector("#list").unwrap().id();
    let l = list(&app);
    app.dom_mut().node_mut(l).set_scroll_top(10).unwrap();
    app.draw_if_dirty().unwrap();
    app.navigate("/").unwrap();
    app.draw_if_dirty().unwrap();
    app.dom_mut().navigation().back().unwrap();
    app.advance(0).unwrap();
    app.advance(0).unwrap();
    let l = list(&app);
    assert_eq!(app.dom().node(l).scroll_top(), Some(10));
}

/// What the handler scrolled into view stays there.
#[test]
fn a_scroll_of_the_handler_stays_when_its_sheet_comes_later() {
    let sheet = "#list { height: 4; overflow: auto } .row { height: 10 }";
    let (mut app, main) = app("/", Stylesheet::new(), |_, _| {});
    let root = app.dom().root();
    app.dom_mut()
        .add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
            ctx.intercept(async move |page| {
                page.with(|ctx| {
                    ctx.dom.clear_children(main).unwrap();
                    let rows = r#"<div id=list><div class=row></div><div class=row id=b></div><div class=row></div></div>"#;
                    rdom_parser::parse_into(ctx.dom, rows, main).unwrap();
                    ctx.push_stylesheet(rdom_css::from_css(sheet));
                    let b = ctx.dom.query_selector("#b").unwrap().id();
                    ctx.dom.node_mut(b).scroll_into_view().unwrap();
                })
            });
        })
        .unwrap();
    app.draw_if_dirty().unwrap();
    app.navigate("/x").unwrap();
    app.draw_if_dirty().unwrap();
    let list = app.dom().query_selector("#list").unwrap();
    assert_eq!(list.scroll_top(), Some(10));
}
