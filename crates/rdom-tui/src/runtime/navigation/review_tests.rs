//! What an adversarial review tried: reentrancy, junk, and what the person
//! does while a screen comes.

use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

fn scroll_y(app: &App<TestBackend>, n: NodeId) -> i32 {
    app.dom().node(n).tui_ext().unwrap().scroll_y
}

#[test]
fn alt_left_on_controls() {
    let mut bad = vec![];
    for kind in ["radio", "range", "checkbox", "tree"] {
        let (mut dom, main) = page();
        let (x, y);
        if kind == "tree" {
            y = child(&mut dom, main, "tree", &[]);
            let li = child(
                &mut dom,
                y,
                "treeitem",
                &[("tabindex", "0"), ("aria-expanded", "true")],
            );
            x = li;
        } else {
            x = child(
                &mut dom,
                main,
                "input",
                &[("type", kind), ("name", "n"), ("value", "50")],
            );
            y = child(
                &mut dom,
                main,
                "input",
                &[("type", kind), ("name", "n"), ("value", "60")],
            );
        }
        let mut app = app(dom);
        app.navigate("/a").unwrap();
        app.dom_mut().node_mut(x).focus();
        app.draw_if_dirty().unwrap();
        key(&mut app, KeyCode::Left, KeyModifiers::ALT);
        if at(&app) != "/" {
            bad.push(format!("{kind}: still at {} {y:?}", at(&app)));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn an_entry_change_without_an_app_ends() {
    let (mut dom, _) = page();
    let root = dom.root();
    let n = Cell::new(0);
    dom.add_event_listener(
        root,
        "currententrychange",
        ListenerOptions::default(),
        move |ctx| {
            n.set(n.get() + 1);
            let to = format!("/{}", n.get());
            ctx.dom.navigation().navigate(&to).ok();
        },
    )
    .unwrap();
    dom.navigation().navigate("/a").ok();
}

#[test]
fn navigations_before_the_app_do_not_cost_the_first_screen() {
    let (mut dom, main) = page();
    for i in 0..120 {
        dom.navigation().navigate(&format!("/{i}")).unwrap();
    }
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    assert_eq!(*log.borrow(), ["/119"]);
}

#[test]
fn a_document_taken_out_of_its_app_goes_on() {
    let (dom, _) = page();
    let mut app = app(dom);
    app.advance(0).unwrap();
    let mut dom = std::mem::replace(app.dom_mut(), TuiDom::new());
    drop(app);
    for i in 0..150 {
        assert_eq!(dom.navigation().navigate(&format!("/{i}")), Ok(()), "{i}");
    }
}

#[test]
fn an_id_with_a_percent_code_is_found() {
    let (mut dom, main) = page();
    let n = child(&mut dom, main, "div", &[("id", "a%20b")]);
    let mut app = app(dom);
    app.navigate("#a%20b").unwrap();
    assert_eq!(app.dom().target(), Some(n));
}

#[test]
fn an_empty_id_is_no_target() {
    let (mut dom, main) = page();
    for _ in 0..20 {
        child(&mut dom, main, "div", &[]);
    }
    child(&mut dom, main, "div", &[("id", "")]);
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    app.navigate("#").unwrap();
    assert_eq!(app.dom().target(), None);
}

#[test]
fn a_removed_element_is_no_target() {
    let (mut dom, main) = page();
    let n = child(&mut dom, main, "a", &[("id", "x"), ("href", "/q")]);
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    app.dom_mut().remove_child(main, n).unwrap();
    app.navigate("#x").unwrap();
    assert_eq!((app.dom().target(), app.dom().focused()), (None, None));
}

#[test]
fn a_click_of_code_is_not_the_person() {
    let (mut dom, main) = page();
    let link = child(&mut dom, main, "a", &[("href", "/x")]);
    let root = dom.root();
    let by = Rc::new(Cell::new(None));
    let b = by.clone();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        b.set(Some(ctx.event.detail.as_navigate().unwrap().user_initiated));
    })
    .unwrap();
    let mut app = app(dom);
    app.draw_if_dirty().unwrap();
    app.dom_mut().node_mut(link).click();
    assert_eq!(by.get(), Some(false));
}

fn mouse(app: &mut App<TestBackend>, x: u16, y: u16, modifiers: KeyModifiers) {
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        app.handle_event(CtEvent::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers,
        }));
    }
    app.draw_if_dirty().unwrap();
}

