//! The live loop over a socket in the terminal's place: what ends its wait
//! for input, and what does not count as a tick (`specs/ASYNC.md` §Rules 3).

use std::cell::Cell;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::mpsc;
use std::task::Poll;
use std::time::{Duration, Instant};

use rdom_core::{ListenerOptions, NodeId};

use crate::render::{Terminal, TestBackend};
use crate::runtime::app::{App, AppHandle, ControlFlow};
use crate::runtime::input::InputReader;
use crate::runtime::timers::TuiTimers;
use crate::{Stylesheet, TuiDom, TuiEventCtx};

/// Longer than any test should take: a wake that is lost is this late.
const TICK: Duration = Duration::from_secs(20);
/// What passes for at once on a busy machine.
const SOON: Duration = Duration::from_secs(5);

struct Live {
    app: App<TestBackend>,
    input: InputReader,
    /// What the user types comes from here.
    keys: UnixStream,
}

/// An app that ticks every [`TICK`]; `key` runs at each key.
fn live(key: impl FnMut(&mut TuiEventCtx<'_>) + 'static) -> Live {
    let mut dom = TuiDom::new();
    let root = dom.root();
    dom.add_event_listener(root, "keydown", ListenerOptions::default(), key)
        .unwrap();
    let terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
    let app = App::with_backend(dom, Stylesheet::new(), terminal)
        .unwrap()
        .with_tick_rate(TICK);
    let (keys, ours) = UnixStream::pair().unwrap();
    let mut input = InputReader::from_fd(ours.into());
    app.shared.set_wake(Some(input.waker().unwrap()));
    Live { app, input, keys }
}

impl Live {
    /// Turn the loop until the app quits; how long that took.
    fn run(&mut self) -> Duration {
        let start = Instant::now();
        self.app.turn_loop(&mut self.input, |_, _| Ok(())).unwrap();
        start.elapsed()
    }

    fn root(&self) -> NodeId {
        self.app.dom().root()
    }
}

#[test]
fn another_thread_s_call_is_taken_up_at_once() {
    let mut l = live(|_| {});
    let (app, (say, heard)) = (l.app.handle(), mpsc::channel());
    let other = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        app.inject(move |_| say.send(()).unwrap());
        heard.recv_timeout(TICK).unwrap();
        app.quit();
    });
    assert!(l.run() < SOON);
    other.join().unwrap();
}

/// What came before the loop waits is not left for a tick.
#[test]
fn a_call_made_before_the_loop_runs_is_not_late() {
    let mut l = live(|_| {});
    l.app.handle().inject(|ctx| ctx.quit());
    l.app.shared.set_wake(Some(l.input.waker().unwrap()));
    assert!(l.run() < SOON);
}

#[test]
fn a_redraw_that_a_thread_asks_for_is_drawn_at_once() {
    let mut l = live(|_| {});
    let drawn = Rc::new(Cell::new(0));
    let canvas = {
        let root = l.root();
        let dom = l.app.dom_mut();
        let canvas = dom.create_element("canvas");
        dom.set_attribute(canvas, "style", "width: 4; height: 1")
            .unwrap();
        dom.append_child(root, canvas).unwrap();
        canvas
    };
    let (d, handle) = (drawn.clone(), l.app.handle());
    crate::runtime::builtins::canvas::set_paint(l.app.dom_mut(), canvas, move |_, _| {
        d.set(d.get() + 1);
        if d.get() == 1 {
            let app = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                app.request_redraw();
            });
        } else {
            handle.quit();
        }
    });
    crate::cssom::seed_inline_styles(l.app.dom_mut());
    assert!(l.run() < SOON);
    assert_eq!(drawn.get(), 2);
}

/// A task goes on as soon as what it waits for is there, and what it changed
/// is drawn.
#[test]
fn a_task_goes_on_at_once() {
    let mut l = live(|ctx| {
        let (send, answer) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            send.send("found").unwrap();
        });
        let root = ctx.dom.root();
        ctx.spawn(async move |page| {
            let said = answer.await.unwrap();
            page.with(|ctx| {
                let text = ctx.dom.create_text_node(said);
                ctx.dom.append_child(root, text).unwrap();
                ctx.request_animation_frame(|ctx, _| {
                    ctx.request_animation_frame(|ctx, _| ctx.app_handle().quit());
                });
            });
        });
    });
    l.keys.write_all(b"a").unwrap();
    assert!(l.run() < SOON);
    let row: String = (0..5)
        .map(|x| {
            l.app
                .terminal()
                .buffer()
                .cell(x, 0)
                .unwrap()
                .symbol()
                .to_string()
        })
        .collect();
    assert_eq!(row, "found");
}

/// Neither a wake nor work that is ready is a tick, however often it comes;
/// and keys are answered meanwhile.
#[test]
fn wakes_are_no_ticks_and_leave_room_for_keys() {
    let turns = Rc::new(Cell::new(0));
    let t = turns.clone();
    let mut l = live(move |ctx| {
        if t.get() > 0 {
            return ctx.app_handle().quit();
        }
        for _ in 0..100 {
            ctx.spawn(async |_| std::future::pending::<()>().await);
        }
        let turns = t.clone();
        // Never waits for long, and never ends.
        ctx.spawn(async move |_| {
            std::future::poll_fn(|cx| {
                turns.set(turns.get() + 1);
                cx.waker().wake_by_ref();
                Poll::<()>::Pending
            })
            .await
        });
    });
    let ticks = Rc::new(Cell::new(0));
    let t = ticks.clone();
    l.app = l.app.with_tick_handler(move |_| {
        t.set(t.get() + 1);
        ControlFlow::Continue
    });
    let handle = l.app.handle();
    let mut keys = l.keys.try_clone().unwrap();
    keys.write_all(b"a").unwrap();
    let other = std::thread::spawn(move || {
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(1));
            handle.inject(|_| {});
        }
        keys.write_all(b"b").unwrap();
    });
    assert!(l.run() < SOON);
    other.join().unwrap();
    assert!(turns.get() > 10, "{} turns", turns.get());
    assert_eq!(ticks.get(), 0);
}

