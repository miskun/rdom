//! The rules, invariants and attacks of `specs/NAVIGATION.md`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crossterm::event::{Event as CtEvent, KeyCode, KeyEvent, KeyModifiers};
use rdom_core::{ListenerOptions, NodeId};

use super::{NavigateOptions, NavigationError, TuiNavigate};
use crate::render::{Terminal, TestBackend};
use crate::runtime::url_opener::MemoryUrlOpener;
use crate::{
    AbortSignal, App, DomHandle, Overflow, Size, Stylesheet, TuiAccessorsMut, TuiDocAccessors,
    TuiDom, TuiNodeExt, TuiStyle, TuiTimers,
};

type Log = Rc<RefCell<Vec<String>>>;

fn sheet() -> Stylesheet {
    let scroller = TuiStyle::new()
        .height(Size::Fixed(3))
        .overflow(Overflow::Auto);
    Stylesheet::new().rule(".list", scroller).unwrap()
}

fn page() -> (TuiDom, NodeId) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let main = dom.create_element("main");
    dom.append_child(root, main).unwrap();
    (dom, main)
}

fn app(dom: TuiDom) -> App<TestBackend> {
    let terminal = Terminal::new(TestBackend::new(20, 8)).unwrap();
    App::with_backend(dom, sheet(), terminal)
        .unwrap()
        .with_virtual_clock()
}

fn child(dom: &mut TuiDom, of: NodeId, tag: &str, attributes: &[(&str, &str)]) -> NodeId {
    let n = dom.create_element(tag);
    for (name, value) in attributes {
        dom.set_attribute(n, name, value).unwrap();
    }
    let text = dom.create_text_node(tag);
    dom.append_child(n, text).unwrap();
    dom.append_child(of, n).unwrap();
    n
}

/// Shows each location's path in `main`, and logs it and the events.
fn shows_paths(dom: &mut TuiDom, main: NodeId) -> Log {
    let log = Log::default();
    let root = dom.root();
    let l = log.clone();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let log = l.clone();
        ctx.intercept(async move |page| {
            page.with(|ctx| {
                let at = ctx.dom.location().href();
                ctx.dom.set_text_content(main, &at).unwrap();
                log.borrow_mut().push(at);
            });
        });
    })
    .unwrap();
    log
}

fn logs_events(dom: &mut TuiDom, log: &Log, names: &[&'static str]) {
    let root = dom.root();
    for &name in names {
        let l = log.clone();
        dom.add_event_listener(root, name, ListenerOptions::default(), move |ctx| {
            let at = ctx.dom.location().href();
            l.borrow_mut().push(format!("{name} {at}"));
        })
        .unwrap();
    }
}

fn history(app: &mut App<TestBackend>) -> Vec<String> {
    let mut navigation = app.dom_mut().navigation();
    let entries = navigation.entries();
    entries.iter().map(|e| e.location().href()).collect()
}

fn at(app: &App<TestBackend>) -> String {
    app.dom().location().href()
}

fn back(app: &mut App<TestBackend>) -> Result<(), NavigationError> {
    let answer = app.dom_mut().navigation().back();
    app.advance(0).unwrap();
    answer
}

fn key(app: &mut App<TestBackend>, code: KeyCode, modifiers: KeyModifiers) {
    app.handle_event(CtEvent::Key(KeyEvent::new(code, modifiers)));
    app.draw_if_dirty().unwrap();
}

fn text(app: &App<TestBackend>, n: NodeId) -> String {
    app.dom().node(n).text_content()
}

/// A wait the test ends.
#[derive(Clone, Default)]
struct Gate(Rc<RefCell<(bool, Vec<std::task::Waker>)>>);

impl Gate {
    fn open(&self) {
        let wakers = {
            let mut g = self.0.borrow_mut();
            g.0 = true;
            std::mem::take(&mut g.1)
        };
        wakers.into_iter().for_each(std::task::Waker::wake);
    }

    async fn passed(&self) {
        std::future::poll_fn(|cx| {
            let mut g = self.0.borrow_mut();
            if g.0 {
                return std::task::Poll::Ready(());
            }
            g.1.push(cx.waker().clone());
            std::task::Poll::Pending
        })
        .await
    }
}

/// A `navigate` listener that runs `handler` for every screen.
fn on_navigate<F>(dom: &mut TuiDom, handler: impl Fn() -> F + 'static)
where
    F: AsyncFnOnce(DomHandle) + 'static,
{
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        ctx.intercept(handler());
    })
    .unwrap();
}

/// Goes on to `to` from the listener whenever the destination is `from`.
fn redirects(dom: &mut TuiDom, from: &'static str, to: &'static str) {
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let d = ctx.event.detail.as_navigate().unwrap();
        if d.destination.href() == from {
            ctx.dom.navigation().navigate(to).ok();
        }
    })
    .unwrap();
}

// ── The start ───────────────────────────────────────────────────────

#[test]
fn the_first_frame_shows_the_screen_it_starts_at() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom).with_location("/pods/web?ns=a").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(text(&app, main), "/pods/web?ns=a");
    let row: String = (0..14)
        .map(|x| {
            app.terminal()
                .buffer()
                .cell(x, 0)
                .unwrap()
                .symbol()
                .to_owned()
        })
        .collect();
    assert_eq!(row, "/pods/web?ns=a");
    app.draw_if_dirty().unwrap();
    app.advance(100).unwrap();
    assert_eq!(*log.borrow(), ["/pods/web?ns=a"], "once");
    assert_eq!(history(&mut app), ["/pods/web?ns=a"]);
}