#[test]
fn a_click_in_an_editing_host_does_not_follow() {
    let mut bad = vec![];
    for (name, editable) in [("plain", false), ("editable", true)] {
        let (mut dom, main) = page();
        if editable {
            dom.set_attribute(main, "contenteditable", "true").unwrap();
        }
        child(&mut dom, main, "a", &[("href", "/x")]);
        let mut app = app(dom);
        app.draw_if_dirty().unwrap();
        mouse(&mut app, 0, 0, KeyModifiers::NONE);
        if at(&app) != "/" {
            bad.push(name);
        }
    }
    assert_eq!(bad, ["plain"]);
}

#[test]
fn to_the_current_entry_is_nothing() {
    let (mut dom, main) = page();
    let log = shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    let k = app.dom_mut().navigation().current_entry().key();
    app.dom_mut().navigation().traverse_to(k).unwrap();
    app.advance(0).unwrap();
    assert_eq!(*log.borrow(), ["/", "/a"]);
}

#[test]
fn an_external_href_is_stripped() {
    let (mut dom, main) = page();
    let link = child(&mut dom, main, "a", &[("href", "\n  https://x.org/ ")]);
    let opener = Rc::new(MemoryUrlOpener::new());
    let mut app = app(dom).with_url_opener(opener.clone());
    app.draw_if_dirty().unwrap();
    app.dom_mut().node_mut(link).click();
    assert_eq!(opener.opened(), ["https://x.org/"]);
}

#[test]
fn a_focus_listener_that_goes_elsewhere_ends_the_restore() {
    let (mut dom, main) = page();
    let list = child(&mut dom, main, "div", &[("class", "list")]);
    let side = child(&mut dom, main, "a", &[("href", "/z")]);
    let armed = Rc::new(Cell::new(false));
    let a = armed.clone();
    dom.add_event_listener(side, "focus", ListenerOptions::default(), move |ctx| {
        if a.get() {
            ctx.dom.navigation().navigate("/other").unwrap();
        }
    })
    .unwrap();
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                ctx.dom.set_text_content(list, "").unwrap();
                for _ in 0..20 {
                    child(ctx.dom, list, "div", &[]);
                }
            });
        }
    });
    let log = Log::default();
    logs_events(&mut dom, &log, &["navigatesuccess"]);
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(side).focus();
    app.dom_mut().node_mut(list).set_scroll_top(8).unwrap();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    app.dom_mut().node_mut(side).blur();
    armed.set(true);
    log.borrow_mut().clear();
    back(&mut app).unwrap();
    app.advance(0).unwrap();
    assert_eq!(at(&app), "/other");
    assert_eq!(
        (scroll_y(&app, list), log.borrow().clone()),
        (0, vec!["navigatesuccess /other".to_string()])
    );
}

#[test]
fn typing_meanwhile_keeps_the_focus() {
    let x = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
    assert!(back_with_a_key_meanwhile(x), "stays in the field");
}

/// The Enter that led here is let go, or Ctrl is touched: not typing.
#[test]
fn a_key_let_go_or_a_modifier_is_not_typing() {
    use crossterm::event::{KeyEventKind::Release, ModifierKeyCode::LeftControl};
    let none = KeyModifiers::NONE;
    let up = KeyEvent::new_with_kind(KeyCode::Enter, none, Release);
    let ctrl = KeyEvent::new(KeyCode::Modifier(LeftControl), KeyModifiers::CONTROL);
    assert!(!back_with_a_key_meanwhile(up));
    assert!(!back_with_a_key_meanwhile(ctrl));
}

