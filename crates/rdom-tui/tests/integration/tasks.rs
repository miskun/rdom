//! `ctx.spawn` with what an app brings (ASYNC, `specs/ASYNC.md`): tokio's
//! timers, tasks and channels, inside its runtime, and a plain thread.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rdom_tui::prelude::*;

const LONG: Duration = Duration::from_secs(20);

/// A page with a paragraph, and a button whose click runs `click`.
fn page(
    mut click: impl FnMut(&mut TuiEventCtx<'_>, NodeId) + 'static,
) -> (App<TestBackend>, NodeId) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let (button, said) = (dom.create_element("button"), dom.create_element("p"));
    dom.append_child(root, button).unwrap();
    dom.append_child(root, said).unwrap();
    dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
        click(ctx, said)
    })
    .unwrap();
    dom.node_mut(button).focus();
    let terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)
        .unwrap()
        .with_virtual_clock();
    press(&mut app);
    (app, said)
}

fn press(app: &mut App<TestBackend>) {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    app.handle_event(Event::Key(enter));
}

fn settle(app: &mut App<TestBackend>) {
    assert!(app.wait_until(LONG, |a| a.pending_tasks() == 0).unwrap());
}

fn text(app: &App<TestBackend>, node: NodeId) -> String {
    app.dom().node(node).text_content().to_string()
}

/// As under `#[tokio::main]`: its sleeps, and work it does on its threads.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_task_awaits_what_tokio_gives() {
    let (mut app, said) = page(|ctx, said| {
        ctx.spawn(async move |page| {
            tokio::time::sleep(Duration::from_millis(10)).await;
            page.with(|ctx| ctx.dom.set_text_content(said, "slept").unwrap());
            let sum = tokio::spawn(async { (1..=4).sum::<i32>() }).await.unwrap();
            page.with(|ctx| {
                ctx.dom
                    .set_text_content(said, &format!("sum {sum}"))
                    .unwrap()
            });
        });
    });
    app.wait_until(LONG, |a| text(a, said) == "slept").unwrap();
    settle(&mut app);
    assert_eq!(text(&app, said), "sum 10");
}

/// An abort drops the wait, so tokio's timer goes with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn an_abort_ends_a_wait_on_tokio() {
    let start = Instant::now();
    let (mut app, said) = page(|ctx, said| {
        let signal = ctx.abort_timeout(30);
        ctx.spawn(async move |page| {
            let slept = signal.until_aborted(tokio::time::sleep(LONG)).await;
            let why = slept.unwrap_err().to_string();
            page.with(|ctx| ctx.dom.set_text_content(said, &why).unwrap());
        });
    });
    app.advance(30).unwrap();
    settle(&mut app);
    assert_eq!(text(&app, said), "the operation timed out");
    assert!(start.elapsed() < LONG);
}

/// Results for as long as they come: one task that reads a channel.
#[test]
fn a_task_follows_a_channel() {
    let (mut app, said) = page(|ctx, said| {
        let (lines, mut incoming) = tokio::sync::mpsc::channel(4);
        std::thread::spawn(move || {
            for n in 1..=100 {
                lines.blocking_send(n).unwrap();
            }
        });
        ctx.spawn(async move |page| {
            while let Some(n) = incoming.recv().await {
                page.with(|ctx| {
                    ctx.dom
                        .set_text_content(said, &format!("{n} lines"))
                        .unwrap()
                });
            }
        });
    });
    settle(&mut app);
    assert_eq!(text(&app, said), "100 lines");
}

/// `await new Promise(r => setTimeout(r, ms))`, on the app's clock.
#[test]
fn a_task_awaits_a_timer_of_the_app() {
    let (mut app, said) = page(|ctx, said| {
        ctx.spawn(async move |page| {
            let (done, passed) = tokio::sync::oneshot::channel();
            page.with(|ctx| ctx.set_timeout(move |_| done.send(()).unwrap(), 250));
            passed.await.ok();
            page.with(|ctx| ctx.dom.set_text_content(said, "later").unwrap());
        });
    });
    app.advance(249).unwrap();
    assert_eq!(text(&app, said), "");
    app.advance(1).unwrap();
    assert_eq!(text(&app, said), "later");
}

/// Two waits at once, and an error that the task shows.
#[test]
fn a_task_joins_and_reports() {
    async fn from_a_thread(n: i32) -> Result<i32, String> {
        let (send, answer) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = send.send(if n < 3 { Ok(n) } else { Err("too many") });
        });
        Ok(answer.await.map_err(|e| e.to_string())??)
    }
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    let (mut app, _) = page(move |ctx, _| {
        let l = l.clone();
        ctx.spawn(async move |_| {
            let (a, b) = tokio::join!(from_a_thread(1), from_a_thread(2));
            l.borrow_mut().push(format!("{}", a.unwrap() + b.unwrap()));
            let failed = from_a_thread(3).await.unwrap_err();
            l.borrow_mut().push(failed);
        });
    });
    settle(&mut app);
    assert_eq!(*log.borrow(), ["3", "too many"]);
}