#[test]
fn whatever_drives_the_app_first_starts_it() {
    type Drive = fn(&mut App<TestBackend>);
    let drives: [Drive; 5] = [
        |app| app.draw_if_dirty().unwrap(),
        |app| app.advance(0).unwrap(),
        |app| app.handle_event(CtEvent::Resize(30, 9)),
        |app| assert!(app.wait_until(Default::default(), |_| true).unwrap()),
        |app| app.navigate("/a").unwrap(),
    ];
    for (i, drive) in drives.into_iter().enumerate() {
        let (mut dom, main) = page();
        let log = shows_paths(&mut dom, main);
        let mut app = app(dom);
        drive(&mut app);
        assert_eq!(log.borrow()[0], "/", "drive {i}");
    }
    // On the wall clock `wait_until` has a path of its own.
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let terminal = Terminal::new(TestBackend::new(20, 8)).unwrap();
    let mut app = App::with_backend(dom, sheet(), terminal).unwrap();
    app.wait_until(Default::default(), |_| true).unwrap();
    assert_eq!(*log.borrow(), ["/"]);
}

#[test]
fn a_start_that_is_no_location_is_an_error() {
    for bad in ["https://example.org/", "//host/x", "javascript:x"] {
        let (dom, _) = page();
        let answer = app(dom).with_location(bad).map(|_| ());
        assert_eq!(answer, Err(NavigationError::InvalidUrl), "{bad}");
    }
}

#[test]
fn the_start_with_a_fragment_shows_its_screen() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom).with_location("/a#x").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(*log.borrow(), ["/a#x"]);
}

#[test]
fn a_canceled_start_has_no_screen_until_the_app_goes_somewhere() {
    let (mut dom, main) = page();
    let root = dom.root();
    let log = shows_paths(&mut dom, main);
    let first = Cell::new(true);
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        if first.replace(false) {
            ctx.event.prevent_default();
        }
    })
    .unwrap();
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    app.advance(50).unwrap();
    assert!(log.borrow().is_empty());
    // On the page it is at, but nobody showed that yet.
    app.navigate("/#a").unwrap();
    assert_eq!(*log.borrow(), ["/#a"]);
    assert_eq!(history(&mut app), ["/#a"]);
}

// ── One step ────────────────────────────────────────────────────────

#[test]
fn the_event_says_where_to_and_how() {
    let (mut dom, _) = page();
    let root = dom.root();
    let log = Log::default();
    let l = log.clone();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let d = ctx.event.detail.as_navigate().unwrap();
        l.borrow_mut().push(format!(
            "{} {:?} key {} hash {} person {} from {}",
            d.destination,
            d.navigation_type,
            d.key.is_some(),
            d.hash_change,
            d.user_initiated,
            ctx.dom.location(),
        ));
    })
    .unwrap();
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.navigate("#x").unwrap();
    app.navigate("/a").unwrap();
    app.navigate("/a").unwrap();
    app.dom_mut().navigation().reload().unwrap();
    back(&mut app).unwrap();
    key(&mut app, KeyCode::Right, KeyModifiers::ALT);
    assert_eq!(
        *log.borrow(),
        [
            "/ Replace key false hash false person false from /",
            "/a Push key false hash false person false from /",
            "/a#x Push key false hash true person false from /a",
            "/a Push key false hash false person false from /a#x",
            "/a Replace key false hash false person false from /a",
            "/a Reload key false hash false person false from /a",
            "/a#x Traverse key true hash true person false from /a",
            "/a Traverse key true hash true person true from /a#x",
        ]
    );
}

#[test]
fn canceled_nothing_has_changed() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let root = dom.root();
    let dirty = Rc::new(Cell::new(false));
    let d = dirty.clone();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        if d.get() {
            ctx.event.prevent_default();
        }
    })
    .unwrap();
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    app.navigate("/list").unwrap();
    app.navigate("/form").unwrap();
    let screen = app.dom_mut().navigation().signal();
    dirty.set(true);
    log.borrow_mut().clear();
    logs_events(
        app.dom_mut(),
        &log,
        &["currententrychange", "navigatesuccess", "navigateerror"],
    );
    let canceled = Err(NavigationError::Canceled);
    assert_eq!(app.navigate("/other"), canceled);
    assert_eq!(back(&mut app), canceled);
    assert_eq!(app.dom_mut().navigation().reload(), canceled);
    assert_eq!(at(&app), "/form");
    assert_eq!(text(&app, main), "/form");
    assert_eq!(history(&mut app), ["/", "/list", "/form"]);
    assert!(!screen.is_aborted());
    assert_eq!(*log.borrow(), ["navigateerror /form"; 3]);
    dirty.set(false);
    back(&mut app).unwrap();
    assert_eq!(text(&app, main), "/list");
}

#[test]
fn the_location_changes_before_the_handler_and_the_events() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.advance(0).unwrap();
    log.borrow_mut().clear();
    logs_events(
        app.dom_mut(),
        &log,
        &["navigate", "currententrychange", "navigatesuccess"],
    );
    app.navigate("/a").unwrap();
    assert_eq!(
        *log.borrow(),
        [
            "navigate /",
            "currententrychange /a",
            "/a",
            "navigatesuccess /a"
        ]
    );
}