/// Go Back to a link that had the focus while a field has it, with `pressed`
/// arriving as the screen loads: whether the field keeps it.
fn back_with_a_key_meanwhile(pressed: KeyEvent) -> bool {
    let gate = Gate::default();
    gate.open();
    let (mut dom, main) = page();
    let root = dom.root();
    let field = child(&mut dom, root, "input", &[]);
    let a = child(&mut dom, main, "a", &[("href", "/b")]);
    let g = gate.clone();
    on_navigate(&mut dom, move || {
        let g = g.clone();
        async move |_: DomHandle| g.passed().await
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(a).focus();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    app.dom_mut().node_mut(field).focus();
    gate.0.borrow_mut().0 = false;
    back(&mut app).unwrap();
    app.handle_event(crossterm::event::Event::Key(pressed));
    gate.open();
    app.advance(0).unwrap();
    let focused = app.dom().focused();
    assert!([Some(field), Some(a)].contains(&focused));
    focused == Some(field)
}

#[test]
fn a_burst_from_another_thread_arrives() {
    let (mut dom, main) = page();
    shows_paths(&mut dom, main);
    let mut app = app(dom);
    app.advance(0).unwrap();
    let failed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for i in 0..150 {
        let f = failed.clone();
        app.handle().inject(move |ctx| {
            if ctx.dom.navigation().navigate(&format!("/{i}")).is_err() {
                f.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
    }
    app.advance(0).unwrap();
    assert_eq!(
        (failed.load(std::sync::atomic::Ordering::SeqCst), at(&app)),
        (0, "/149".into())
    );
}

/// The scroller stays, and says "Loading" while the screen comes.
fn loading_text(back_it: bool) -> (i32, i32) {
    let gate = Gate::default();
    gate.open();
    let (mut dom, main) = page();
    dom.set_attribute(main, "class", "list").unwrap();
    let g = gate.clone();
    on_navigate(&mut dom, move || {
        let g = g.clone();
        async move |page: DomHandle| {
            page.with(|ctx| ctx.dom.set_text_content(main, "Loading").unwrap());
            g.passed().await;
            page.with(|ctx| {
                ctx.dom.set_text_content(main, "").unwrap();
                for _ in 0..20 {
                    child(ctx.dom, main, "div", &[]);
                }
            });
        }
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(main).set_scroll_top(8).unwrap();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    let new = scroll_y(&app, main);
    gate.0.borrow_mut().0 = false;
    if back_it {
        back(&mut app).unwrap();
    }
    app.advance(50).unwrap();
    app.draw_if_dirty().unwrap();
    gate.open();
    app.advance(0).unwrap();
    (new, scroll_y(&app, main))
}

#[test]
fn a_loading_text_in_the_scroller() {
    assert_eq!(loading_text(true), (0, 8));
}

/// The listener of rule 3: it returns where only the query differs from the
/// screen there is.
#[test]
fn the_first_screen_has_no_from() {
    let (mut dom, main) = page();
    let root = dom.root();
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let d = ctx.event.detail.as_navigate().unwrap();
        if d.from
            .as_ref()
            .is_some_and(|f| f.pathname() == d.destination.pathname())
        {
            return;
        }
        ctx.intercept(async move |page| {
            page.with(|ctx| ctx.dom.set_text_content(main, "shown").unwrap());
        });
    })
    .unwrap();
    let mut app = app(dom).with_location("/pods?q=a").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(text(&app, main), "shown");
    app.dom_mut().set_text_content(main, "still").unwrap();
    app.navigate("?q=b").unwrap();
    assert_eq!(text(&app, main), "still");
}

#[test]
fn a_panicking_change_listener_and_the_place() {
    let mut s = lists(None);
    let root = s.app.dom().root();
    s.app
        .dom_mut()
        .add_event_listener(
            root,
            "currententrychange",
            ListenerOptions::default(),
            |ctx| {
                assert!(ctx.dom.location().href() != "/bad", "bad");
            },
        )
        .unwrap();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = s.app.navigate("/bad");
    }));
    assert!(r.is_err());
    s.app.navigate("?x").unwrap();
    s.app.advance(0).unwrap();
    s.scroll(5);
    s.app.navigate("/b").unwrap();
    s.app.advance(0).unwrap();
    back(&mut s.app).unwrap();
    assert_eq!(s.scrolled(), 5);
}

#[test]
fn a_modal_open_during_back_keeps_the_focus() {
    let (mut dom, main) = page();
    let a = child(&mut dom, main, "a", &[("href", "/b")]);
    let d = child(&mut dom, main, "dialog", &[]);
    let b = child(&mut dom, d, "button", &[]);
    on_navigate(&mut dom, || async |_: DomHandle| {});
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(a).focus();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    crate::runtime::builtins::dialog::show_modal(app.dom_mut(), d).unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(app.dom().focused(), Some(b));
    back(&mut app).unwrap();
    assert_eq!(app.dom().focused(), Some(b));
}

#[test]
fn a_drop_that_navigates_ends() {
    struct Goes(DomHandle);
    impl Drop for Goes {
        fn drop(&mut self) {
            self.0
                .try_with(|ctx| {
                    ctx.dom.navigation().navigate("/z").ok();
                })
                .ok();
        }
    }
    let (mut dom, _) = page();
    on_navigate(&mut dom, || {
        async |page: DomHandle| {
            let _g = Goes(page.clone());
            std::future::pending::<()>().await;
        }
    });
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.navigate("/b").unwrap();
    app.advance(10).unwrap();
    assert_eq!(app.pending_tasks(), 1);
    drop(app);
}

/// Its handler always writes its sort into the location.
#[test]
fn a_handler_that_writes_its_location_keeps_the_place() {
    let (mut dom, main) = page();
    let list = child(&mut dom, main, "div", &[("class", "list")]);
    let root = dom.root();
    let normalizing = Rc::new(Cell::new(false));
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        if normalizing.get() {
            return;
        }
        let n = normalizing.clone();
        ctx.intercept(async move |page| {
            page.with(|ctx| {
                ctx.dom.set_text_content(list, "").unwrap();
                for _ in 0..20 {
                    child(ctx.dom, list, "div", &[]);
                }
                n.set(true);
                let o = NavigateOptions::new().replace(true);
                ctx.dom.navigation().navigate_with("?sort=name", o).unwrap();
                n.set(false);
            });
        });
    })
    .unwrap();
    let mut app = app(dom);
    app.advance(0).unwrap();
    app.dom_mut().node_mut(list).set_scroll_top(8).unwrap();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    assert_eq!(scroll_y(&app, list), 0);
    back(&mut app).unwrap();
    assert_eq!((at(&app), scroll_y(&app, list)), ("/?sort=name".into(), 8));
}