/// Wakes put no tick off either.
#[test]
fn a_tick_comes_in_time_while_wakes_do() {
    let mut l = live(|_| {});
    l.app = l
        .app
        .with_tick_rate(Duration::from_millis(40))
        .with_tick_handler(|_| ControlFlow::Quit);
    let handle = l.app.handle();
    let (stop, stopped) = mpsc::channel::<()>();
    let other = std::thread::spawn(move || {
        while stopped.recv_timeout(Duration::from_millis(2)) == Err(mpsc::RecvTimeoutError::Timeout)
        {
            handle.inject(|_| {});
        }
    });
    assert!(l.run() < SOON);
    drop(stop);
    other.join().unwrap();
}

/// However often a thread asks, a frame is drawn as often as the screen shows
/// one; the last is not left out.
#[test]
fn a_storm_of_redraws_is_drawn_at_the_frame_rate() {
    let mut l = live(|_| {});
    let drawn = Rc::new(Cell::new(0));
    let root = l.root();
    let canvas = l.app.dom_mut().create_element("canvas");
    l.app
        .dom_mut()
        .set_attribute(canvas, "style", "width: 4; height: 1")
        .unwrap();
    l.app.dom_mut().append_child(root, canvas).unwrap();
    let last = Rc::new(Cell::new(Instant::now()));
    let (d, at) = (drawn.clone(), last.clone());
    crate::runtime::builtins::canvas::set_paint(l.app.dom_mut(), canvas, move |_, _| {
        d.set(d.get() + 1);
        at.set(Instant::now());
    });
    crate::cssom::seed_inline_styles(l.app.dom_mut());
    let handle = l.app.handle();
    let other = std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(300) {
            handle.request_redraw();
            std::thread::sleep(Duration::from_micros(200));
        }
        // The last of them is drawn in here, not as the app ends.
        std::thread::sleep(Duration::from_millis(500));
        handle.quit();
    });
    let frames = l.run().as_millis() / 16 + 2;
    assert!(last.get().elapsed() > Duration::from_millis(200));
    other.join().unwrap();
    assert!((3..=frames).contains(&drawn.get()), "{}", drawn.get());
    assert!(
        !l.app
            .shared
            .redraw_requested
            .load(std::sync::atomic::Ordering::Relaxed)
    );
}

/// Nor does a closure that hands the app the next one, always there first.
#[test]
fn a_tick_comes_in_time_when_a_wake_is_always_there() {
    fn again(app: AppHandle) {
        let next = app.clone();
        app.inject(move |_| again(next));
    }
    let mut l = live(|_| {});
    l.app = l
        .app
        .with_tick_rate(Duration::from_millis(40))
        .with_tick_handler(|_| ControlFlow::Quit);
    again(l.app.handle());
    // A tick that never came would hang the test.
    let (app, start) = (l.app.handle(), Instant::now());
    std::thread::spawn(move || {
        std::thread::sleep(SOON);
        app.quit();
    });
    l.run();
    assert!(start.elapsed() < SOON);
}

/// A headless wait gives the way to wake the loop back.
#[test]
fn a_loop_wakes_at_once_after_a_wait_until() {
    let mut l = live(|_| {});
    assert!(!l.app.wait_until(Duration::ZERO, |_| false).unwrap());
    let app = l.app.handle();
    let other = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        app.inject(|ctx| ctx.quit());
    });
    assert!(l.run() < SOON);
    other.join().unwrap();
}

/// An idle app with tasks that wait does nothing at all until a tick.
#[test]
fn waiting_tasks_cost_no_rounds() {
    let mut l = live(|ctx| {
        ctx.spawn(async |_| std::future::pending::<()>().await);
    });
    l.keys.write_all(b"a").unwrap();
    let rounds = Rc::new(Cell::new(0));
    let r = rounds.clone();
    l.app = l
        .app
        .with_tick_rate(Duration::from_millis(200))
        .with_tick_handler(move |_| {
            r.set(r.get() + 1);
            ControlFlow::Quit
        });
    assert!(l.run() >= Duration::from_millis(100));
    assert_eq!(rounds.get(), 1);
}

/// `run`'s end: what a task held may panic as it is dropped, without hiding
/// why the app ended, and without the others being forgotten.
#[test]
fn dropping_the_tasks_left_does_not_hide_a_panic() {
    struct Bomb(Rc<Cell<u32>>);
    impl Drop for Bomb {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
            assert!(self.0.get() != 1, "in a drop");
        }
    }
    for first in [None, Some("in a listener")] {
        let dropped = Rc::new(Cell::new(0));
        let d = dropped.clone();
        let mut l = live(move |ctx| {
            for _ in 0..3 {
                let bomb = Bomb(d.clone());
                ctx.spawn(async move |_| {
                    let _bomb = bomb;
                    std::future::pending::<()>().await;
                });
            }
            ctx.app_handle().quit();
        });
        l.keys.write_all(b"a").unwrap();
        l.run();
        assert_eq!(l.app.pending_tasks(), 3);
        let result = match first {
            None => Ok(()),
            Some(why) => Err(Box::new(why) as Box<dyn std::any::Any + Send>),
        };
        let end = l.app.drop_tasks(result).unwrap_err();
        assert_eq!(
            end.downcast_ref::<&str>(),
            Some(&first.unwrap_or("in a drop"))
        );
        assert_eq!((dropped.get(), l.app.pending_tasks()), (3, 0));
    }
}