#[test]
fn nobody_intercepts_and_the_screen_stays() {
    let (mut dom, main) = page();
    let root = dom.root();
    let gate = Gate::default();
    let g = gate.clone();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let d = ctx.event.detail.as_navigate().unwrap();
        if d.destination.pathname() == ctx.dom.location().pathname()
            && !d.destination.search().is_empty()
        {
            return;
        }
        let g = g.clone();
        ctx.intercept(async move |page| {
            g.passed().await;
            page.with(|ctx| ctx.dom.set_text_content(main, "shown").unwrap());
        });
    })
    .unwrap();
    let mut app = app(dom);
    app.navigate("/pods").unwrap();
    let screen = app.dom_mut().navigation().signal();
    app.navigate("?q=a").unwrap();
    assert_eq!(at(&app), "/pods?q=a");
    assert!(!screen.is_aborted());
    gate.open();
    app.advance(0).unwrap();
    assert_eq!(text(&app, main), "shown");
}

/// Search as you type: each one ends the last one's request.
#[test]
fn the_signal_of_one_nobody_intercepts_ends_at_the_next() {
    let (mut dom, _) = page();
    let root = dom.root();
    let signals: Rc<RefCell<Vec<AbortSignal>>> = Rc::default();
    let s = signals.clone();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let d = ctx.event.detail.as_navigate().unwrap();
        s.borrow_mut().push(d.signal.clone());
    })
    .unwrap();
    let mut app = app(dom);
    app.navigate("?q=a").unwrap();
    app.navigate("?q=ab").unwrap();
    let aborted: Vec<bool> = signals.borrow().iter().map(|s| s.is_aborted()).collect();
    assert_eq!(aborted, [true, true, false]);
}

// ── Leaving a screen ────────────────────────────────────────────────

/// Logs when it starts, when the wait is over, and when it is dropped.
struct Dropped(Log, String);
impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.borrow_mut().push(format!("{} dropped", self.1));
    }
}

fn loads_slowly(dom: &mut TuiDom, gate: &Gate) -> Log {
    let log = Log::default();
    let (l, gate) = (log.clone(), gate.clone());
    on_navigate(dom, move || {
        let (log, gate) = (l.clone(), gate.clone());
        async move |page: DomHandle| {
            let at = page.with(|ctx| ctx.dom.location().href());
            log.borrow_mut().push(format!("{at} starts"));
            let _dropped = Dropped(log.clone(), at.clone());
            if at != "/" {
                gate.passed().await;
            }
            log.borrow_mut().push(format!("{at} shows"));
        }
    });
    log
}

#[test]
fn a_screen_that_was_left_never_writes() {
    let (mut dom, _) = page();
    let gate = Gate::default();
    let log = loads_slowly(&mut dom, &gate);
    logs_events(&mut dom, &log, &["navigatesuccess", "navigateerror"]);
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    app.navigate("/a").unwrap();
    app.navigate("/b").unwrap();
    gate.open();
    app.advance(0).unwrap();
    assert_eq!(
        *log.borrow(),
        [
            "/ starts",
            "/ shows",
            "/ dropped",
            "navigatesuccess /",
            "/a starts",
            "navigateerror /b",
            "/a dropped",
            "/b starts",
            "/b shows",
            "/b dropped",
            "navigatesuccess /b",
        ]
    );
    assert_eq!(app.pending_tasks(), 0);
}

#[test]
fn back_while_a_screen_loads() {
    let (mut dom, _) = page();
    let gate = Gate::default();
    let log = loads_slowly(&mut dom, &gate);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    back(&mut app).unwrap();
    gate.open();
    app.advance(0).unwrap();
    assert!(!log.borrow().contains(&"/a shows".to_string()));
    assert_eq!(at(&app), "/");
    assert_eq!(app.pending_tasks(), 0);
}

#[test]
fn work_spawned_with_the_signal_ends_with_the_screen() {
    let (mut dom, _) = page();
    let running = Rc::new(Cell::new(0));
    let r = running.clone();
    on_navigate(&mut dom, move || {
        let running = r.clone();
        async move |page: DomHandle| {
            page.with(|ctx| {
                let left = ctx.dom.navigation().signal();
                ctx.spawn(async move |_| {
                    running.set(running.get() + 1);
                    left.until_aborted(std::future::pending::<()>()).await.ok();
                    running.set(running.get() - 1);
                });
            });
        }
    });
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    assert_eq!(running.get(), 1);
}

#[test]
fn a_handler_that_goes_elsewhere_finishes_its_turn_and_no_more() {
    let (mut dom, _) = page();
    let log = Log::default();
    let l = log.clone();
    on_navigate(&mut dom, move || {
        let log = l.clone();
        async move |page: DomHandle| {
            let at = page.with(|ctx| ctx.dom.location().href());
            if at == "/old" {
                page.with(|ctx| ctx.dom.navigation().navigate("/new").unwrap());
                log.borrow_mut().push("rest of the turn".into());
                Gate::default().passed().await;
                log.borrow_mut().push("never".into());
            }
            log.borrow_mut().push(at);
        }
    });
    let mut app = app(dom);
    app.navigate("/old").unwrap();
    app.advance(0).unwrap();
    assert_eq!(*log.borrow(), ["/", "rest of the turn", "/new"]);
    assert_eq!(history(&mut app), ["/", "/new"], "nobody saw /old");
    assert_eq!(app.pending_tasks(), 0);
}

#[test]
fn two_handlers_are_one_screen() {
    let (mut dom, _) = page();
    let gate = Gate::default();
    let log = loads_slowly(&mut dom, &gate);
    let l = log.clone();
    on_navigate(&mut dom, move || {
        let log = l.clone();
        async move |_: DomHandle| log.borrow_mut().push("second".into())
    });
    logs_events(&mut dom, &log, &["navigatesuccess"]);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    assert!(!log.borrow().contains(&"navigatesuccess /a".to_string()));
    gate.open();
    app.advance(0).unwrap();
    let done = log
        .borrow()
        .iter()
        .filter(|e| *e == "navigatesuccess /a")
        .count();
    assert_eq!(done, 1);
}