#[test]
fn controls_in_a_location_are_not_painted() {
    let (mut dom, main) = page();
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                let at = ctx.dom.location();
                ctx.dom.set_text_content(main, at.segments()[0]).unwrap();
            });
        }
    });
    let mut app = app(dom).with_location("/%1b]0;x%07%9b2J%c2%9b2J").unwrap();
    app.draw_if_dirty().unwrap();
    for x in 0..20 {
        let c = app
            .terminal()
            .buffer()
            .cell(x, 0)
            .unwrap()
            .symbol()
            .to_owned();
        assert!(!c.contains(char::is_control), "{c:?}");
    }
}

#[test]
fn long_and_odd_hrefs() {
    let (dom, _) = page();
    let mut app = app(dom);
    for href in [
        "../".repeat(300_000),
        "a".repeat(3_000_000),
        "%".repeat(1_000_000),
        format!("#{}", "é%".repeat(300_000)),
        "/.//".repeat(100_000),
        "\u{0}".into(),
        "?#?#".into(),
        "%2e%2E/%".into(),
    ] {
        let _ = app.navigate(&href);
        app.draw_if_dirty().unwrap();
        let l = app.dom().location();
        assert_eq!(rdom_core::Location::parse(&l.href()), Some(l));
    }
}

/// Seeded junk through an href: never a control byte, never a panic, a fixed point.
#[test]
fn junk_hrefs() {
    let bits = [
        "/", "\\", "..", ".", "%2e", "%", "%0", "?", "#", ":", "a", " ", "\t", "\n", "\u{1b}",
        "\u{0}", "é", "//", "@", "^", "\u{9b}", "'",
    ];
    let mut x = 1u64;
    let mut at = rdom_core::Location::default();
    for _ in 0..200_000 {
        let mut s = String::new();
        for _ in 0..8 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.push_str(bits[(x % bits.len() as u64) as usize]);
        }
        if let Some(l) = at.join(&s) {
            let h = l.href();
            assert!(h.starts_with('/') && !h.starts_with("//"), "{s:?} {h:?}");
            assert!(h.bytes().all(|b| (0x21..0x7f).contains(&b)), "{s:?} {h:?}");
            assert_eq!(rdom_core::Location::parse(&h).as_ref(), Some(&l), "{s:?}");
            assert_eq!(l.join("").unwrap().pathname(), l.pathname(), "{s:?} {h:?}");
            at = if h.len() > 60 {
                rdom_core::Location::default()
            } else {
                l
            };
        }
    }
}