#[test]
fn intercepted_and_canceled_is_canceled() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), |ctx| {
        ctx.event.prevent_default();
    })
    .unwrap();
    let mut app = app(dom);
    assert_eq!(app.navigate("/a"), Err(NavigationError::Canceled));
    app.advance(0).unwrap();
    assert!(log.borrow().is_empty());
}

#[test]
fn a_panic_in_a_handler_or_a_listener_leaves_the_history_usable() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), |ctx| {
        let to = ctx.event.detail.as_navigate().unwrap().destination.href();
        assert!(to != "/listener", "a bad listener");
        if to == "/handler" {
            ctx.intercept(async |_| panic!("a bad handler"));
        }
    })
    .unwrap();
    let mut app = app(dom);
    app.advance(0).unwrap();
    for bad in ["/listener", "/handler"] {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = app.navigate(bad);
        }));
        assert!(caught.is_err(), "{bad}");
    }
    app.navigate("/a").unwrap();
    app.navigate("/b").unwrap();
    back(&mut app).unwrap();
    assert_eq!(log.borrow().last().unwrap(), "/a");
    assert_eq!(history(&mut app), ["/", "/handler", "/a", "/b"]);
}

// ── Redirects ───────────────────────────────────────────────────────

#[test]
fn a_listener_that_goes_elsewhere_wins() {
    let (mut dom, main) = page();
    redirects(&mut dom, "/old", "/new");
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    assert_eq!(app.navigate("/old"), Err(NavigationError::Canceled));
    assert_eq!(*log.borrow(), ["/", "/a", "/new"]);
    assert_eq!(history(&mut app), ["/", "/a", "/new"]);
}

#[test]
fn back_never_lands_on_a_redirect() {
    // At the start, in a listener.
    let (mut dom, main) = page();
    redirects(&mut dom, "/", "/pods");
    shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.navigate("/nodes").unwrap();
    assert_eq!(history(&mut app), ["/pods", "/nodes"]);
    back(&mut app).unwrap();
    assert_eq!(text(&app, main), "/pods");
}

#[test]
fn back_never_lands_on_a_redirect_of_a_handler() {
    let (mut dom, _) = page();
    on_navigate(&mut dom, || {
        async |page: DomHandle| {
            page.with(|ctx| {
                if ctx.dom.location().pathname() == "/" {
                    ctx.dom.navigation().navigate("/pods").unwrap();
                }
            });
        }
    });
    let mut app = app(dom);
    app.navigate("/nodes").unwrap();
    assert_eq!(history(&mut app), ["/pods", "/nodes"]);
}

/// The person, not the handler: Back leads to what was loading.
#[test]
fn a_link_followed_while_a_screen_loads_is_an_entry() {
    let (mut dom, main) = page();
    let link = child(&mut dom, main, "a", &[("href", "/b")]);
    let gate = Gate::default();
    loads_slowly(&mut dom, &gate);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.dom_mut().node_mut(link).click();
    assert_eq!(history(&mut app), ["/", "/a", "/b"]);
}

/// The one listener an app has goes elsewhere itself: a listener that runs
/// is not called again, so this must wait until it returned.
#[test]
fn the_listener_that_shows_the_screens_redirects() {
    let (mut dom, main) = page();
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let to = ctx.event.detail.as_navigate().unwrap().destination.href();
        if to == "/private" {
            assert_eq!(ctx.dom.navigation().navigate("/login"), Ok(()));
            return;
        }
        ctx.intercept(async move |page| {
            page.with(|ctx| ctx.dom.set_text_content(main, &to).unwrap());
        });
    })
    .unwrap();
    let mut app = app(dom).with_location("/private").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(text(&app, main), "/login");
    app.navigate("/a").unwrap();
    assert_eq!(app.navigate("/private"), Err(NavigationError::Canceled));
    assert_eq!(text(&app, main), "/login");
    assert_eq!(history(&mut app), ["/login", "/a", "/login"]);
}

#[test]
fn listeners_that_redirect_forever_are_stopped() {
    let (mut dom, main) = page();
    shows_paths(&mut dom, main);
    redirects(&mut dom, "/a", "/b");
    redirects(&mut dom, "/b", "/a");
    let mut app = app(dom);
    let answer = app.navigate("/a");
    assert_eq!(answer, Err(NavigationError::TooManyRedirects));
    assert_eq!(at(&app), "/");
    app.navigate("/c").unwrap();
    assert_eq!(history(&mut app), ["/", "/c"]);
}

#[test]
fn handlers_that_redirect_forever_are_stopped() {
    let (mut dom, _) = page();
    let stopped = Rc::new(Cell::new(false));
    let s = stopped.clone();
    on_navigate(&mut dom, move || {
        let stopped = s.clone();
        async move |page: DomHandle| {
            page.with(|ctx| {
                let to = match ctx.dom.location().pathname() {
                    "/a" => "/b",
                    "/b" => "/a",
                    _ => return,
                };
                let answer = ctx.dom.navigation().navigate(to);
                stopped.set(answer == Err(NavigationError::TooManyRedirects));
            });
        }
    });
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    assert!(stopped.get());
    app.navigate("/c").unwrap();
    assert_eq!(at(&app), "/c");
}

#[test]
fn an_entry_change_that_navigates_forever_is_stopped() {
    let (mut dom, _) = page();
    let root = dom.root();
    let n = Cell::new(0);
    let name = "currententrychange";
    dom.add_event_listener(root, name, ListenerOptions::default(), move |ctx| {
        n.set(n.get() + 1);
        let to = format!("/{}", n.get());
        ctx.dom.navigation().navigate(&to).ok();
    })
    .unwrap();
    let mut app = app(dom);
    app.navigate("/a").unwrap();
}

/// What a listener does to the query must not cost the screen its handler.
#[test]
fn an_entry_change_that_only_sets_the_query_keeps_the_screen_coming() {
    let (mut dom, main) = page();
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let d = ctx.event.detail.as_navigate().unwrap();
        if d.destination.search().is_empty() {
            ctx.intercept(async move |page| {
                page.with(|ctx| ctx.dom.set_text_content(main, "shown").unwrap());
            });
        }
    })
    .unwrap();
    let name = "currententrychange";
    dom.add_event_listener(root, name, ListenerOptions::default(), |ctx| {
        if ctx.dom.location().search().is_empty() {
            ctx.dom.navigation().navigate("?sort=name").unwrap();
        }
    })
    .unwrap();
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    assert_eq!(at(&app), "/?sort=name");
    assert_eq!(text(&app, main), "shown");
}

#[test]
fn an_entry_change_that_goes_to_another_screen_shows_only_that() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let root = dom.root();
    let name = "currententrychange";
    dom.add_event_listener(root, name, ListenerOptions::default(), |ctx| {
        if ctx.dom.location().href() == "/a" {
            ctx.dom.navigation().navigate("/b").unwrap();
        }
    })
    .unwrap();
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.advance(0).unwrap();
    assert_eq!(*log.borrow(), ["/", "/b"]);
}

#[test]
fn many_navigations_of_a_test_are_no_redirects() {
    let (mut dom, main) = page();
    shows_paths(&mut dom, main);
    let mut app = app(dom);
    for i in 0..150 {
        app.navigate(&format!("/{i}")).unwrap();
    }
    for i in 0..150 {
        let to = format!("/{i}");
        app.dom_mut().navigation().navigate(&to).unwrap();
    }
}

// ── The history ─────────────────────────────────────────────────────

#[test]
fn back_forward_and_a_new_way() {
    let (dom, _) = page();
    let mut app = app(dom);
    for to in ["/a", "/b", "/c"] {
        app.navigate(to).unwrap();
    }
    let c = app.dom_mut().navigation().current_entry().key();
    back(&mut app).unwrap();
    back(&mut app).unwrap();
    assert_eq!(at(&app), "/a");
    app.dom_mut().navigation().traverse_to(c).unwrap();
    assert_eq!(at(&app), "/c");
    let mut navigation = app.dom_mut().navigation();
    assert!(navigation.can_go_back() && !navigation.can_go_forward());
    navigation.back().unwrap();
    navigation.back().unwrap();
    navigation.navigate("/d").unwrap();
    assert_eq!(navigation.forward(), Err(NavigationError::NoEntry));
    assert_eq!(navigation.traverse_to(c), Err(NavigationError::NoEntry));
    assert_eq!(history(&mut app), ["/", "/a", "/d"]);
}

#[test]
fn back_at_the_first_entry() {
    let (dom, _) = page();
    let mut app = app(dom);
    app.advance(0).unwrap();
    assert_eq!(back(&mut app), Err(NavigationError::NoEntry));
    assert!(!app.dom_mut().navigation().can_go_back());
}

#[test]
fn an_entry_keeps_its_state_and_its_key() {
    let (dom, _) = page();
    let mut app = app(dom);
    app.advance(0).unwrap();
    let mut navigation = app.dom_mut().navigation();
    let options = NavigateOptions::new().state(7_u32);
    navigation.navigate_with("/a", options).unwrap();
    let key = navigation.current_entry().key();
    navigation.set_state("text".to_string());
    navigation.navigate("/b").unwrap();
    navigation.back().unwrap();
    let entry = navigation.current_entry();
    assert_eq!(entry.state::<String>().unwrap().as_str(), "text");
    assert!(entry.state::<u32>().is_none());
    let options = NavigateOptions::new().replace(true);
    navigation.navigate_with("/c", options).unwrap();
    let entry = navigation.current_entry();
    assert_eq!(entry.key(), key);
    assert!(entry.state::<String>().is_none());
    assert_eq!(history(&mut app), ["/", "/c", "/b"]);
}

#[test]
fn the_oldest_of_fifty_goes() {
    let (dom, _) = page();
    let mut app = app(dom);
    for i in 1..=60 {
        app.navigate(&format!("/{i}")).unwrap();
    }
    let all = history(&mut app);
    assert_eq!((all.len(), all[0].as_str()), (50, "/11"));
    back(&mut app).unwrap();
    assert_eq!(at(&app), "/59");
}

#[test]
fn a_document_no_app_runs_has_a_history() {
    let (mut dom, _) = page();
    let mut navigation = dom.navigation();
    navigation.navigate("/a/b").unwrap();
    navigation.navigate("../c?x#y").unwrap();
    for i in 0..200 {
        navigation.navigate(&format!("?{i}")).unwrap();
    }
    navigation.back().unwrap();
    assert_eq!(dom.location().href(), "/c?198");
    assert_eq!(
        dom.navigation().navigate("https://x.org"),
        Err(NavigationError::InvalidUrl),
        "nothing opens it"
    );
}

#[test]
#[should_panic(expected = "no App runs this document")]
fn intercept_without_an_app_says_so() {
    let (mut dom, main) = page();
    shows_paths(&mut dom, main);
    dom.navigation().navigate("/a").ok();
}

#[test]
#[should_panic(expected = "only in a `navigate` listener")]
fn intercept_elsewhere_says_so() {
    let (mut dom, main) = page();
    dom.add_event_listener(main, "click", ListenerOptions::default(), |ctx| {
        ctx.intercept(async |_| {});
    })
    .unwrap();
    let mut app = app(dom);
    app.dom_mut().node_mut(main).click();
}