#[test]
fn nothing_is_left_to_do_while_a_screen_waits() {
    let (mut dom, _) = page();
    on_navigate(&mut dom, || {
        async |_: DomHandle| std::future::pending::<()>().await
    });
    let mut app = app(dom);
    app.navigate("/a").unwrap();
    app.navigate("/b").unwrap();
    app.advance(0).unwrap();
    app.advance(0).unwrap();
    assert!(app.scheduler.borrow().shared.woken().is_empty());
    assert_eq!(app.pending_tasks(), 1);
}

/// Code that goes on and on within one round: not a listener that is called
/// again, as that never is while it runs.
#[test]
fn a_round_has_a_hundred_navigations() {
    let (mut dom, _) = page();
    let root = dom.root();
    let tried = Rc::new(Cell::new(0));
    let failed = Rc::new(Cell::new(0));
    let (t, f) = (tried.clone(), failed.clone());
    dom.add_event_listener(root, "tock", ListenerOptions::default(), move |ctx| {
        for i in 0..150 {
            t.set(t.get() + 1);
            if ctx.dom.navigation().navigate(&format!("/{i}"))
                == Err(NavigationError::TooManyRedirects)
            {
                f.set(f.get() + 1);
            }
        }
    })
    .unwrap();
    dom.add_event_listener(root, "keydown", ListenerOptions::default(), |ctx| {
        let root = ctx.dom.root();
        ctx.dom
            .dispatch_event(root, &mut rdom_core::Event::new("tock"))
            .unwrap();
    })
    .unwrap();
    let mut app = app(dom);
    app.advance(0).unwrap();
    key(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
    assert_eq!((tried.get(), failed.get()), (150, 50));
    // The next round starts anew.
    app.navigate("/next").unwrap();
    assert_eq!(at(&app), "/next");
}

/// Back never lands on the redirect of a `replace`, nor on what it replaced.
#[test]
fn a_redirect_of_a_replace_replaces() {
    let (mut dom, _) = page();
    redirects(&mut dom, "/old", "/new");
    let mut app = app(dom);
    app.navigate("/form").unwrap();
    let options = NavigateOptions::new().replace(true);
    let answer = app.dom_mut().navigation().navigate_with("/old", options);
    assert_eq!(answer, Err(NavigationError::Canceled));
    assert_eq!(history(&mut app), ["/", "/new"]);
}

#[test]
fn a_fragment_does_not_scroll_where_the_person_did_meanwhile() {
    let gate = Gate::default();
    let mut s = lists(None);
    let g = gate.clone();
    s.app.dom_mut();
    let root = s.app.dom().root();
    s.app
        .dom_mut()
        .add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
            let g = g.clone();
            ctx.intercept(async move |_| g.passed().await);
        })
        .unwrap();
    s.app.navigate("/other#item15").unwrap();
    s.app.advance(0).unwrap();
    s.app.draw_if_dirty().unwrap();
    s.scroll(2);
    gate.open();
    s.app.advance(0).unwrap();
    s.app.draw_if_dirty().unwrap();
    assert_eq!(s.scrolled(), 2);
}

/// Built anew, without an `id`: the link is known by its `href`.
#[test]
fn back_finds_a_link_by_its_href() {
    let (mut dom, main) = page();
    on_navigate(&mut dom, move || {
        async move |page: DomHandle| {
            page.with(|ctx| {
                ctx.dom.set_text_content(main, "").unwrap();
                for href in ["/x", "/y"] {
                    child(ctx.dom, main, "a", &[("href", href)]);
                }
            });
        }
    });
    let mut app = app(dom);
    app.advance(0).unwrap();
    let y = app.dom().query_selector("[href='/y']").unwrap().id();
    app.dom_mut().node_mut(y).focus();
    app.navigate("/y").unwrap();
    app.dom_mut().node_mut(main).focus();
    back(&mut app).unwrap();
    app.advance(0).unwrap();
    let again = app.dom().query_selector("[href='/y']").unwrap().id();
    assert_ne!(y, again);
    assert_eq!(app.dom().focused(), Some(again));
}