// ── Links and keys ──────────────────────────────────────────────────

#[test]
fn a_link_leads_into_the_app() {
    let (mut dom, main) = page();
    let root = dom.root();
    let link = child(&mut dom, root, "a", &[("href", "pods/web 1")]);
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(link).focus();
    key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(*log.borrow(), ["/", "/pods/web%201"]);
    assert_eq!(text(&app, main), "/pods/web%201");
}

#[test]
fn a_link_with_a_scheme_leaves_the_app_as_it_is() {
    let (mut dom, main) = page();
    let root = dom.root();
    let links: Vec<NodeId> = [
        "https://x.org/a",
        "myapp:x",
        "javascript:x",
        "//host/x",
        "ja\tvascript:x",
    ]
    .iter()
    .map(|href| child(&mut dom, root, "a", &[("href", href)]))
    .collect();
    let log = shows_paths(&mut dom, main);
    let opener = Rc::new(MemoryUrlOpener::new());
    let mut app = app(dom).with_url_opener(opener.clone());
    app.advance(0).unwrap();
    for link in links {
        app.dom_mut().node_mut(link).click();
    }
    app.navigate("mailto:a@example.org").unwrap();
    assert_eq!(app.navigate("myapp:x"), Err(NavigationError::InvalidUrl));
    assert_eq!(*log.borrow(), ["/"]);
    assert_eq!(opener.opened(), ["https://x.org/a", "mailto:a@example.org"]);
}

/// A colon in the query is no scheme.
#[test]
fn a_link_with_a_colon_in_it() {
    let (dom, _) = page();
    let mut app = app(dom);
    app.navigate("/s?q=a:b").unwrap();
    app.navigate("./x:y").unwrap();
    assert_eq!(history(&mut app), ["/", "/s?q=a:b", "/x:y"]);
}

#[test]
fn alt_and_an_arrow_go_through_the_history() {
    let (mut dom, main) = page();
    shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    key(&mut app, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(text(&app, main), "/");
    key(&mut app, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(text(&app, main), "/");
    key(&mut app, KeyCode::Right, KeyModifiers::ALT);
    assert_eq!(text(&app, main), "/a");
    key(&mut app, KeyCode::Left, KeyModifiers::NONE);
    assert_eq!(text(&app, main), "/a");
}

#[test]
fn alt_and_an_arrow_are_the_text_fields_first() {
    let (mut dom, main) = page();
    let field = child(&mut dom, main, "input", &[("value", "one two")]);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.dom_mut().node_mut(field).focus();
    for _ in 0..4 {
        key(&mut app, KeyCode::Left, KeyModifiers::ALT);
    }
    assert_eq!(at(&app), "/a");
}

// ── Scroll and focus ────────────────────────────────────────────────

/// A list of twenty links at every path but `/item…`, built anew each time,
/// a sidebar link that stays, and a `gate` each screen waits for.
struct Lists {
    app: App<TestBackend>,
    main: NodeId,
    side: NodeId,
}

fn lists(gate: Option<Gate>) -> Lists {
    let (mut dom, main) = page();
    let root = dom.root();
    let side = child(&mut dom, root, "a", &[("href", "/")]);
    on_navigate(&mut dom, move || {
        let gate = gate.clone();
        async move |page: DomHandle| {
            if let Some(gate) = gate {
                gate.passed().await;
            }
            page.with(|ctx| {
                let old: Vec<NodeId> = ctx.dom.node(main).child_nodes().map(|c| c.id()).collect();
                old.into_iter()
                    .for_each(|c| ctx.dom.remove_child(main, c).unwrap());
                let at = ctx.dom.location();
                let list = ctx.dom.create_element("div");
                ctx.dom.set_attribute(list, "class", "list").unwrap();
                ctx.dom.set_attribute(list, "id", "list").unwrap();
                ctx.dom.append_child(main, list).unwrap();
                let kind = if at.pathname().starts_with("/item") {
                    "part"
                } else {
                    "item"
                };
                for i in 0..20 {
                    let row = ctx.dom.create_element("div");
                    ctx.dom.append_child(list, row).unwrap();
                    let (href, id) = (format!("/{kind}{i}"), format!("{kind}{i}"));
                    child(ctx.dom, row, "a", &[("href", &href), ("id", &id)]);
                }
            });
        }
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    Lists { app, main, side }
}

impl Lists {
    fn list(&self) -> NodeId {
        self.app.dom().get_element_by_id("list").unwrap()
    }

    fn scrolled(&self) -> i32 {
        self.app.dom().node(self.list()).tui_ext().unwrap().scroll_y
    }

    fn scroll(&mut self, y: i32) {
        let list = self.list();
        self.app.dom_mut().node_mut(list).set_scroll_top(y).unwrap();
        self.app.draw_if_dirty().unwrap();
        assert_eq!(self.scrolled(), y);
    }

    fn focused(&self) -> Option<String> {
        let dom = self.app.dom();
        let id = dom.focused()?;
        dom.node(id).get_attribute("href").map(str::to_owned)
    }

    fn focus(&mut self, id: &str) {
        let n = self.app.dom().get_element_by_id(id).unwrap();
        self.app.dom_mut().node_mut(n).focus();
        self.app.draw_if_dirty().unwrap();
    }
}

#[test]
fn back_is_where_it_was_left() {
    let mut s = lists(None);
    s.focus("item9");
    s.scroll(8);
    key(&mut s.app, KeyCode::Enter, KeyModifiers::NONE);
    s.app.advance(0).unwrap();
    assert_eq!(at(&s.app), "/item9");
    assert_eq!((s.scrolled(), s.focused()), (0, None), "a new screen");
    s.scroll(5);
    back(&mut s.app).unwrap();
    assert_eq!((s.scrolled(), s.focused()), (8, Some("/item9".into())));
    s.app.dom_mut().navigation().forward().unwrap();
    s.app.advance(0).unwrap();
    assert_eq!(s.scrolled(), 5);
}

#[test]
fn back_twice_before_the_screens_are_there_keeps_what_was_saved() {
    let gate = Gate::default();
    gate.open();
    let mut s = lists(Some(gate.clone()));
    s.scroll(8);
    s.app.navigate("/b").unwrap();
    s.app.advance(0).unwrap();
    s.scroll(6);
    s.app.navigate("/c").unwrap();
    s.app.advance(0).unwrap();
    gate.0.borrow_mut().0 = false;
    back(&mut s.app).unwrap();
    back(&mut s.app).unwrap();
    gate.open();
    s.app.advance(0).unwrap();
    assert_eq!((at(&s.app), s.scrolled()), ("/".into(), 8));
    s.app.dom_mut().navigation().forward().unwrap();
    s.app.advance(0).unwrap();
    assert_eq!((at(&s.app), s.scrolled()), ("/b".into(), 6));
}

/// The list stays there while it is loaded anew.
#[test]
fn what_the_person_does_meanwhile_stays() {
    let (mut dom, main) = page();
    let list = child(&mut dom, main, "div", &[("class", "list")]);
    let a = child(&mut dom, list, "a", &[("href", "/a")]);
    let b = child(&mut dom, list, "a", &[("href", "/b")]);
    for _ in 0..20 {
        child(&mut dom, list, "div", &[]);
    }
    let gate = Gate::default();
    gate.open();
    let g = gate.clone();
    on_navigate(&mut dom, move || {
        let g = g.clone();
        async move |_: DomHandle| g.passed().await
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    let scrolled = |app: &App<TestBackend>| app.dom().node(list).tui_ext().unwrap().scroll_y;
    app.dom_mut().node_mut(a).focus();
    app.dom_mut().node_mut(list).set_scroll_top(8).unwrap();
    app.navigate("/x").unwrap();
    app.dom_mut().node_mut(list).set_scroll_top(2).unwrap();
    app.dom_mut().node_mut(b).blur();
    app.advance(0).unwrap();
    // Untouched, it comes back.
    back(&mut app).unwrap();
    assert_eq!(scrolled(&app), 8);
    assert_eq!(app.dom().focused(), Some(a));
    app.dom_mut().navigation().forward().unwrap();
    app.advance(0).unwrap();
    gate.0.borrow_mut().0 = false;
    back(&mut app).unwrap();
    app.dom_mut().node_mut(list).set_scroll_top(4).unwrap();
    app.dom_mut().node_mut(b).focus();
    app.dom_mut().node_mut(list).set_scroll_top(5).unwrap();
    gate.open();
    app.advance(0).unwrap();
    assert_eq!(scrolled(&app), 5);
    assert_eq!(app.dom().focused(), Some(b));
}

#[test]
fn the_focus_outside_the_screen_stays() {
    let mut s = lists(None);
    let side = s.side;
    s.app.dom_mut().node_mut(side).focus();
    s.app.navigate("/b").unwrap();
    s.app.advance(0).unwrap();
    assert_eq!(s.app.dom().focused(), Some(side));
}

#[test]
fn a_new_autofocus_gets_the_focus() {
    let (mut dom, main) = page();
    let root = dom.root();
    let side = child(&mut dom, root, "input", &[("autofocus", "")]);
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                if ctx.dom.location().pathname() == "/form" {
                    child(ctx.dom, main, "input", &[("autofocus", ""), ("id", "name")]);
                }
            });
        }
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    assert_eq!(app.dom().focused(), Some(side));
    app.navigate("/form").unwrap();
    app.advance(0).unwrap();
    let name = app.dom().get_element_by_id("name").unwrap();
    assert_eq!(app.dom().focused(), Some(name));
    // One that was there already is not new.
    app.dom_mut().node_mut(name).blur();
    app.navigate("/form2").unwrap();
    app.advance(0).unwrap();
    assert_eq!(app.dom().focused(), None);
}

#[test]
fn an_element_taken_by_another_kind_does_not_get_the_focus() {
    let (mut dom, main) = page();
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                ctx.dom.set_text_content(main, "").unwrap();
                let first = ctx.dom.navigation().entries().len() == 1;
                let tag = if first { "input" } else { "button" };
                child(ctx.dom, main, tag, &[("id", "x")]);
            });
        }
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    let x = app.dom().get_element_by_id("x").unwrap();
    app.dom_mut().node_mut(x).focus();
    app.navigate("/b").unwrap();
    back(&mut app).unwrap();
    assert_eq!(app.dom().focused(), None);
}

#[test]
fn an_offset_past_the_new_end_is_the_end() {
    let (mut dom, main) = page();
    let list = child(&mut dom, main, "div", &[("class", "list")]);
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                ctx.dom.set_text_content(list, "").unwrap();
                let n = if ctx.dom.navigation().can_go_forward() {
                    5
                } else {
                    20
                };
                for _ in 0..n {
                    child(ctx.dom, list, "div", &[]);
                }
            });
        }
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(list).set_scroll_top(17).unwrap();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    let scrolled = |app: &App<TestBackend>| app.dom().node(list).tui_ext().unwrap().scroll_y;
    assert_eq!(
        scrolled(&app),
        0,
        "its children are new, so it starts at its top"
    );
    back(&mut app).unwrap();
    assert_eq!(scrolled(&app), 2);
}

/// After a resize there is no layout until the frame, and the new list has
/// none: the offset waits for it.
#[test]
fn a_resize_while_a_screen_loads_does_not_lose_the_offset() {
    let gate = Gate::default();
    gate.open();
    let mut s = lists(Some(gate.clone()));
    s.scroll(12);
    s.app.navigate("/item1").unwrap();
    s.app.advance(0).unwrap();
    gate.0.borrow_mut().0 = false;
    back(&mut s.app).unwrap();
    gate.open();
    s.app.handle_event(CtEvent::Resize(30, 8));
    s.app.draw_if_dirty().unwrap();
    assert_eq!((at(&s.app), s.scrolled()), ("/".into(), 12));
}

#[test]
fn a_fragment_scrolls_and_is_the_target() {
    let mut s = lists(None);
    let list = s.list();
    s.app.navigate("#item15").unwrap();
    s.app.draw_if_dirty().unwrap();
    let dom = s.app.dom();
    let item = dom.get_element_by_id("item15").unwrap();
    assert_eq!(s.list(), list, "the same screen");
    assert_eq!((s.scrolled(), dom.target()), (15, Some(item)));
    assert_eq!(dom.focused(), Some(item));
    // Again, after scrolling away.
    s.scroll(3);
    s.app.navigate("#item15").unwrap();
    assert_eq!((s.list(), s.scrolled()), (list, 15));
    back(&mut s.app).unwrap();
    assert_eq!((s.scrolled(), s.app.dom().target()), (0, None));
}

#[test]
fn a_fragment_of_a_new_screen_and_of_the_first() {
    let mut s = lists(None);
    s.app.navigate("/item3#part9").unwrap();
    s.app.advance(0).unwrap();
    assert_eq!(s.scrolled(), 9);
    assert_eq!(s.app.dom().target(), s.app.dom().get_element_by_id("part9"));

    // Before the first frame there is no layout: it waits for that.
    let (mut dom, main) = page();
    let list = child(&mut dom, main, "div", &[("class", "list")]);
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                for i in 0..20 {
                    child(ctx.dom, list, "p", &[("id", &format!("p{i}"))]);
                }
            });
        }
    });
    let mut app = app(dom).with_location("/#p9").unwrap();
    app.draw_if_dirty().unwrap();
    let y = app.dom().node(list).tui_ext().unwrap().scroll_y;
    assert!(y >= 9, "{y}");
    let _ = s.main;
}

#[test]
fn a_reload_keeps_the_place() {
    let mut s = lists(None);
    s.scroll(7);
    let list = s.list();
    s.app.dom_mut().navigation().reload().unwrap();
    s.app.advance(0).unwrap();
    assert_ne!(s.list(), list);
    assert_eq!(s.scrolled(), 7);
}

#[test]
fn navigating_from_a_timer_a_tick_and_another_thread() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.handle().inject(|ctx| {
        let go = |ctx: &mut crate::runtime::timers::TimerCtx<'_>| {
            ctx.dom.navigation().navigate("/timer").unwrap();
        };
        ctx.set_timeout(go, 5);
        ctx.dom.navigation().navigate("/injected").unwrap();
    });
    app.advance(0).unwrap();
    app.advance(10).unwrap();
    assert_eq!(*log.borrow(), ["/", "/injected", "/timer"]);
}

#[test]
fn a_link_in_the_app_is_not_sent_to_the_terminal() {
    let (mut dom, main) = page();
    for href in ["/pods", "#x", "https://x.org/"] {
        child(&mut dom, main, "a", &[("href", href)]);
    }
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    let buffer = app.terminal().buffer();
    let links: Vec<Option<String>> = (0..3)
        .map(|x| buffer.cell(x, 0).unwrap().link().map(str::to_owned))
        .collect();
    assert_eq!(links, [None, None, Some("https://x.org/".into())]);
}

#[derive(Clone, Default)]
struct Out(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
impl std::io::Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Out {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

/// A replay opens the app where the recorded one was asked to start, also
/// when a redirect led on from there.
#[test]
fn a_recording_says_where_it_started() {
    use crate::runtime::record::{Record, Recorder, read};
    let (mut dom, _) = page();
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), |ctx| {
        let to = &ctx.event.detail.as_navigate().unwrap().destination;
        if to.pathname() != "/login" {
            ctx.dom.navigation().navigate("/login").ok();
        }
    })
    .unwrap();
    let out = Out::default();
    let mut app = app(dom)
        .with_location("/notes?q=oat milk&n=2#a b")
        .unwrap()
        .with_recorder(Recorder::new(out.clone()));
    app.draw_if_dirty().unwrap();
    assert_eq!(app.dom().location().href(), "/login");
    let there = ("location", "/notes?q=oat%20milk&n=2#a%20b".to_string());
    assert!(app.recording_config().contains(&there));
    let Record::Header { config, .. } = &read(&out.text()).unwrap()[0] else {
        panic!("no header");
    };
    assert!(config.contains(&(there.0.to_string(), there.1)));
}

#[test]
fn a_location_given_after_the_recorder_cannot_replay() {
    use crate::runtime::record::Recorder;
    let out = Out::default();
    let mut app = app(page().0)
        .with_recorder(Recorder::new(out.clone()))
        .with_location("/notes")
        .unwrap();
    app.draw_if_dirty().unwrap();
    assert!(out.text().contains("unreplayable"), "{}", out.text());
}

#[path = "review_tests.rs"]
mod review;
